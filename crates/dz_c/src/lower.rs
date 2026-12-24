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

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use dz_check::{storage, ItemSig};
use dz_hir::ty::{FloatTy, IntTy, Ty};
use dz_hir::{
    self as hir, AssignOp, BinaryOp, BlockId, Body, BodyOwner, ExprId, ExprKind, Hir, LocalId,
    StmtId, StmtKind, UnaryOp,
};
use dz_resolve::{SymbolId, SymbolKind};

use crate::fast::FastMap;
use crate::ir::{print_block, Expr, Stmt, PROFILE_LINE, TRACE_LINE};
use crate::names;
use crate::types::{field_name, int_name, is_view, lends_view, unsigned_of};
use crate::Gen;

/// Marks a local's name as a pointer to it, read as `*p`: a local a `parallel for`'s pass
/// function reaches in the function it was lifted from.
const DEREF: &str = "\u{4}";

pub struct Lowered {
    pub proto: String,
    pub def: String,
    /// For a body in its out form ([`out_kind`]), whose definition above is named with
    /// [`OUT_SUFFIX`]: the function under the body's own name, which returns the result
    /// struct or the value, for every call that does not use the out form, through a
    /// pointer, a trait table or a task. Its prototype and definition.
    pub wrapper: Option<(String, String)>,
}

/// What a body in its out form is named after its own name.
pub const OUT_SUFFIX: &str = "__o";

/// A closure's function's first parameter: the array of its captures' addresses (spec §7.8).
const CLOSURE_ENV: &str = "dz_env";

/// How a body in its out form returns ([`out_kind`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OutKind {
    /// `bool f__o(…, T* dz_out, std_Error* dz_err)`, for a `!->` body.
    Fallible,
    /// `void f__o(…, T* dz_out)`, for a body returning a large value.
    Value,
}

/// A value larger than this, in bytes, is returned through its caller's pointer: smaller
/// ones come back in registers or are copied cheaply.
pub const LARGE_RETURN: u64 = 64;

/// Whether `b` is emitted in its out form, and which. A `!->` function or method returns
/// `bool`, its value written through `T* dz_out` and its error through `std_Error* dz_err`,
/// which the caller passes. The caller of `let x = f() or return` gives `&x` and its own
/// `dz_err`, so the value is built where it goes and the error passed on where it is: a
/// result struct returned by value was built in the callee, copied into the caller's, then
/// the value copied out of it, and gcc read each copy back in wider loads than it had been
/// written in, a store-forwarding stall each time (T-0341). An `or` is the only thing a
/// program can do with a fallible call (spec §9.7), so nearly every call is such a call.
///
/// A function or method returning a value larger than [`LARGE_RETURN`], or over two words
/// from one local ([`returned_local`]), writes it through `T* dz_out` the same way: `let f = Formatter::string(out)` passes `&f`, and the local
/// `string` returns is that place itself (`nrv_local`). `format!`'s 664-byte `Formatter`
/// was zeroed, then copied twice, `rep movsq` each time, before C++ had built it once.
pub fn out_kind(g: &Gen<'_>, b: &Body) -> Option<OutKind> {
    if !matches!(b.owner, BodyOwner::Fn(_) | BodyOwner::Method { .. }) || matches!(b.ret, Ty::Never)
    {
        return None;
    }
    if b.fallible {
        return Some(OutKind::Fallible);
    }
    let size = g.approx_size(&b.ret);
    // Over two words a value is returned through memory anyway, and when every `return`
    // returns one local, the out form builds that local in the caller's place (`nrv_local`)
    // where gcc built it in its own frame and then copied it out: `raytrace`'s
    // `closest`, whose `Hit?` copy read its 1-byte `has` and the value's stores in one
    // 16-byte load, 5% of the program. Not for every such value: one built by a literal,
    // `intersect`'s, then comes back through memory its caller reads again (11% slower).
    let one_local = size > 16 && returned_local(b).is_some();
    (size > LARGE_RETURN || one_local).then_some(OutKind::Value)
}

/// The local every `return` of `b` returns, declared in its top-level block. A `!->` body's
/// `return error(…)`, and the `return` of an `or return`, return its error instead.
/// `None` too where a `defer` runs after the `return`: it may write to the local, and what is
/// returned is the value as the `return` found it (spec §6.4, T-0945), so it is copied out.
fn returned_local(b: &Body) -> Option<LocalId> {
    if defers(b) {
        return None;
    }
    let root = b.block(b.root);
    let mut found: Option<LocalId> = None;
    let mut returns = |v: ExprId| -> bool {
        let ExprKind::Local(l) = b.expr(v).kind else { return false };
        if b.is_clone(v) || found.is_some_and(|f| f != l) {
            return false;
        }
        found = Some(l);
        true
    };
    let error = |v: ExprId| matches!(b.ty(v), Ty::Fallible(i) if matches!(**i, Ty::Never));
    for e in &b.exprs {
        if let ExprKind::Return(v) = e.kind {
            match v {
                None if b.fallible => {}
                Some(v) if b.fallible && error(v) => {}
                Some(v) if returns(v) => {}
                _ => return None,
            }
        }
    }
    // The body ends in a statement, or in the local itself.
    if let Some(s) = root.stmts.last() {
        if let StmtKind::Expr(e) = b.stmt(*s).kind {
            if !matches!(b.ty(e), Ty::Never | Ty::Void) && !returns(e) {
                return None;
            }
        }
    }
    let l = found?;
    root.stmts
        .iter()
        .any(|s| matches!(b.stmt(*s).kind, StmtKind::Let { local: Some(x), .. } if x == l))
        .then_some(l)
}

/// Whether `b` has a `defer`.
fn defers(b: &Body) -> bool {
    b.stmts.iter().any(|s| matches!(s.kind, StmtKind::Defer(_)))
}

/// The local every `return` of `b` returns, built where its caller wants the value: one
/// declared in the body's own top-level block, so it is made once a call, and whose type is
/// the one returned. It is never dropped here: it is the caller's (spec §6.5). `None` where
/// any `return`
/// returns anything else, or the body ends in a value. A `!->` body's local is there before
/// the body knows it will succeed: where it fails it drops the local in that place, which
/// no caller reads after a failure (an `or` gives a fresh local or temporary, and writes its
/// fallback there afterwards).
fn nrv_local(g: &mut Gen<'_>, b: &Body) -> Option<LocalId> {
    let l = returned_local(b)?;
    (g.mangle(&b.local(l).ty) == g.mangle(&b.ret)).then_some(l)
}

/// Where a call in its out form writes its value or its error: an existing place, or a
/// local of the given C type and name the call declares, which is only made when the call
/// takes the out form.
enum OutSlot {
    Ptr(Expr),
    Decl(String, String),
}

/// What an `or`, or a `let` of a large value, asks of the call it is on: where the value and
/// the error go. With no error slot it asks for the value out form, with one the fallible.
struct OutReq {
    value: Option<OutSlot>,
    error: Option<OutSlot>,
}

impl OutReq {
    fn kind(&self) -> OutKind {
        if self.error.is_some() {
            OutKind::Fallible
        } else {
            OutKind::Value
        }
    }
}

/// Where an `or`'s call in its out form left its value: where the `or`'s value goes, in a
/// temporary of this name, or nowhere, for a call with no value.
enum OutValue {
    InPlace,
    Temp(String),
    None,
}

/// Where a failed operand's error is: already passed to this body's caller, in a local of
/// this name, or in a field of the operand's result.
#[derive(Clone)]
enum OutError {
    Passed,
    Local(String),
    Field(Expr),
}

struct OutPlan {
    value: OutValue,
    error: OutError,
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
    /// Every local's C name, which no temporary takes (`fresh`).
    local_set: std::collections::HashSet<String>,
    out: Vec<Vec<Stmt>>,
    scopes: Vec<Scope>,
    /// Temporaries made in the statement being lowered that must be dropped when it ends.
    stmt_drops: Vec<(Expr, String)>,
    /// The temporaries held to the end of their block because a part of one is viewed
    /// ([`Lower::hold_root`]), each by the expression it is: where it is.
    held_roots: HashMap<ExprId, Expr>,
    /// The arrays taken as slices with no `&` written (`storage::arrays_viewed`).
    arrays_viewed: HashSet<ExprId>,
    /// The locals something in the body has a `&mut` to, once asked for.
    lent: Option<HashSet<LocalId>>,
    /// The arguments of formatting macros copied where they stand (T-0927).
    formatted_copies: HashSet<ExprId>,
    /// Those, and the calls' arguments taken so (`dz_flow::ties::arrays_sliced`): each is
    /// viewed where it is, never in a copy that dies with its block (T-0769).
    arrays_sliced: HashSet<ExprId>,
    /// `stmt_drops` below this belong to the statement around the branch being lowered
    /// (`f(make(), if c { a } else { b })`): the branch's own statements leave them be.
    stmt_mark: usize,
    /// The span of the call being lowered, which a `#location` default names.
    call_span: Option<dz_span::Span>,
    /// The call whose arguments are being lowered, for a `#placement` default it leaves out.
    call_expr: Option<ExprId>,
    /// The address of a local the `return` being lowered hands back as it is: its drop is
    /// left out of what that `return` drops, since the value leaves with it.
    returned_local: Option<String>,
    /// Where this body's allocating calls are placed (spec §14.6), and the blocks that hold
    /// a region for them.
    placement: Option<Cow<'a, dz_flow::placement::BodyPlacement>>,
    regions: Vec<BlockId>,
    /// The blocks that declare a shared region (T-0521).
    shared: Vec<BlockId>,
    /// How many `unsafe` blocks the code being lowered is inside. An `unsafe fn`'s body
    /// starts at zero, like any other (spec §5.2, T-0613).
    unsafe_depth: u32,
    temp: usize,
    /// The C return type of the function, a result struct for a `!->` one.
    ret_c: String,
    /// This body is emitted in its fallible out form ([`out_kind`]).
    out_form: bool,
    /// This body is emitted in its value out form ([`out_kind`]): it writes `*dz_out`.
    out_value: bool,
    /// The local this body returns, which is `*dz_out` itself ([`nrv_local`]).
    nrv: Option<LocalId>,
    /// The locals a move takes on some path, whose type has a `drop` of the program's in it:
    /// each part moved, `[]` for the whole, with the flag that says it is still there. A
    /// program's `drop` never runs on a moved-from value (spec §6.5, T-0618).
    moves: HashMap<LocalId, Vec<(Vec<usize>, String)>>,
    /// The locals of `moves` whose flags are declared: a move clears one only then.
    live_on: HashSet<LocalId>,
    /// What each `PARTS` entry of a scope runs.
    part_drops: Vec<Vec<Stmt>>,
    /// The locals a `parallel` block's calls wrote their results into, whose drops are in
    /// their scope until the `let` after the block moves each out (T-0267).
    parallel_results: Vec<LocalId>,
    /// What the `or` being lowered asks of its call, taken by the call.
    out_req: Option<OutReq>,
    /// Whether the call took `out_req` and is in the out form, a `bool`.
    out_used: bool,
    /// Set by an `or` on a failed call placed in a region that frees its error whole, for
    /// the clause that binds it (T-0617).
    error_freed: bool,
    /// Set by an `or` on a failed call placed in memory this body frees, for the `or
    /// return` that hands its error on, which copies the message out first (T-0617).
    error_rehome: bool,
    /// Set while `error(…)`'s value is lowered: the `format!` of its message goes into a
    /// cold function (T-0617).
    in_error: bool,
    /// A method's `self`, which is a pointer to the object (`self_behind_pointer`).
    self_ptr: Option<LocalId>,
    last_line: u32,
    /// This body links a frame for the stack a panic prints, a debug build's (T-0577): each
    /// statement writes its line to it. Off while a block is lowered into a C function lifted
    /// out of this one, which has no such frame.
    trace: bool,
    /// The lines this body's statements are at, by their index in `dz_pw_<name>`, where a
    /// profiled build charges what they allocate (T-0511). `None` elsewhere: in `std`, whose
    /// allocations are its caller's, and in a value's body, whose are the line's that reads it.
    profile_lines: Option<Vec<u32>>,
    /// How many of the regions this body opens have been named for the profiler.
    profile_regions: usize,
    /// A default's, a constant's or a static's body, whose root is its value (spec §7.1).
    value_body: bool,
    file_name: String,
    /// The file as a location names it, relative to the root project (T-0188).
    location_file: String,
    /// A loop's labels, carried out of the closure that lowered its body.
    out_loop_labels: Option<LoopInfo>,
    /// A constructor's value, the object it built, which every `return` in it returns.
    ctor_ret: Option<Expr>,
    /// The `if let` being lowered already has the scope its handle's guard lives in.
    in_guard_scope: bool,
    /// The guards on an `Rc` left out, as the C++ backend leaves them out: nothing in their
    /// block kills the handle, so its own count keeps the value alive (spec §14.5, T-0002).
    unguarded: HashSet<ExprId>,
    /// The defaults of the call whose arguments are being lowered, for an argument it left
    /// out before one passed by name: the callee's body, the trait's, and the name each
    /// default's function takes.
    call_defaults: Option<CallDefaults<'a>>,
    /// Each `defer`'s statement, lowered; a scope's entry `DEFER` and its index runs it.
    defers: Vec<Vec<Stmt>>,
    /// The C `switch`es open around what is being lowered.
    c_switches: usize,
    /// The C name of the function being lowered, which names what is lifted out of it.
    fn_c_name: String,
    /// Functions lifted out of this one, a `parallel for`'s passes: written before it.
    /// `lifted_count` numbers them, and the `parallel` blocks' jobs.
    lifted: String,
    lifted_count: usize,
    /// The depth of `out` and of `scopes` where the statement being lowered began.
    stmt_out_depth: usize,
    stmt_scope_depth: usize,
    /// While a `while`'s condition is lowered: what a pass holds takes the last pass's place.
    in_while_cond: bool,
    /// Set by `parallel` for the call it lowers next: `call` then leaves the C type of each
    /// argument it passes in `call_arg_tys`, for the job's argument struct.
    want_arg_tys: bool,
    call_arg_tys: Option<Vec<String>>,
    /// The expression being lowered, for a gap's diagnostic to point at (T-0546).
    at: dz_span::Span,
    /// The fields a constructor's opening assignments build (T-0263): their targets, which
    /// are initialised, with no old value to drop.
    ctor_init_targets: Vec<ExprId>,
}

/// One entry of a list: an expression, or one element of a tuple a spread passes on (spec
/// §8.7), read from the spread's place.
#[derive(Clone, Copy)]
enum ArgItem {
    Expr(ExprId),
    Elem { spread: ExprId, index: usize },
}

/// The mark of a scope entry that is a `defer`, not a drop: no C function begins so.
const DEFER: &str = "\u{1}defer";
/// The mark of a scope entry dropped only if a flag says it was built: `HELD`, the flag's
/// name, `HELD_GLUE`, then the drop function's.
const HELD: &str = "\u{2}held";
const HELD_GLUE: char = '\u{3}';
/// The mark of a scope entry whose drop is `Lower::part_drops[n]`, written `PARTS` then `n`:
/// a local a move takes on some path, dropped only where it, or each part, is still there.
const PARTS: &str = "\u{4}parts";

/// The local a move takes, and the fields it takes from it: `x` is `(x, [])`, `x.a.b` is
/// `(x, [a, b])` by field index. `None` for anything reached through a reference or pointer,
/// which is not moved out of (spec §6.4).
fn moved_path(b: &Body, e: ExprId) -> Option<(LocalId, Vec<usize>)> {
    match b.expr(e).kind {
        ExprKind::Local(l) => Some((l, Vec::new())),
        ExprKind::Field { base, index } | ExprKind::TupleIndex { base, index } => {
            if matches!(b.ty(base), Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Ref { .. }) {
                return None;
            }
            let (l, mut path) = moved_path(b, base)?;
            path.push(index);
            Some((l, path))
        }
        _ => None,
    }
}

/// Whether `b` writes the local `l` or a part of it anywhere: an assignment, a `&mut` taken,
/// or a method that takes `&mut self`. A bound error nothing writes still holds only what
/// its call built, so a region that call was placed in frees it whole (T-0617).
fn writes_local(g: &Gen<'_>, b: &Body, l: LocalId) -> bool {
    let rooted = |mut e: ExprId| loop {
        match b.expr(e).kind {
            ExprKind::Local(x) => return x == l,
            ExprKind::Field { base, .. }
            | ExprKind::TupleIndex { base, .. }
            | ExprKind::Index { base, .. }
            | ExprKind::Deref(base) => e = base,
            _ => return false,
        }
    };
    let assigned = b
        .stmts
        .iter()
        .any(|s| matches!(s.kind, hir::StmtKind::Assign { target, .. } if rooted(target)));
    assigned
        || b.exprs.iter().any(|x| match &x.kind {
            ExprKind::Ref { mutable: true, place, .. } => rooted(*place),
            ExprKind::Call { callee: hir::Callee::Method { recv, owner, name, .. }, .. } => {
                rooted(*recv)
                    && g.table
                        .methods_sig(*owner)
                        .and_then(|s| s.methods.get(name))
                        .is_none_or(|sig| sig.is_mut)
            }
            _ => false,
        })
}

#[derive(Clone)]
struct CallDefaults<'a> {
    callee: Option<(crate::BodyRef<'a>, String)>,
    from_trait: Option<(crate::BodyRef<'a>, String)>,
}

pub fn lower(g: &mut Gen<'_>, body: &Body, name: &str) -> Lowered {
    let names = local_names(body, &library_names(g, body));
    let local_set = names.iter().cloned().collect();
    let file_name = g
        .map
        .try_get(body.file)
        .map(|f| f.path().display().to_string().replace('\\', "/"))
        .unwrap_or_default();
    let location_file = g.location_path(body.file);
    // Placed as it was checked, before its `#for` loops were written out (spec §13.6).
    let placement = g.placements.and_then(|p| p.body(body.checked_as()));
    let placement = placement.map(|p| match body.copies.is_empty() {
        true => Cow::Borrowed(p),
        false => Cow::Owned(p.with_copies(&body.copies)),
    });
    let (regions, shared) =
        placement.as_ref().map(|p| (p.region_blocks(), p.shared_blocks())).unwrap_or_default();
    let unguarded = dz_flow::ties::unguarded(body, g.table, g.res);
    let mut l = Lower {
        g,
        body,
        names,
        local_set,
        out: vec![Vec::new()],
        scopes: Vec::new(),
        stmt_drops: Vec::new(),
        held_roots: HashMap::new(),
        arrays_viewed: HashSet::new(),
        lent: None,
        formatted_copies: HashSet::new(),
        arrays_sliced: HashSet::new(),
        stmt_mark: 0,
        call_span: None,
        call_expr: None,
        returned_local: None,
        placement,
        regions,
        shared,
        unsafe_depth: 0,
        temp: 0,
        ret_c: String::new(),
        out_form: false,
        out_value: false,
        nrv: None,
        moves: HashMap::new(),
        live_on: HashSet::new(),
        part_drops: Vec::new(),
        parallel_results: Vec::new(),
        out_req: None,
        out_used: false,
        error_freed: false,
        error_rehome: false,
        in_error: false,
        last_line: 0,
        trace: false,
        profile_lines: None,
        profile_regions: 0,
        value_body: false,
        file_name,
        location_file,
        out_loop_labels: None,
        ctor_ret: None,
        in_guard_scope: false,
        unguarded,
        call_defaults: None,
        defers: Vec::new(),
        c_switches: 0,
        self_ptr: None,
        want_arg_tys: false,
        call_arg_tys: None,
        at: dz_span::Span::DUMMY,
        ctor_init_targets: Vec::new(),
        stmt_out_depth: 1,
        stmt_scope_depth: 0,
        in_while_cond: false,
        fn_c_name: name.to_owned(),
        lifted: String::new(),
        lifted_count: 0,
    };
    l.function(name)
}

/// Times a function's body for the profiler (T-0510, spec §16.7): `dz_prof_enter` first, and
/// `dz_prof_exit` before every way out, each `return` and the end of the body.
fn time_body(stmts: &mut Vec<Stmt>, site: &str, ret: Option<&str>) {
    let enter = vec![Stmt::Expr(Expr::raw(format!("dz_prof_enter(&{site})")))];
    wrap_exits(stmts, enter, "dz_prof_exit()", "dz_prof_r", ret);
}

/// `enter` first, and `exit` before every way out, each `return` and the end of the body, as
/// the profiler's timing (T-0510) and a debug build's frame (T-0577) are kept. A returned value
/// is computed first, into a temporary `temp` of the function's return type `ret`, so a call
/// it makes is still inside: in the function's time, and on its stack if it panics. A body
/// that ends in a `return`, or in one never returning, gets no `exit` at its end, which C
/// compilers would call unreachable.
fn wrap_exits(stmts: &mut Vec<Stmt>, enter: Vec<Stmt>, exit: &str, temp: &str, ret: Option<&str>) {
    fn exits(stmts: &mut [Stmt], exit: &str, temp: &str, ret: Option<&str>) {
        for s in stmts {
            match s {
                Stmt::Return(value) => {
                    let leave = Stmt::Expr(Expr::raw(exit));
                    *s = Stmt::Block(match (value.take(), ret) {
                        (Some(v), Some(ty)) => vec![
                            Stmt::Decl { ty: ty.to_owned(), name: temp.to_owned(), init: Some(v) },
                            leave,
                            Stmt::Return(Some(Expr::raw(temp))),
                        ],
                        (v, _) => vec![leave, Stmt::Return(v)],
                    });
                }
                Stmt::If { then, els, .. } => {
                    exits(then, exit, temp, ret);
                    exits(els, exit, temp, ret);
                }
                Stmt::Loop { body, .. } | Stmt::For { body, .. } | Stmt::Block(body) => {
                    exits(body, exit, temp, ret);
                }
                Stmt::Switch { cases, default, .. } => {
                    for (_, b) in cases {
                        exits(b, exit, temp, ret);
                    }
                    if let Some(d) = default {
                        exits(d, exit, temp, ret);
                    }
                }
                _ => {}
            }
        }
    }
    fn ends(stmts: &[Stmt]) -> bool {
        match stmts.last() {
            Some(Stmt::Return(_)) => true,
            Some(Stmt::Block(b)) => ends(b),
            Some(Stmt::Expr(e)) => e.is_unreachable(),
            _ => false,
        }
    }
    let falls_off = !ends(stmts);
    exits(stmts, exit, temp, ret);
    if falls_off {
        stmts.push(Stmt::Expr(Expr::raw(exit)));
    }
    stmts.splice(0..0, enter);
}

/// A body the C compiler inlines on its own in an optimised build, which the profiler leaves
/// untimed as it does an `#[inline]` one (T-0510): its time is its caller's, as it is in the
/// program the profile stands for. Timing it would cost more than it does, and keep the C
/// compiler from inlining it, so a profile of `json` ranked its whitespace skipper first.
/// The size is where GCC and clang at -O2 stopped inlining `json`'s and `words`'
/// functions, which callgrind named as functions of their own.
impl Lower<'_, '_> {
    /// The program's `main`, or a `#[test]` or `#[bench]` function: what a run starts from,
    /// called once, and timed whatever its size, so its total is the run's (T-0510).
    fn root_of_a_run(&self, owner: &BodyOwner) -> bool {
        let BodyOwner::Fn(s) = owner else { return false };
        let sym = self.g.res.symbol(*s);
        (sym.module == self.g.ws.root && sym.name == "main")
            || self.g.table.tests.contains(s)
            || self.g.table.benches.contains(s)
    }
}

/// Whether a body is small: one of fewer than 40 expressions. A small body is its caller's
/// time in a profile (T-0510), and a small generic instance is copied into each file that
/// calls it in an optimised build (`copied_body`, T-0523): both are what a call to it costs
/// next to what it does.
pub(crate) fn small_body(body: &Body) -> bool {
    body.exprs.len() < 40
}

/// What the profiler's report calls a body (T-0510): its Dazzle path, `json::Parser::object`,
/// or `None` where it has none to give, and the C name stands in.
fn profile_name(g: &Gen<'_>, owner: &BodyOwner) -> Option<String> {
    let path = |s: SymbolId| {
        let sym = g.res.symbol(s);
        format!("{}::{}", g.ws.module(sym.module).name, sym.name)
    };
    Some(match owner {
        BodyOwner::Fn(s) => path(*s),
        BodyOwner::Method { owner, name } => format!("{}::{name}", path(*owner)),
        BodyOwner::Ctor { owner, .. } => format!("{}::constructor", path(*owner)),
        BodyOwner::Copy(s) => format!("{}::copy", path(*s)),
        BodyOwner::Drop(s) => format!("{}::drop", path(*s)),
        BodyOwner::ImplMethod { imp, name } => match &g.table.impls().get(*imp as usize)?.self_ty {
            Ty::Named { sym, .. } => format!("{}::{name}", path(*sym)),
            // A built-in type's, `str::text`, by the type as it is written.
            ty => format!("{}::{name}", dz_check::type_name(g.res, ty)),
        },
        BodyOwner::Closure { parent, index } => {
            format!("{}::{{closure {index}}}", profile_name(g, parent)?)
        }
        _ => return None,
    })
}

/// One C name per local: its own name, or for one that shadows another, the first of `v_1`,
/// `v_2`, … that no local of the body is written as: given a program's own `v_1`, a second `v`
/// hid it, and its reads read the wrong variable (T-0789).
///
/// `library` is what the body's C calls by a C library's own name, which a local would hide.
fn local_names(body: &Body, library: &HashSet<&str>) -> Vec<String> {
    let named = |l: &hir::Local| {
        let name = names::local(&l.name);
        if library.contains(name.as_str()) {
            return name + "_";
        }
        name
    };
    let written: Vec<String> = body.locals.iter().map(named).collect();
    let all: HashSet<&str> = written.iter().map(String::as_str).collect();
    // How many names each has been given: none yet, its own, or that many made from it.
    let mut given: HashMap<&str, usize> = HashMap::new();
    written
        .iter()
        .map(|base| {
            let n = given.entry(base).or_insert(0);
            if *n == 0 {
                *n = 1;
                return base.clone();
            }
            loop {
                let name = format!("{base}_{n}");
                *n += 1;
                if !all.contains(name.as_str()) {
                    return name;
                }
            }
        })
        .collect()
}

/// `a` as the unsigned type `u` that arithmetic on `c` is done in. A sum of its own is already
/// worked out in it, so `a + b + c` is one cast of three, not a cast of a cast at each step, which
/// a sum of a hundred terms made deeper than clang takes (T-0820). For a `c` narrower than `u` too:
/// the bits past its own reach none of its own in a sum or a product, and the last cast drops them.
fn wrapping_operand(u: &str, c: &str, a: Expr) -> Expr {
    match a {
        Expr::Cast(t, e) if t == c && is_wrapping(u, &e) => *e,
        a => Expr::cast(u, a),
    }
}

/// Whether `e` is a sum, a difference or a product worked out in `u`.
fn is_wrapping(u: &str, e: &Expr) -> bool {
    match e {
        // Each has its first operand in `u` when it has its second.
        Expr::Binary("+" | "-" | "*", _, b) => matches!(&**b, Expr::Cast(t, _) if t == u),
        _ => false,
    }
}

/// The names an imported C library gives the functions, variables and types `body` uses: C
/// has them as they are, so `let area = shapes::area(a)` would hide the function from a second
/// call (T-0819).
fn library_names<'a>(g: &Gen<'a>, body: &Body) -> HashSet<&'a str> {
    let mut out = HashSet::new();
    let (ws, res) = (g.ws, g.res);
    if !ws.modules().any(|m| m.foreign.is_some()) {
        return out;
    }
    let mut add = |s: SymbolId| {
        if ws.module(res.symbol(s).module).foreign.is_some() {
            out.extend(res.cpp_path(s).and_then(|p| p.strip_prefix("::")));
        }
    };
    for e in &body.exprs {
        match &e.kind {
            ExprKind::Call { callee: hir::Callee::Fn { sym, .. }, .. }
            | ExprKind::FnItem { sym, .. }
            | ExprKind::Static(sym) => add(*sym),
            _ => {}
        }
        let mut ty = &e.ty;
        while let Ty::Ptr { inner, .. }
        | Ty::OwnPtr { inner, .. }
        | Ty::Ref { inner, .. }
        | Ty::Optional(inner)
        | Ty::Array { elem: inner, .. } = ty
        {
            ty = inner;
        }
        if let Ty::Named { sym, .. } = ty {
            add(*sym);
        }
    }
    out
}

impl<'g, 'a> Lower<'g, 'a> {
    // --- output --------------------------------------------------------------------------

    fn push(&mut self, s: Stmt) {
        let list = self.out.last_mut().expect("an open statement list");
        match s {
            Stmt::Assign { place, op: "=", value } => match union_stores(&place, &value) {
                Some(stores) => {
                    // The old payload's bytes, past the new one's, would still be there: the
                    // checking build fills them first (T-0371), and the stores write the rest.
                    let payload = place.clone().field("u");
                    let size = Expr::raw(format!("sizeof({})", payload.text()));
                    list.push(Stmt::Expr(Expr::call(self.g.scrub, vec![payload.addr(), size])));
                    list.extend(stores)
                }
                None => list.push(Stmt::Assign { place, op: "=", value }),
            },
            Stmt::Decl { ty, name, init: Some(v) } if !ty.starts_with("const ") => {
                match union_stores(&Expr::raw(name.clone()), &v) {
                    Some(stores) => {
                        // Filled too, since a variant change is often built here and then
                        // copied over the old value whole, `s = t_2` (T-0371).
                        let size = format!("sizeof({name}.u)");
                        let payload = Expr::raw(name.clone()).field("u").addr();
                        list.push(Stmt::Decl { ty, name, init: None });
                        let size = Expr::raw(size);
                        list.push(Stmt::Expr(Expr::call(self.g.scrub, vec![payload, size])));
                        list.extend(stores);
                    }
                    None => list.push(Stmt::Decl { ty, name, init: Some(v) }),
                }
            }
            s => list.push(s),
        }
    }

    /// A temporary's name, never a local's: `local_names` calls a body's second `t` `t_1`, the
    /// name the first temporary would take, and a local declared in a block would hide a
    /// temporary of the block around it, or meet it in the same block. `cl.exe` warned of the
    /// hiding (C4456), the one compiler that looks (T-0345).
    fn fresh(&mut self, prefix: &str) -> String {
        loop {
            self.temp += 1;
            let name = format!("{prefix}_{}", self.temp);
            if !self.local_set.contains(&name) {
                return name;
            }
        }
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

    /// Whether block `b` names no local but `params` and its own, holds no block but a plain
    /// one of the same kind, and jumps nowhere: what a failure's message is, `panic!("… {}",
    /// x)` or `error("… {}", x)`, its arguments already evaluated into `params`. Anything
    /// else is answered no.
    fn self_contained(&self, b: BlockId, params: &[LocalId]) -> bool {
        fn expr(body: &Body, e: ExprId, known: &HashSet<LocalId>) -> bool {
            let kind = &body.expr(e).kind;
            if let ExprKind::Local(l) = kind {
                return known.contains(l);
            }
            // `format!`'s `Formatter` is in a block of its own, done before the text is.
            if let ExprKind::Block(inner) = kind {
                return block(body, *inner, &mut known.clone());
            }
            if hir::is_jump(kind) {
                return false;
            }
            let mut ok = true;
            let mapped = hir::remap_children(kind, &mut |c| {
                ok = ok && expr(body, c, known);
                c
            });
            mapped.is_some() && ok
        }
        fn block(body: &Body, b: BlockId, known: &mut HashSet<LocalId>) -> bool {
            for s in &body.block(b).stmts {
                match &body.stmt(*s).kind {
                    StmtKind::Let { local, init } => {
                        if init.is_some_and(|i| !expr(body, i, known)) {
                            return false;
                        }
                        known.extend(*local);
                    }
                    StmtKind::Expr(e) if expr(body, *e, known) => {}
                    _ => return false,
                }
            }
            true
        }
        block(self.body, b, &mut params.iter().copied().collect())
    }

    /// A message built only to fail with, as a cold function of its own that never returns,
    /// given its arguments by pointer: the C++ output's lambda. Inline, it made a small
    /// function too large to inline at its calls, `HashMap::checked_full` (T-0341).
    fn cold_message(&mut self, params: &[LocalId], body: BlockId) {
        let fname = format!("{}__fail{}", self.fn_c_name, self.lifted_count);
        self.lifted_count += 1;
        let mut decls = Vec::new();
        let mut addrs = Vec::new();
        let saved_names = self.names.clone();
        for (i, p) in params.iter().enumerate() {
            let c = self.g.c_ty(&self.body.local(*p).ty.clone());
            decls.push(format!("{c}* dz_c{i}"));
            addrs.push(match self.names[p.index()].strip_prefix(DEREF) {
                Some(ptr) => Expr::raw(ptr.to_owned()),
                None => Expr::raw(self.names[p.index()].clone()).addr(),
            });
            self.names[p.index()] = format!("{DEREF}dz_c{i}");
        }
        let saved_scopes = std::mem::take(&mut self.scopes);
        let saved_drops = std::mem::take(&mut self.stmt_drops);
        let saved_mark = std::mem::replace(&mut self.stmt_mark, 0);
        let saved_depth = (self.stmt_out_depth, self.stmt_scope_depth);
        let saved_switches = std::mem::replace(&mut self.c_switches, 0);
        let saved_trace = std::mem::replace(&mut self.trace, false);
        let stmts = self.nested(|l| {
            l.stmt_out_depth = l.out.len();
            l.stmt_scope_depth = 0;
            l.block_into(body, Dest::None);
        });
        self.names = saved_names;
        self.scopes = saved_scopes;
        self.stmt_drops = saved_drops;
        self.stmt_mark = saved_mark;
        (self.stmt_out_depth, self.stmt_scope_depth) = saved_depth;
        self.c_switches = saved_switches;
        self.trace = saved_trace;
        let params = if decls.is_empty() { "void".to_owned() } else { decls.join(", ") };
        let mut def = format!("static DZ_COLD DZ_NORETURN void {fname}({params}) {{\n");
        print_block(&stmts, 1, &mut def);
        def.push_str("}\n\n");
        self.lifted.push_str(&def);
        self.push(Stmt::Expr(Expr::call(fname, addrs)));
    }

    /// Whether the `String` a `format!` body makes, its first `let`, is placed in memory
    /// this body frees, which a function lifted out of it could not name.
    fn text_placed_here(&self, body: BlockId) -> bool {
        self.body.block(body).stmts.iter().any(|s| match self.body.stmt(*s).kind {
            StmtKind::Let { init: Some(init), .. } => self.placed_here(init),
            _ => false,
        })
    }

    /// An error's message as a cold function of its own, `text` written through a pointer:
    /// the failing path of a function that may fail, `expect` in a parser, otherwise held a
    /// 600-byte `Formatter` and its calls, which made it too large to inline where it is
    /// called; `json` ran 3% more instructions (T-0617). As [`Self::cold_message`], with
    /// this body's result placement passed on, where the text is built.
    fn cold_text(&mut self, params: &[LocalId], body: BlockId, text: String) {
        let string = self.g.res.lookup(self.g.res.prelude, "String");
        let Some(string) = string.map(|s| Ty::Named { sym: s, args: Vec::new() }) else { return };
        let fname = format!("{}__message{}", self.fn_c_name, self.lifted_count);
        self.lifted_count += 1;
        let mut decls = Vec::new();
        let mut addrs = Vec::new();
        let saved_names = self.names.clone();
        for (i, p) in params.iter().enumerate() {
            let c = self.g.c_ty(&self.body.local(*p).ty.clone());
            decls.push(format!("{c}* dz_c{i}"));
            addrs.push(match self.names[p.index()].strip_prefix(DEREF) {
                Some(ptr) => Expr::raw(ptr.to_owned()),
                None => Expr::raw(self.names[p.index()].clone()).addr(),
            });
            self.names[p.index()] = format!("{DEREF}dz_c{i}");
        }
        // Where the text is built: the heap, with regions off.
        let alloc = self.g.allocator_ptr();
        decls.push(format!("{} {RESULT_PLACEMENT}", self.g.c_ty(&alloc)));
        addrs.push(if self.g.takes_result(&self.body.owner) {
            Expr::raw(RESULT_PLACEMENT)
        } else {
            self.heap_placement()
        });
        decls.push(format!("{}* dz_text", self.g.c_ty(&string)));
        addrs.push(Expr::raw(text).addr());
        let saved_scopes = std::mem::take(&mut self.scopes);
        let saved_drops = std::mem::take(&mut self.stmt_drops);
        let saved_mark = std::mem::replace(&mut self.stmt_mark, 0);
        let saved_depth = (self.stmt_out_depth, self.stmt_scope_depth);
        let saved_switches = std::mem::replace(&mut self.c_switches, 0);
        let saved_trace = std::mem::replace(&mut self.trace, false);
        let stmts = self.nested(|l| {
            l.stmt_out_depth = l.out.len();
            l.stmt_scope_depth = 0;
            l.block_into(body, Dest::Var("(*dz_text)".to_owned(), string.clone()));
        });
        self.names = saved_names;
        self.scopes = saved_scopes;
        self.stmt_drops = saved_drops;
        self.stmt_mark = saved_mark;
        (self.stmt_out_depth, self.stmt_scope_depth) = saved_depth;
        self.c_switches = saved_switches;
        self.trace = saved_trace;
        let params = decls.join(", ");
        let mut def =
            format!("static DZ_COLD void {fname}({params}) {{\n    (void){RESULT_PLACEMENT};\n");
        print_block(&stmts, 1, &mut def);
        def.push_str("}\n\n");
        self.lifted.push_str(&def);
        self.push(Stmt::Expr(Expr::call(fname, addrs)));
    }

    /// `T name = value;`, returning the name.
    fn temp_of(&mut self, ty: &Ty, value: Expr) -> Expr {
        let c = self.g.c_ty(ty);
        let name = self.fresh("t");
        self.push(Stmt::Decl { ty: c, name: name.clone(), init: Some(value) });
        Expr::raw(name)
    }

    /// `#line` for the function's own declaration, as [`Lower::line_of`] writes one for a
    /// statement; `None` where line directives are off.
    fn decl_line(&self) -> Option<String> {
        if self.file_name.is_empty() {
            return None;
        }
        self.g.decl_line(self.body.file, self.body.span)
    }

    /// Puts what comes before a body's first statement, its frame, its regions and a parameter's
    /// guard, at the declaration's line. With no line of its own, each C line of it counted on from
    /// there as the next Dazzle line, so a breakpoint near the top stopped before the lines above
    /// it had run (T-0858).
    fn at_the_head(&self, stmts: &mut Vec<Stmt>) {
        if !self.g.line_directives || self.file_name.is_empty() {
            return;
        }
        let Some(f) = self.g.map.try_get(self.body.file) else { return };
        let line = f.location(self.body.span.start as usize).line;
        stmts.insert(0, Stmt::Line(line, self.file_name.clone()));
    }

    fn line_of(&mut self, span: dz_span::Span) {
        // The statement's line in the function's frame (T-0577), written each time, not once
        // a change of line as `#line` is: a loop comes back to a line already written.
        if self.trace {
            if let Some(f) = self.g.map.try_get(self.body.file) {
                let line = f.location(span.start as usize).line;
                self.push(Stmt::Expr(Expr::raw(format!("{TRACE_LINE}{line}"))));
            }
        }
        if let (Some(lines), Some(f)) =
            (&mut self.profile_lines, self.g.map.try_get(self.body.file))
        {
            let line = f.location(span.start as usize).line;
            let k = lines.iter().rposition(|l| *l == line).unwrap_or_else(|| {
                lines.push(line);
                lines.len() - 1
            });
            let at = format!("{PROFILE_LINE}dz_pw_{}[{k}]", self.fn_c_name);
            self.push(Stmt::Expr(Expr::raw(at)));
        }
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
        let at = (self.at != dz_span::Span::DUMMY).then_some((self.body.file, self.at));
        self.g.unsupported.push((what.into(), at));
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
        // A debug build's function is on the stack a panic prints (T-0577); a value's body is
        // not a function the program calls.
        self.trace = !self.g.optimized && !value_body;
        let in_std = self.g.res.module_of_file(body.file) == Some(self.g.res.prelude);
        self.profile_lines = (self.g.profile.is_some() && !value_body && !in_std).then(Vec::new);
        self.value_body = value_body;
        let kind = if value_body { None } else { out_kind(self.g, body) };
        self.out_form = kind == Some(OutKind::Fallible);
        self.out_value = kind == Some(OutKind::Value);
        if self.out_value || self.out_form {
            self.nrv = nrv_local(self.g, body);
            if let Some(l) = self.nrv {
                self.names[l.index()] = format!("{DEREF}{OUT_VALUE}");
            }
        }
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
        // A constant array of literals is read where it is: its function gives its address.
        let in_place = constant_text(self.g, body);
        if in_place.is_some() {
            self.ret_c = format!("{}*", self.ret_c);
        }
        self.find_moves();
        self.arrays_viewed = storage::arrays_viewed(body, self.g.table);
        self.arrays_sliced = dz_flow::ties::arrays_sliced(body, self.g.table, self.g.res);
        let mut params = Vec::new();
        // The parameters' names, which the out form's wrapper passes on.
        let mut args = Vec::new();
        // The parameters taken by value that the body drops.
        let mut owned = Vec::new();
        self.scopes.push(Scope { drops: Vec::new(), lp: None });
        let is_ctor = matches!(body.owner, BodyOwner::Ctor { .. });
        let self_behind = self_behind_pointer(body);
        for (i, &p) in body.params.iter().enumerate() {
            let local = body.local(p);
            if i < body.captures {
                // A closure's capture is read from its environment, an array of addresses
                // in the order of its first parameters (spec §7.8).
                if i == 0 {
                    params.push(format!("void* {CLOSURE_ENV}"));
                    args.push(CLOSURE_ENV.to_owned());
                }
                let c = self.g.c_ty(&local.ty);
                // A capture C holds by value, `&str` or a slice, is behind its address.
                let init = if c.ends_with('*') {
                    Expr::raw(format!("({c})((void**){CLOSURE_ENV})[{i}]"))
                } else {
                    Expr::raw(format!("*({c}*)((void**){CLOSURE_ENV})[{i}]"))
                };
                let name = self.names[p.index()].clone();
                self.push(Stmt::Decl { ty: c, name, init: Some(init) });
                continue;
            }
            if is_ctor && local.name == "self" {
                continue;
            }
            if self_behind && Some(&p) == body.params.first() && !matches!(local.ty, Ty::Ref { .. })
            {
                // A destructor's or copy constructor's `self` is the object in place: a
                // pointer here, read as `*self`, and never dropped by the body.
                let c = self.g.c_ty(&local.ty);
                params.push(format!("{c}* self"));
                args.push("self".to_owned());
                self.names[p.index()] = "self".to_owned();
                self.self_ptr = Some(p);
                continue;
            }
            let c = self.g.c_ty(&local.ty);
            params.push(format!("{c} {}", self.names[p.index()]));
            args.push(self.names[p.index()].clone());
            // A parameter taken by value is the callee's to drop (spec §6.5).
            if let Some(glue) = self.g.drop_glue(&local.ty) {
                let n = self.names[p.index()].clone();
                owned.push(n.clone());
                self.drop_local(p, Expr::raw(n).addr(), glue);
            }
        }
        // Where the caller wants the result built, past the parameters it writes (spec §14.6).
        let closure = matches!(body.owner, BodyOwner::Closure { .. });
        if self.g.takes_result(&body.owner) {
            let c = self.g.c_ty(&self.g.allocator_ptr());
            params.push(format!("{c} {RESULT_PLACEMENT}"));
            args.push(RESULT_PLACEMENT.to_owned());
        } else if closure && self.g.passes_result(&ret) {
            // A call through a `view fn` passes one for a result that keeps its allocator;
            // a closure builds its result on the heap, as nothing placed it.
            let c = self.g.c_ty(&self.g.allocator_ptr());
            params.push(format!("{c} dz_unplaced"));
            args.push("dz_unplaced".to_owned());
        }
        // A closure's function is named only by the function it is written in.
        let linkage = if closure { "static " } else { "" };
        let wrapper_params = if params.is_empty() { "void".to_owned() } else { params.join(", ") };
        let has_value = !matches!(body.ret, Ty::Void);
        if self.out_form {
            if has_value {
                let c = self.g.c_ty(&body.ret);
                params.push(format!("{c}* {OUT_VALUE}"));
            }
            let err = self.g.error_c();
            params.push(format!("{err}* {OUT_ERROR}"));
        }
        if self.out_value {
            params.push(format!("{}* {OUT_VALUE}", self.ret_c));
        }
        let never = never_returns(body);
        let value_wrapper = self.out_value.then(|| {
            let rc = &self.ret_c;
            let wproto = format!("{linkage}{rc} {name}({wrapper_params})");
            let mut pass = args.clone();
            pass.push("&dz_r".to_owned());
            // `dz_r`: a parameter may be named `r`.
            let def = format!(
                "{wproto} {{\n    {rc} dz_r;\n    {name}{OUT_SUFFIX}({});\n    return dz_r;\n}}\n",
                pass.join(", ")
            );
            (wproto, def)
        });
        let wrapper = value_wrapper.or_else(|| self.out_form.then(|| {
            let rc = &self.ret_c;
            let wproto = format!("{linkage}{rc} {name}({wrapper_params})");
            let mut pass = args.clone();
            if has_value {
                pass.push("&dz_r.value".to_owned());
            }
            pass.push("&dz_r.error".to_owned());
            // Zeroed first: the side the call does not write is copied out with the rest.
            let def = format!(
                "{wproto} {{\n    {rc} dz_r;\n    memset(&dz_r, 0, sizeof dz_r);\n    dz_r.ok = {name}{OUT_SUFFIX}({});\n    return dz_r;\n}}\n",
                pass.join(", ")
            );
            (wproto, def)
        }));
        // Unused where nothing the body returns is built by it.
        if self.g.takes_result(&body.owner) {
            self.push(Stmt::Expr(Expr::raw(format!("(void){RESULT_PLACEMENT}"))));
        }
        self.tie_guards();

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
            // A field the constructor's opening assignments build is built once, from its
            // value: its default does not run first (T-0263, r149).
            let opening = self.ctor_opening(&value_ty);
            let skip: Vec<usize> = opening.iter().map(|(i, _)| *i).collect();
            // A constructor that takes a placement builds its fields' defaults there too,
            // where its struct is placed (T-0398).
            let placed = self.g.takes_result(&body.owner)
                && matches!(&value_ty, Ty::Named { sym, .. }
                    if self.g.defaults_take_placement(*sym, &skip));
            let init = match (&value_ty, opening.is_empty()) {
                (Ty::Named { sym, args }, _) if placed => Expr::call(
                    self.g.default_except_in(*sym, args, &skip, true),
                    vec![Expr::raw(RESULT_PLACEMENT)],
                ),
                (Ty::Named { sym, args }, false) => {
                    Expr::call(self.g.default_except(*sym, args, &skip), vec![])
                }
                _ => self.g.default_value(&value_ty),
            };
            self.ctor_init_targets = opening.iter().map(|(_, t)| *t).collect();
            if by_ref {
                self.bind_local(false, c.clone(), "self_value", init);
                let ptr = self.g.c_ty(&local.ty);
                self.push(Stmt::Decl {
                    ty: ptr,
                    name: self.names[s.index()].clone(),
                    init: Some(Expr::raw("&self_value")),
                });
            } else {
                let name = self.names[s.index()].clone();
                self.bind_local(false, c, &name, init);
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
                let table = self.g.table;
                if let Some(bsig) = table.struct_sig(bsym) {
                    let tys = self.g.table.field_types(bsym, &bargs, &bsig.fields);
                    for (f, ft) in bsig.fields.iter().zip(&tys) {
                        let place = target.clone().field(field_name(f));
                        if let Some(glue) = self.g.drop_glue(ft) {
                            self.push(Stmt::Expr(Expr::call(glue, vec![place.clone().addr()])));
                        }
                        let value = t.clone().field(field_name(f));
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
        } else if let Some(init) = in_place {
            // A constant array C can write out is one object, as the C++ output's `inline
            // const` is, not built again at every use. Its function gives its address, which
            // every use reads through, so no compiler copies it out first. Nothing writes it:
            // the cast only drops the `const` C's own types do not carry.
            let c = self.ret_c.trim_end_matches('*').to_owned();
            let ty = format!("static const {c}");
            self.push(Stmt::Decl { ty, name: "dz_k".to_owned(), init: Some(Expr::raw(init)) });
            self.push(Stmt::Return(Some(Expr::raw(format!("({c}*)&dz_k")))));
        } else {
            self.block_stmts(root, Dest::Return);
        }
        // Its last statement may be a call C does not know never returns (a formatted
        // panic's), and gcc and clang warn that a `noreturn` function might.
        if never {
            self.push(Stmt::Expr(Expr::unreachable()));
        }
        self.scopes.pop();

        let mut stmts = self.out.pop().unwrap_or_default();
        if !crate::moved::makes_pointers_by_cast(body) {
            let slot = self.nrv.map(|_| OUT_VALUE);
            crate::moved::elide_body(&mut stmts, &self.g.silent_drops, &owned, slot, self.g.scrub);
        }
        // The line memory is charged to is the caller's again at each way out (T-0511).
        if let Some(lines) = self.profile_lines.take() {
            crate::ir::drop_idle_lines(&mut stmts);
            let array = format!("dz_pw_{name}");
            let mut text = self.lifted.clone();
            print_block(&stmts, 0, &mut text);
            if text.contains(&format!("{PROFILE_LINE}{array}[")) {
                if !never {
                    let ret = if self.out_form {
                        Some("bool".to_owned())
                    } else if self.out_value || self.ret_c == "void" {
                        None
                    } else {
                        Some(self.ret_c.clone())
                    };
                    let enter = vec![Stmt::Decl {
                        ty: "dz_prof_site* const".to_owned(),
                        name: "dz_pa".to_owned(),
                        init: Some(Expr::raw("dz_prof_at")),
                    }];
                    wrap_exits(&mut stmts, enter, "dz_prof_at = dz_pa", "dz_pa_r", ret.as_deref());
                }
                let label = profile_name(self.g, &body.owner).unwrap_or_else(|| name.to_owned());
                let sites: Vec<String> =
                    lines.iter().map(|line| self.profile_site(&label, *line)).collect();
                // Before the functions lifted out of this one, which are at its lines too.
                self.lifted.insert_str(
                    0,
                    &format!("static dz_prof_site {array}[] = {{{}}};\n", sites.join(", ")),
                );
            }
        }
        // A debug build's frame (T-0577), linked first and unlinked at each way out.
        if self.trace {
            let ret = if self.out_form {
                Some("bool".to_owned())
            } else if self.out_value || self.ret_c == "void" {
                None
            } else {
                Some(self.ret_c.clone())
            };
            let site = format!("dz_ts_{name}");
            let line = self
                .g
                .map
                .try_get(body.file)
                .map_or(0, |f| f.location(body.span.start as usize).line);
            let enter = vec![
                Stmt::Decl {
                    ty: "dz_trace_frame".to_owned(),
                    name: "dz_tf".to_owned(),
                    init: Some(Expr::raw(format!("{{&{site}, dz_trace_top, {line}}}"))),
                },
                Stmt::Expr(Expr::raw("dz_trace_top = &dz_tf")),
            ];
            wrap_exits(&mut stmts, enter, "dz_trace_top = dz_tf.prev", "dz_tr_r", ret.as_deref());
            let label = profile_name(self.g, &body.owner).unwrap_or_else(|| name.to_owned());
            self.lifted.push_str(&format!(
                "static const dz_trace_site {site} = {{\"{}\", \"{}\"}};\n",
                crate::c_string_text(&label),
                crate::c_string_text(&self.location_file),
            ));
        }
        // `dz build --profile` times the function (T-0510): not a value's body, nor one that
        // never returns, nor an `#[inline]` one, whose time is its caller's, as it is when the
        // C compiler inlines it, and which an entry and an exit would make look slow.
        if self.g.profile.is_some()
            && !value_body
            && !never
            && !self.g.inline_spans.contains(&(body.file, body.span))
            && (!small_body(body) || self.root_of_a_run(&body.owner))
        {
            let ret = if self.out_form {
                Some("bool".to_owned())
            } else if self.out_value || self.ret_c == "void" {
                None
            } else {
                Some(self.ret_c.clone())
            };
            let site = format!("dz_ps_{name}");
            time_body(&mut stmts, &site, ret.as_deref());
            let label = profile_name(self.g, &body.owner).unwrap_or_else(|| name.to_owned());
            let line = self
                .g
                .map
                .try_get(body.file)
                .map_or(0, |f| f.location(body.span.start as usize).line);
            self.lifted.push_str(&format!(
                "static dz_prof_site {site} = {{\"{}\", \"{}\", {line}, 0}};\n",
                crate::c_string_text(&label),
                crate::c_string_text(&self.file_name),
            ));
        }
        // A parameter or local the C never names is marked so, or `-Wall -Wextra` warns
        // (invariant 7): `std`'s allocators ignore their `align` and source location, and a
        // method may never read `self`. Decided on the C as it stands, since a read Dazzle
        // makes may be gone (a drop `elide_body` removed) and the lowering adds locals of
        // its own. A local Dazzle only writes is marked too: C would warn it is set, not used.
        let unread = self.unread();
        self.at_the_head(&mut stmts);
        let (text, named) = print_marked(&mut stmts, &params, &unread);
        let params: Vec<String> = params
            .into_iter()
            .map(|p| match last_identifier(&p) {
                Some(n) if named.get(n) == Some(&0) => format!("DZ_UNUSED {p}"),
                _ => p,
            })
            .collect();
        let params = if params.is_empty() { "void".to_owned() } else { params.join(", ") };
        // A function that never returns says so, as the C++ output's `[[noreturn]]`:
        // `List`'s `list_index_out_of_bounds`, which every checked index calls on failure.
        // Without it the C compiler must assume the call returns, having changed any memory,
        // so it reloads the list after each check and keeps checks it could merge or drop:
        // `astar`'s `List::swap` ran eight times the instructions of the C++ output's.
        let noreturn = if never { "DZ_NORETURN " } else { "" };
        // One with a C result is `DZ_NORETURN_VALUE`, which msvc leaves out (C4646, T-0713).
        let noreturn_value = if never { "DZ_NORETURN_VALUE " } else { "" };
        let proto = if self.out_form {
            format!("{linkage}{noreturn_value}bool {name}{OUT_SUFFIX}({params})")
        } else if self.out_value {
            format!("{linkage}{noreturn}void {name}{OUT_SUFFIX}({params})")
        } else if self.ret_c == "void" {
            format!("{linkage}{noreturn}void {name}({params})")
        } else {
            format!("{linkage}{noreturn_value}{} {name}({params})", self.ret_c)
        };
        // What was lifted out of the body comes first, so the body can name it, at the
        // declaration's line too: it is this function's C (T-0410).
        let lifted = std::mem::take(&mut self.lifted);
        let line = self.decl_line();
        let mut def = String::new();
        if let (Some(line), false) = (&line, lifted.is_empty()) {
            def.push_str(line);
        }
        def.push_str(&lifted);
        // The signature at the declaration's line, or it is at whatever line came last, the
        // previous function's last statement, in another file as often as not, and so is
        // what a C compiler says of the function as a whole (T-0458).
        if let Some(line) = &line {
            def.push_str(line);
        }
        // Its out form's wrapper is written after the body's last statement: the same line.
        let wrapper = wrapper.map(|(proto, def)| match &line {
            Some(line) => (proto, format!("{line}{def}")),
            None => (proto, def),
        });
        def.push_str(&format!("{proto} {{\n"));
        def.push_str(&text);
        def.push_str("}\n");
        Lowered { proto, def, wrapper }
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
        if let Some(k) = glue.strip_prefix(DEFER) {
            return Stmt::Block(self.defers[k.parse::<usize>().unwrap_or(0)].clone());
        }
        if let Some(k) = glue.strip_prefix(PARTS) {
            return Stmt::Block(self.part_drops[k.parse::<usize>().unwrap_or(0)].clone());
        }
        if let Some((flag, glue)) = glue.strip_prefix(HELD).and_then(|g| g.split_once(HELD_GLUE)) {
            return Stmt::If {
                cond: Expr::raw(flag),
                then: vec![Stmt::Expr(Expr::call(glue.to_owned(), vec![place.clone()]))],
                els: Vec::new(),
            };
        }
        Stmt::Expr(Expr::call(glue.to_owned(), vec![place.clone()]))
    }

    /// Drops every scope from `depth` out, innermost first, without ending them: what a
    /// `return`, `break` or `continue` runs before it jumps.
    fn drop_scopes_from(&mut self, depth: usize) {
        let kept = self.returned_local.take();
        let mut calls = Vec::new();
        for scope in self.scopes[depth..].iter().rev() {
            for (place, glue) in scope.drops.iter().rev() {
                if kept.as_ref().is_some_and(|k| *k == place.text()) {
                    continue;
                }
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
        let marked = u32::from(self.body.unsafe_blocks.contains(&id));
        self.unsafe_depth += marked;
        self.block_stmts_in(id, dest);
        self.unsafe_depth -= marked;
    }

    fn block_stmts_in(&mut self, id: BlockId, dest: Dest) {
        if self.regions.contains(&id) {
            self.open_region(id);
        }
        if self.shared.contains(&id) {
            self.open_shared(id);
        }
        let block = self.body.block(id);
        let n = block.stmts.len();
        for (i, &s) in block.stmts.iter().enumerate() {
            let last = i + 1 == n;
            // A `void` function's last expression that has a value, `COUNT.add(1)`, is a
            // statement whose value is dropped, not the body's value: in a `!-> void` body's
            // out form there is no `dz_out` to write it to (T-0637).
            // A constant's or a default's body is its value, whatever `ret` says: its C returns
            // it.
            let discarded = matches!(dest, Dest::Return)
                && matches!(self.body.ret, Ty::Void)
                && !self.value_body
                && matches!(&self.body.stmt(s).kind, StmtKind::Expr(e)
                    if !matches!(self.ty(*e), Ty::Void | Ty::Never));
            if last && !matches!(dest, Dest::None) && !discarded {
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
                        // An enum's `switch` whose every arm returns: C sees a path past it,
                        // which only a value no variant names takes (an enum from C's).
                        let open_switch = self.out.last().and_then(|o| o.last()).is_some_and(|s| {
                            matches!(s, Stmt::Switch { default: None, closed: false, .. })
                        });
                        if !void && matches!(dest, Dest::Return) && open_switch {
                            self.push(Stmt::Expr(Expr::unreachable()));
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
            let ok = self.ok_result();
            self.push(Stmt::Return(Some(ok)));
        } else if matches!(dest, Dest::Return)
            && !self.ends_in_jump()
            && !matches!(self.body.ret, Ty::Void)
        {
            // The checker proved every path returns (spec §6.8), as a `switch` whose every
            // arm does; C cannot see it.
            self.push(Stmt::Expr(Expr::unreachable()));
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
        // Where this statement's own work goes, for a value a branch of it makes that lives
        // to the end of the block (`held`).
        let outer = (self.stmt_out_depth, self.stmt_scope_depth);
        self.stmt_out_depth = self.out.len();
        self.stmt_scope_depth = self.scopes.len();
        let in_cond = std::mem::take(&mut self.in_while_cond);
        self.stmt_inner(id);
        self.in_while_cond = in_cond;
        (self.stmt_out_depth, self.stmt_scope_depth) = outer;
        self.parallel_result_taken(id);
    }

    /// Once the `let` after a `parallel` block has moved a call's result out of the local
    /// the call wrote it into, that local's drop leaves its scope: it would run on the value
    /// the move left, and a program's own `drop` would be seen to run on nothing. An `or`
    /// clause that leaves before this still drops what the later lines made.
    fn parallel_result_taken(&mut self, id: StmtId) {
        if self.parallel_results.is_empty() {
            return;
        }
        let init = match self.body.stmt(id).kind {
            StmtKind::Let { init: Some(e), .. } | StmtKind::LetTuple { init: e, .. } => e,
            _ => return,
        };
        let mut e = init;
        let read = loop {
            match &self.body.expr(e).kind {
                ExprKind::Move(inner) => e = *inner,
                ExprKind::Or { operand, .. } => e = *operand,
                ExprKind::Local(l) => break *l,
                _ => return,
            }
        };
        let Some(at) = self.parallel_results.iter().position(|r| *r == read) else { return };
        self.parallel_results.swap_remove(at);
        let place = Expr::raw(self.names[read.index()].clone()).addr().text();
        for scope in self.scopes.iter_mut().rev() {
            if let Some(i) = scope.drops.iter().position(|(p, _)| p.text() == place) {
                scope.drops.remove(i);
                return;
            }
        }
    }

    fn stmt_inner(&mut self, id: StmtId) {
        let s = self.body.stmt(id);
        if !self.never_runs(s) {
            self.line_of(s.span);
        }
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
                    let Some(l) = l else {
                        // `_` discards its part, which no name holds: it is dropped with the
                        // statement's temporaries (T-0560). Reached through a reference, the
                        // tuple is not this statement's to drop.
                        let glue = parts.get(i).and_then(|p| self.g.drop_glue(p));
                        if let (false, Some(glue)) = (through, glue) {
                            self.stmt_drops.push((t.clone().field(format!("v{i}")).addr(), glue));
                        }
                        continue;
                    };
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
                        && !lends_view(&lt)
                        && self.g.trait_object(&lt).is_none();
                    let init = if by_ref { part.addr() } else { part };
                    self.push(Stmt::Decl { ty: c, name: name.clone(), init: Some(init) });
                    if let Some(glue) = self.g.drop_glue(&lt).filter(|_| !self.skips_drop(*l)) {
                        self.drop_local(*l, Expr::raw(name).addr(), glue);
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
                    let outer = std::mem::replace(&mut l.in_while_cond, true);
                    let c = l.expr(cond);
                    l.in_while_cond = outer;
                    // The condition's value is kept before its temporaries are dropped:
                    // `while item.label().len() > n` reads the `String` it then drops, and
                    // `while next(n) != none` a field of the `T?` (T-1037).
                    let c = if l.stmt_drops.len() > l.stmt_mark && !matches!(c, Expr::Raw(_)) {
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
                    if !crate::effects::expr_effects(l.body, cond)
                        && !crate::effects::block_effects(l.body, body)
                    {
                        l.push(Stmt::Expr(Expr::raw("DZ_LOOP_ALIVE()")));
                    }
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
            StmtKind::For { bindings, subject, body, shape, label, parallel } => {
                // The loop sits in a scope of its own, which drops the temporaries its subject
                // made once the loop is over (`for x in make_list()`).
                self.scopes.push(Scope { drops: Vec::new(), lp: None });
                if *parallel {
                    self.parallel_for(bindings, *subject, *body, *shape);
                } else {
                    self.for_loop(bindings, *subject, *body, *shape, label.as_ref().map(|l| l.id));
                }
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
            StmtKind::Parallel { calls, results } => {
                let (calls, results) = (calls.clone(), results.clone());
                self.parallel(&calls, &results);
            }
            StmtKind::Item(_) | StmtKind::Error => {}
        }
        self.flush_stmt_drops();
    }

    /// A place in the program as the profiler's C holds it, not yet given its number.
    fn profile_site(&self, label: &str, line: u32) -> String {
        format!(
            "{{\"{}\", \"{}\", {line}, 0}}",
            crate::c_string_text(label),
            crate::c_string_text(&self.file_name),
        )
    }

    /// Declares the region of block `id` (spec §14.6, T-0117): a `ScopeArena`, first in its
    /// block and first among what its scope drops, so it is dropped last, after every value
    /// the block placed in it.
    fn open_region(&mut self, id: BlockId) {
        let Some(sym) = self.g.res.lookup(self.g.res.prelude, "ScopeArena") else { return };
        let ty = Ty::Named { sym, args: Vec::new() };
        let c = self.g.c_ty(&ty);
        // Built on the heap: nothing places a value made at its defaults.
        let v = self.g.default_built(&ty, None);
        let name = region_name(id);
        self.push(Stmt::Decl { ty: c, name: name.clone(), init: Some(v) });
        // The region's site, a hash of where its block starts, by which
        // the region stack tells a region that recurs from a one-off. The
        // file is named by its module and its path inside the module's
        // folder, `/` between, so a program's sites are the same wherever
        // it is checked out and on every system (T-0490): which of them
        // share a slot of the stack's table must not depend on the folder.
        let span = self.body.block(id).span;
        let key = match self.g.map.try_get(self.body.file) {
            Some(f) => {
                let l = f.location(span.start as usize);
                let module = self.g.res.module_of_file(self.body.file).map(|m| self.g.ws.module(m));
                let path = match module {
                    Some(m) => {
                        let inside = f.path().strip_prefix(&m.root_dir).unwrap_or(f.path());
                        let parts: Vec<String> = inside
                            .components()
                            .map(|c| c.as_os_str().to_string_lossy().into_owned())
                            .collect();
                        format!("{}:{}", m.name, parts.join("/"))
                    }
                    None => f.path().display().to_string(),
                };
                format!("{path}:{}:{}", l.line, l.column)
            }
            None => format!("{}", span.start),
        };
        // What the profiler's report calls it, by the same number (T-0511).
        if self.g.profile.is_some() {
            let line = self
                .g
                .map
                .try_get(self.body.file)
                .map_or(0, |f| f.location(span.start as usize).line);
            let label =
                profile_name(self.g, &self.body.owner).unwrap_or_else(|| self.fn_c_name.clone());
            let region = format!("dz_pr_{}_{}", self.fn_c_name, self.profile_regions);
            self.profile_regions += 1;
            self.lifted.push_str(&format!(
                "static dz_prof_region {region} = {{{}, {}u, 0}};\n",
                self.profile_site(&label, line),
                crate::region_site(&key),
            ));
            self.push(Stmt::Expr(Expr::raw(format!("dz_prof_region_open(&{region})"))));
        }
        self.push(Stmt::Assign {
            place: Expr::raw(format!("{name}.m_site")),
            op: "=",
            value: Expr::raw(format!("{}u", crate::region_site(&key))),
        });
        if let Some(glue) = self.g.drop_glue(&ty) {
            self.scopes.last_mut().unwrap().drops.insert(0, (Expr::raw(name).addr(), glue));
        }
    }

    /// Declares the shared region of block `id` (T-0521): a `SharedArena`, dropped after every
    /// value the block placed in it, as a region is.
    fn open_shared(&mut self, id: BlockId) {
        let Some(sym) = self.g.res.lookup(self.g.res.prelude, "SharedArena") else { return };
        let ty = Ty::Named { sym, args: Vec::new() };
        let c = self.g.c_ty(&ty);
        let v = self.g.default_value(&ty);
        let name = shared_name(id);
        self.push(Stmt::Decl { ty: c, name: name.clone(), init: Some(v) });
        if let Some(glue) = self.g.drop_glue(&ty) {
            self.scopes.last_mut().unwrap().drops.insert(0, (Expr::raw(name).addr(), glue));
        }
    }

    /// Where a call placed anywhere but the heap has its placement, and where that is.
    fn placed(&self, call: ExprId) -> Option<(usize, dz_flow::placement::Placed)> {
        self.placement.as_ref()?.placed(call)
    }

    /// What the call being lowered passes for its result placement.
    fn result_arg(&mut self) -> Expr {
        match self.call_expr {
            Some(e) => self.call_placement(e),
            None => self.heap_placement(),
        }
    }

    /// The heap's placement, `Allocators::Global`, as a `^mut Allocator`.
    fn heap_placement(&mut self) -> Expr {
        let ty = self.g.allocator_ptr();
        match self.g.res.lookup(self.g.res.prelude, "Allocators") {
            Some(sym) => self.assoc_const(sym, "Global", &ty),
            None => self.unsupported("`#placement` with no `Allocators`"),
        }
    }

    /// What `call`, to a function that takes a result placement, passes for it (spec §14.6,
    /// T-0117): the region of its block, this body's own result placement, or the heap.
    /// Placement in a container's home or an owner's arena is not built yet: the heap.
    fn call_placement(&mut self, call: ExprId) -> Expr {
        use dz_flow::placement::Placed;
        let placed = self.placed(call).map(|(_, p)| p);
        match placed {
            Some(Placed::Region(block)) if self.regions.contains(&block) => {
                let Some(sym) = self.g.res.lookup(self.g.res.prelude, "ScopeArena") else {
                    return self.heap_placement();
                };
                let arena = Ty::Named { sym, args: Vec::new() };
                let r = Ty::Ref { mutable: true, inner: std::rc::Rc::new(arena) };
                let v = Expr::raw(region_name(block)).addr();
                let ty = self.g.allocator_ptr();
                self.coerce(v, &r, &ty)
            }
            Some(Placed::Shared(block)) if self.shared.contains(&block) => {
                let Some(sym) = self.g.res.lookup(self.g.res.prelude, "SharedArena") else {
                    return self.heap_placement();
                };
                let arena = Ty::Named { sym, args: Vec::new() };
                let r = Ty::Ref { mutable: true, inner: std::rc::Rc::new(arena) };
                let v = Expr::raw(shared_name(block)).addr();
                let ty = self.g.allocator_ptr();
                self.coerce(v, &r, &ty)
            }
            Some(Placed::Result) if self.g.takes_result(&self.body.owner) => {
                Expr::raw(RESULT_PLACEMENT)
            }
            Some(Placed::Home(container)) => {
                self.home_placement(container).unwrap_or_else(|| self.heap_placement())
            }
            Some(Placed::Arena { owner, field }) => {
                self.arena_placement(owner, field).unwrap_or_else(|| self.heap_placement())
            }
            _ => self.heap_placement(),
        }
    }

    /// The allocator a container keeps, reached through its fields (D-0097): where a call
    /// placed in the container's home builds. A container that keeps none itself is read
    /// through its parts, the first that is neither the heap nor null, else the first: a part
    /// may be on the heap, which lives longer, while the container is in a region, as after
    /// `take` (T-0564), and any part's allocator lives as long as the container.
    fn home_placement(&mut self, container: ExprId) -> Option<Expr> {
        let ty = self.ty(container).clone();
        let paths = dz_flow::placement::home_paths(self.g.table, &ty, HOME_PARTS);
        let through = matches!(ty, Ty::Ref { .. } | Ty::Ptr { .. });
        let reach = |base: Expr, path: &[String], arrow: bool| {
            path.iter().enumerate().fold(base, |v, (i, f)| {
                let f = names::field(f);
                if i == 0 && arrow {
                    v.arrow(f)
                } else {
                    v.field(f)
                }
            })
        };
        let first = paths.first()?.clone();
        let v = self.expr(container);
        if paths.len() == 1 {
            return Some(reach(v, &first, through));
        }
        // The container once, by its address, since it may be a call's result.
        let base = if through {
            let c = self.g.c_ty(&ty);
            let name = self.fresh("p");
            self.push(Stmt::Decl { ty: c, name: name.clone(), init: Some(v) });
            Expr::raw(name)
        } else {
            self.pointer_temp(&ty, v)
        };
        let heap = self.heap_placement();
        let alloc = self.g.allocator_ptr();
        let heap = self.temp_of(&alloc, heap);
        // From the last part back: `a kept ? a : (b kept ? b : … : first)`.
        let mut chosen = reach(base.clone(), &first, true);
        for path in paths.iter().rev() {
            let part = reach(base.clone(), path, true);
            let data = part.clone().field("data");
            let set = Expr::Binary("!=", Box::new(data.clone()), Box::new(Expr::raw("NULL")));
            let off_heap = Expr::Binary("!=", Box::new(data), Box::new(heap.clone().field("data")));
            let kept = Expr::Binary("&&", Box::new(set), Box::new(off_heap));
            chosen = Expr::Cond(Box::new(kept), Box::new(part), Box::new(chosen));
        }
        Some(chosen)
    }

    /// The arena `owner` keeps for its field `field` (T-0120), made the first time from
    /// the allocator the field's container keeps, as a `^mut Allocator`.
    fn arena_placement(&mut self, owner: ExprId, field: usize) -> Option<Expr> {
        let oty = self.ty(owner).clone();
        let Ty::Named { sym, args } = oty.peeled_refs().clone() else { return None };
        let (_, f) = self.g.arena_fields(sym).into_iter().find(|(i, _)| *i == field)?;
        let s = self.g.table.struct_sig(sym)?;
        let fty = self.g.table.field_types(sym, &args, &s.fields).get(field)?.clone();
        let path = dz_flow::placement::home_path(self.g.table, &fty)?;
        let from = self.g.owner_arena_ptr()?;
        self.g.arena_fns()?;
        let o = self.expr(owner);
        let by_ptr = matches!(oty, Ty::Ref { .. } | Ty::Ptr { .. });
        let at = |o: Expr, name: String| if by_ptr { o.arrow(name) } else { o.field(name) };
        let slot = at(o.clone(), crate::arena_slot(&f)).addr();
        let mut parent = at(o, f);
        for p in path {
            parent = parent.field(names::field(&p));
        }
        let arena = Expr::call("dz_arena_get", vec![slot, parent]);
        let alloc = self.g.allocator_ptr();
        Some(self.coerce(arena, &from, &alloc))
    }

    /// After `self.f.clear()`, where `self` keeps an arena for `f` (T-0120): the reset of
    /// that arena, since nothing in it is alive any more.
    fn arena_cleared(&mut self, recv: ExprId) -> Option<Expr> {
        let field = self.g.placements?.arenas().field_of_self(self.body, recv)?;
        let index = field.index;
        let ExprKind::Field { base, .. } = self.body.expr(recv).kind else { return None };
        let bty = self.ty(base).clone();
        let Ty::Named { sym, .. } = bty.peeled_refs() else { return None };
        let (_, f) = self.g.arena_fields(*sym).into_iter().find(|(i, _)| *i == index)?;
        self.g.arena_fns()?;
        let b = self.expr(base);
        let slot = if matches!(bty, Ty::Ref { .. } | Ty::Ptr { .. }) {
            b.arrow(crate::arena_slot(&f))
        } else {
            b.field(crate::arena_slot(&f))
        };
        Some(Expr::call("dz_arena_reset", vec![slot]))
    }

    /// Whether `l`'s drop is left to its region's release (T-0118): everything it owns is
    /// in the region, which frees it all at once. In a generic body that is decided for the
    /// instance, whose types are concrete (T-0147).
    fn skips_drop(&self, l: LocalId) -> bool {
        let Some(p) = &self.placement else { return false };
        p.skips_drop(l)
            || (p.skips_drop_per_instance(l)
                && dz_flow::release::instance_skips_drop(
                    self.g.hir,
                    self.g.table,
                    self.g.res,
                    self.body,
                    l,
                ))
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
        // The local this body returns is its caller's place, written, not declared.
        let nrv = self.nrv == Some(l);
        let out_place = Expr::raw(OUT_VALUE).deref();
        match init {
            Some(e) => {
                let et = self.ty(e).clone();
                if !nrv {
                    if let Some(place) = self.or_in_place(e, &lt) {
                        // Nothing to drop: `or_in_place` takes no type that has.
                        self.names[l.index()] = place;
                        return;
                    }
                }
                if self.is_control(e) {
                    let target = if nrv {
                        out_place.text()
                    } else {
                        self.push(Stmt::Decl { ty: c, name: name.clone(), init: None });
                        name.clone()
                    };
                    self.value_into(e, Dest::Var(target, lt.clone()));
                } else {
                    // A call in the value out form builds the value where it goes: in the
                    // local, or in this body's caller's place.
                    let direct = matches!(self.body.expr(e).kind, ExprKind::Call { .. })
                        && self.g.mangle(&et) == self.g.mangle(&lt);
                    if direct {
                        let slot = if nrv {
                            OutSlot::Ptr(Expr::raw(OUT_VALUE))
                        } else {
                            OutSlot::Decl(c.clone(), name.clone())
                        };
                        self.out_req = Some(OutReq { value: Some(slot), error: None });
                        self.out_used = false;
                    }
                    let v = self.expr(e);
                    self.out_req = None;
                    if std::mem::take(&mut self.out_used) {
                        self.push(Stmt::Expr(v));
                    } else {
                        let v = self.coerce(v, &et, &lt);
                        self.bind_local(nrv, c, &name, v);
                    }
                }
            }
            // `let x: T` runs the constructor with no arguments, when `T` has one
            // (spec §7.2).
            None => {
                // Built on the heap: nothing places a value made at its defaults.
                let v = self.g.default_built(&lt, None);
                self.bind_local(nrv, c, &name, v);
            }
        }
        // Never dropped here: it leaves with every `return` (`nrv_local`). A `!->` body's
        // drops it where it fails, as `*dz_out`, and keeps it where it succeeds.
        if nrv && !self.out_form {
            return;
        }
        let place = if nrv { Expr::raw(OUT_VALUE) } else { Expr::raw(name).addr() };
        if let Some(glue) = self.g.drop_glue(&lt).filter(|_| !self.skips_drop(l)) {
            self.drop_local(l, place, glue);
        }
    }

    /// The locals a move takes on some path (`moves`), each part with its flag: every `move`
    /// of a local, or of a field of one, whose type has a `drop` of the program's in it.
    fn find_moves(&mut self) {
        let body = self.body;
        let mut found: Vec<(LocalId, Vec<usize>)> = Vec::new();
        for (i, x) in body.exprs.iter().enumerate() {
            // A tuple's parts, which a spread passes one by one (spec §8.7, T-0952).
            if let ExprKind::Spread { .. } = x.kind {
                let spread = ExprId(i as u32);
                let Some((l, path)) = moved_path(body, self.spread_place(spread)) else { continue };
                for (index, ty) in self.spread_parts(spread).iter().enumerate() {
                    if ty.has_params()
                        || self.g.drop_glue(ty).is_none()
                        || self.g.drop_is_std_only(ty)
                    {
                        continue;
                    }
                    let mut path = path.clone();
                    path.push(index);
                    if !found.contains(&(l, path.clone())) {
                        found.push((l, path));
                    }
                }
                continue;
            }
            let ExprKind::Move(inner) = x.kind else { continue };
            let ty = body.ty(inner);
            // A pack's elements are still parameters here, each lowered on its own.
            if ty.has_params() || self.g.drop_glue(ty).is_none() || self.g.drop_is_std_only(ty) {
                continue;
            }
            if let Some(m) = moved_path(body, inner) {
                if !found.contains(&m) {
                    found.push(m);
                }
            }
        }
        // Counted apart from `fresh`'s temporaries, so a body's other names are as they were.
        let mut n = 0;
        for (l, path) in found {
            let flag = loop {
                n += 1;
                let name = format!("live_{n}");
                if !self.local_set.contains(&name) {
                    break name;
                }
            };
            // Taken, so no temporary is ever given the same name.
            self.local_set.insert(flag.clone());
            self.moves.entry(l).or_default().push((path, flag));
        }
    }

    /// Puts the drop of local `l`, whose address is `place`, in the innermost scope. Where a
    /// move takes it, or a part of it, on some path, each such part has a flag, declared
    /// here as set and cleared by the move, and the drop runs on what is still there
    /// (spec §6.5, T-0618).
    fn drop_local(&mut self, l: LocalId, place: Expr, glue: String) {
        let entry = match self.moves.get(&l).cloned() {
            Some(parts) => {
                for (_, flag) in &parts {
                    self.push(Stmt::Decl {
                        ty: "bool".into(),
                        name: flag.clone(),
                        init: Some(Expr::raw("true")),
                    });
                    // Read by the drop, which a path that ends in a panic never reaches.
                    self.push(Stmt::Expr(Expr::raw(format!("(void){flag}"))));
                }
                self.live_on.insert(l);
                let ty = self.body.local(l).ty.clone();
                let stmts = self.drop_parts(place.clone().deref(), &ty, &parts);
                self.part_drops.push(stmts);
                format!("{PARTS}{}", self.part_drops.len() - 1)
            }
            None => glue,
        };
        self.scopes.last_mut().unwrap().drops.push((place, entry));
    }

    /// The drop of `place`, a `ty` from which a move may have taken the parts `paths`, each
    /// with the flag that says it is still there: what is there is dropped, in the order the
    /// type's drop would (`Gen::drop_order`), and what was moved is not.
    fn drop_parts(&mut self, place: Expr, ty: &Ty, paths: &[(Vec<usize>, String)]) -> Vec<Stmt> {
        let Some(glue) = self.g.drop_glue(ty) else { return Vec::new() };
        let whole = |place: Expr| vec![Stmt::Expr(Expr::call(glue.clone(), vec![place.addr()]))];
        let (here, deeper): (Vec<_>, Vec<_>) =
            paths.iter().cloned().partition(|(p, _)| p.is_empty());
        let mut out = if deeper.is_empty() {
            whole(place)
        } else {
            match self.g.drop_order(ty) {
                Some(order) => {
                    let mut out = Vec::new();
                    for (i, name, part) in order {
                        let sub: Vec<(Vec<usize>, String)> = deeper
                            .iter()
                            .filter(|(p, _)| p[0] == i)
                            .map(|(p, f)| (p[1..].to_vec(), f.clone()))
                            .collect();
                        out.extend(self.drop_parts(place.clone().field(name), &part, &sub));
                    }
                    out
                }
                // A type whose drop does more than drop its parts has none moved out of it
                // (`DZ0440`).
                None => whole(place),
            }
        };
        for (_, flag) in here {
            out = vec![Stmt::If { cond: Expr::raw(flag), then: out, els: Vec::new() }];
        }
        out
    }

    /// The flags of the parts of `moves` at or under `target`, as paths from it: what a move
    /// may have taken from the place an assignment is about to write.
    fn flags_under(&self, target: ExprId) -> Option<Vec<(Vec<usize>, String)>> {
        let (l, at) = moved_path(self.body, target)?;
        if !self.live_on.contains(&l) {
            return None;
        }
        let parts: Vec<(Vec<usize>, String)> = self
            .moves
            .get(&l)?
            .iter()
            .filter(|(p, _)| p.starts_with(&at))
            .map(|(p, f)| (p[at.len()..].to_vec(), f.clone()))
            .collect();
        (!parts.is_empty()).then_some(parts)
    }

    /// Clears the flag of what the move of `inner` takes, if it has one.
    fn clear_moved_flag(&mut self, inner: ExprId) {
        let Some((l, at)) = moved_path(self.body, inner) else { return };
        self.clear_flag(l, &at);
    }

    /// [`Self::clear_moved_flag`] of the part of `l` at `at`.
    fn clear_flag(&mut self, l: LocalId, at: &[usize]) {
        if !self.live_on.contains(&l) {
            return;
        }
        let flag = self.moves.get(&l).and_then(|m| m.iter().find(|(p, _)| p == at));
        if let Some((_, flag)) = flag.cloned() {
            self.push(Stmt::Assign { place: Expr::raw(flag), op: "=", value: Expr::raw("false") });
        }
    }

    /// Declares local `name`, of C type `c`, as `v`; or, for the local this body returns
    /// (`nrv_local`), writes `v` in its caller's place. A large struct's default is built
    /// where it goes, by its in-place form (`Gen::in_place_defaults`).
    fn bind_local(&mut self, nrv: bool, c: String, name: &str, v: Expr) {
        if let Expr::Call(f, a) = &v {
            if a.is_empty() && self.g.in_place_defaults.contains(f) {
                let p = if nrv {
                    Expr::raw(OUT_VALUE)
                } else {
                    self.push(Stmt::Decl { ty: c, name: name.to_owned(), init: None });
                    Expr::raw(name.to_owned()).addr()
                };
                self.push(Stmt::Expr(Expr::call(format!("{f}{OUT_SUFFIX}"), vec![p])));
                return;
            }
        }
        if nrv {
            let place = Expr::raw(OUT_VALUE).deref();
            self.push(Stmt::Assign { place, op: "=", value: v });
        } else {
            self.push(Stmt::Decl { ty: c, name: name.to_owned(), init: Some(v) });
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

    /// Whether `target` is what a pointer points to, which may be a type deriving from the
    /// pointer's: a base of it copied out is not the value its drop expects.
    fn behind_pointer(&self, target: ExprId) -> bool {
        match self.body.expr(target).kind {
            ExprKind::Deref(_) => true,
            ExprKind::Index { base, .. } => {
                matches!(self.ty(base).peeled_refs(), Ty::Ptr { .. } | Ty::OwnPtr { .. })
            }
            _ => false,
        }
    }

    fn is_poly_ty(&self, ty: &Ty) -> bool {
        matches!(ty, Ty::Named { sym, .. } if self.g.is_poly(*sym))
    }

    fn out_all(&mut self, stmts: impl IntoIterator<Item = Stmt>) {
        for s in stmts {
            self.push(s);
        }
    }

    fn assign(&mut self, target: ExprId, op: AssignOp, value: ExprId, bind: bool) {
        let target_ty = self.ty(target).clone();
        // Assigning to a `&mut T` writes what it refers to, unless a view struct's constructor
        // is binding its reference field (spec §5.2, §6.7).
        // Where what it refers to is itself a reference, `v[0] = &b` on a `List<&i32>`, it is
        // that reference that is written (T-0916).
        let given_ref = matches!(self.ty(value), Ty::Ref { .. });
        let holds_ref = matches!(&target_ty, Ty::Ref { mutable: true, inner }
            if matches!(**inner, Ty::Ref { .. }));
        let through = matches!(target_ty, Ty::Ref { .. }) && (!given_ref || holds_ref) && !bind;
        let ty = match &target_ty {
            Ty::Ref { inner, .. } if through && given_ref => (**inner).clone(),
            _ if through => target_ty.peeled_refs().clone(),
            _ => target_ty,
        };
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
            self.settled(Some(value), &vt, v)
        } else {
            v
        };
        let vt = self.ty(value).clone();
        // `best = hit` into a `Hit?`: the payload is written where it goes and the flag set,
        // as the C++ output's `Opt::set` does (T-0222), rather than built as an optional of
        // its own and copied in whole, which GCC moved through the stack twice.
        let in_place = op == AssignOp::Assign
            && matches!(&ty, Ty::Optional(inner) if **inner == vt && !self.g.niche(inner))
            && !self.ctor_init_targets.contains(&target);
        let v = if op == AssignOp::Assign && !in_place { self.coerce(v, &vt, &ty) } else { v };
        let place = self.place(target);
        let place = if through && !lends_view(self.ty(target)) { place.deref() } else { place };
        let flags = if through { None } else { self.flags_under(target) };
        match op {
            AssignOp::Assign => {
                // The new value is stored before the old one is dropped (spec §6.6, D-0179), so
                // a `drop` that reaches this place finds the new one there. Where the old
                // value's drop runs only `std`'s code nothing can look, and it is dropped where
                // it is, which costs no copy. A constructor's opening assignment builds the
                // field: nothing was there.
                let building = self.ctor_init_targets.contains(&target);
                // What a reference or a pointer says is a base may be a derived struct: its
                // base's fields are written, and only what they held is dropped (T-0807). Taken
                // out first, since a drop leaves zeros over the whole of what it drops, the
                // bytes the derived struct keeps a field in too.
                let behind = through || self.behind_pointer(target);
                let store = if behind { self.g.base_store_fn(&ty) } else { None };
                let seen = !building && (store.is_some() || !self.g.drop_is_std_only(&ty));
                let sliced = store.is_some() && self.is_poly_ty(&ty);
                if in_place {
                    let p = if place.is_simple() {
                        place
                    } else {
                        self.pointer_temp(&ty, place).deref()
                    };
                    let glue = self.g.drop_glue(&ty);
                    let old = glue.as_ref().map(|_| match seen {
                        true => self.temp_of(&ty, p.clone()),
                        false => p.clone(),
                    });
                    let mut drop = glue
                        .zip(old)
                        .map(|(glue, old)| Stmt::Expr(Expr::call(glue, vec![old.addr()])));
                    if !seen {
                        self.out_all(drop.take());
                    }
                    self.push(Stmt::Assign { place: p.clone().field("value"), op: "=", value: v });
                    self.push(Stmt::Assign {
                        place: p.field("has"),
                        op: "=",
                        value: Expr::raw("true"),
                    });
                    self.out_all(drop);
                } else if let Some(glue) = match sliced {
                    true => self.g.exact_drop_glue(&ty),
                    false => self.g.drop_glue(&ty),
                }
                .filter(|_| !building)
                {
                    let p = if place.is_simple() {
                        place.clone()
                    } else {
                        self.pointer_temp(&ty, place.clone()).deref()
                    };
                    let old = match seen {
                        true if sliced => {
                            let taken = Expr::call(self.g.move_out_fn(&ty), vec![p.clone().addr()]);
                            self.temp_of(&ty, taken)
                        }
                        true => self.temp_of(&ty, p.clone()),
                        false => p.clone(),
                    };
                    let mut drops = match &flags {
                        // What a move took is not dropped again (spec §6.5, T-0618).
                        Some(parts) => self.drop_parts(old, &ty, parts),
                        None => vec![Stmt::Expr(Expr::call(glue, vec![old.addr()]))],
                    };
                    if !seen {
                        self.out_all(drops.drain(..));
                    }
                    self.push(stored(store, p, v));
                    self.out_all(drops);
                    for (_, flag) in flags.iter().flatten() {
                        self.push(Stmt::Assign {
                            place: Expr::raw(flag.clone()),
                            op: "=",
                            value: Expr::raw("true"),
                        });
                    }
                } else {
                    self.push(stored(store, place, v));
                }
            }
            _ => {
                let bop = match op {
                    AssignOp::Add => BinaryOp::Add,
                    AssignOp::Sub => BinaryOp::Sub,
                    AssignOp::Mul => BinaryOp::Mul,
                    AssignOp::Div => BinaryOp::Div,
                    AssignOp::Rem => BinaryOp::Rem,
                    AssignOp::BitAnd => BinaryOp::BitAnd,
                    AssignOp::BitOr => BinaryOp::BitOr,
                    AssignOp::BitXor => BinaryOp::BitXor,
                    AssignOp::Shl => BinaryOp::Shl,
                    AssignOp::Shr => BinaryOp::Shr,
                    AssignOp::Assign => unreachable!(),
                };
                let p =
                    if place.is_simple() { place } else { self.pointer_temp(&ty, place).deref() };
                let at = self.body.expr(target).span;
                let value = self.arith(bop, &ty, p.clone(), v, at);
                self.push(Stmt::Assign { place: p, op: "=", value });
            }
        }
    }

    /// The C function of `t`'s constructor that takes no arguments, if it declares one.
    /// `let x: T` in an instance, `T` now `ty` (T-0566): built as `let x: U` is where `U` is
    /// written (`dz_check`'s `default_built`), by the constructor that needs no argument, its
    /// defaults given, or as a literal of its fields' defaults; in the placement chosen for
    /// `e`, which an instance whose type keeps no allocator leaves unused.
    fn defaults(&mut self, e: ExprId, ty: &Ty) -> Expr {
        let Ty::Named { sym, args } = ty else {
            if !matches!(ty, Ty::Tuple(_) | Ty::Array { .. }) {
                return self.g.default_value(ty);
            }
            // Its parts are built in the placement chosen for the whole.
            let placed = self.placed(e).is_some();
            let at = placed.then(|| {
                let p = self.call_placement(e);
                if p.is_simple() { p } else { self.temp_of(&self.g.allocator_ptr(), p) }.text()
            });
            return self.g.default_built(ty, at.as_deref());
        };
        let (sym, args) = (*sym, args.clone());
        let Some(sig) = self.g.table.struct_sig(sym).cloned() else {
            return self.g.default_value(ty);
        };
        let foreign = self.g.ws.module(self.g.res.symbol(sym).module).foreign.is_some();
        if sig.is_union || foreign {
            return self.g.default_value(ty);
        }
        if let Some(index) = self.g.default_ctor(sym) {
            let member = BodyOwner::Ctor { owner: sym, index };
            let fname = self.g.member_name(sym, &args, &member, &format!("new{index}"));
            let body = self.g.member_body(sym, &args, &member);
            if let (Some(fname), Some(b)) = (fname, body) {
                // A `#location` default names where the `let` is (spec §7.2).
                let outer = self.call_span.replace(self.body.expr(e).span);
                let skip =
                    usize::from(b.params.first().is_some_and(|p| b.local(*p).name == "self"));
                let mut defaults = Vec::new();
                for (i, p) in b.params.iter().skip(skip).enumerate() {
                    let Some(d) = b.param_defaults.get(i).copied().flatten() else {
                        self.call_span = outer;
                        return self.unsupported("a constructor with no arguments that needs one");
                    };
                    let v = self.default_arg(&b, d, &format!("{fname}__default{i}"));
                    defaults.push((v, b.local(*p).ty.clone()));
                }
                self.call_span = outer;
                let mut vals = self.defaults_in_order(defaults);
                if self.g.takes_result(&b.owner) {
                    // `T__new0__made` hands on the placement it is given.
                    let made = self.value_body && self.body.owner == b.owner;
                    let p = if made { Expr::raw(RESULT_PLACEMENT) } else { self.call_placement(e) };
                    vals.push(p);
                }
                return Expr::call(fname, vals);
            }
        }
        if sig.ctors.is_empty() && !sig.no_default {
            let n = sig.fields.len();
            return self.struct_lit(sym, &vec![None; n], ty, Some(e));
        }
        self.g.default_value(ty)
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
            // `for i in a..` counts up until the body leaves (spec §10.4): no condition, and
            // a step that panics at `MAX` (T-0051).
            let end = end.map(|e| {
                let e = self.expr(e);
                self.temp_of(&elem, e)
            });
            let at = self.body.expr(subject).span;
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
            let (cond, step) = match end {
                Some(end) if inclusive => {
                    // `a..=MAX` (spec §10.4): stepping past the end would wrap, or overflow a
                    // signed type, so the step is taken only below the end and the last pass
                    // clears a flag instead (T-0387).
                    let go = self.fresh("go");
                    self.push(Stmt::Decl {
                        ty: "bool".into(),
                        name: go.clone(),
                        init: Some(Expr::raw("true")),
                    });
                    let e = end.text();
                    (
                        Expr::raw(format!("{go} && {var} <= {e}")),
                        Expr::raw(format!("{var} < {e} ? (void){var}++ : (void)({go} = false)")),
                    )
                }
                Some(end) => {
                    (Expr::binary("<", Expr::raw(var.clone()), end), Expr::raw(format!("{var}++")))
                }
                // There is no number after `MAX` to count to, so stepping past it panics
                // rather than wrapping to `MIN` or `0` (spec §10.4, the user's call of
                // 2026-12-07); below it, `i++` cannot overflow.
                None => {
                    let Ty::Int(int) = elem.peeled() else {
                        unreachable!("a range counts an integer type (spec §10.4)")
                    };
                    let max = crate::types::int_max(*int);
                    let loc = self.location(at).addr().text();
                    (
                        Expr::raw("true"),
                        Expr::raw(format!(
                            "{var} < {max} ? (void){var}++ : dz_panic_at(\"a range with no end \
                             counted past its type's largest value\", {loc})"
                        )),
                    )
                }
            };
            self.push(Stmt::For {
                init: Box::new(Stmt::Decl { ty: c, name: var.clone(), init: Some(start) }),
                cond,
                step,
                body: stmts,
                brk: info.brk_used.then_some(info.brk),
                cont: info.cont_used.then_some(info.cont),
            });
            return;
        }

        // Anything else is a loop head and the element each pass reaches; the bindings then
        // take it as the shape says (spec §10.4).
        let consuming = shape == hir::ForShape::Consuming;
        // Through a pointer as through a reference: `for x in xs` of an `^[4]i32`.
        let looked = match &subject_ty {
            Ty::Ptr { inner, .. } => inner.peeled_refs().clone(),
            t => t.peeled_refs().clone(),
        };
        let behind = matches!(subject_ty, Ty::Ref { .. } | Ty::Ptr { .. });
        // How many elements the passes have taken, of an array whose drop must know.
        let mut taken: Option<String> = None;
        let (init, cond, step, pass) = match &looked {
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
                // Stepped only below the end, as a literal range is, so an inclusive one
                // ending at its type's `MAX` neither wraps nor overflows (T-0387).
                let go = self.fresh("go");
                self.push(Stmt::Decl {
                    ty: "bool".into(),
                    name: go.clone(),
                    init: Some(Expr::raw("true")),
                });
                (
                    Stmt::Decl {
                        ty: c,
                        name: n.clone(),
                        init: Some(Expr::raw(format!("{r}.start"))),
                    },
                    Expr::raw(format!("{go} && ({r}.inclusive ? {n} <= {r}.end : {n} < {r}.end)")),
                    Expr::raw(format!("{n} < {r}.end ? (void){n}++ : (void)({go} = false)")),
                    pass,
                )
            }
            Ty::Slice { elem, .. } | Ty::ConstSlice(elem) | Ty::Array { elem, .. } => {
                let elem = (**elem).clone();
                let is_array = matches!(looked, Ty::Array { .. });
                let s = self.expr(subject);
                let s = match (behind, is_array) {
                    (true, true) => s.deref(),
                    (true, false) => self.viewed(s, &subject_ty),
                    _ => s,
                };
                // The subject is evaluated once.
                let mut in_place = false;
                let s = if s.is_simple() {
                    s
                } else if is_array && is_lvalue(&s) {
                    in_place = true;
                    let p = self.pointer_temp(&looked, s);
                    p.deref()
                } else {
                    self.temp_of(&looked, s)
                };
                // A consuming loop is given the array, moved out of its place, and so drops
                // it: each pass takes its element, and the drop at the end of the scope around
                // the loop is of what a `break` or a `return` left (spec §10.4, §6.5; T-0440),
                // the elements past the last pass's. A program's own `drop` never runs on one
                // a pass took (§6.4, T-0952); `std`'s find nothing in it, so there the whole
                // array is dropped, in one call.
                // A loop by reference over an array that is no place's, `[a, b]` or a call's,
                // owns it as well: nothing else will drop it (T-0642).
                let made = is_array && !behind && !names_place(self.body, subject);
                if consuming && !in_place && !self.g.drop_is_std_only(&elem) {
                    if let (Some(glue), Ty::Array { len, .. }) = (self.g.drop_glue(&elem), &looked)
                    {
                        let from = self.fresh("taken");
                        self.push(Stmt::Decl {
                            ty: "size_t".into(),
                            name: from.clone(),
                            init: Some(Expr::raw("0")),
                        });
                        let k = self.fresh("i");
                        let left = Expr::Index(
                            Box::new(s.clone().field("v")),
                            Box::new(Expr::raw(k.clone())),
                        );
                        self.part_drops.push(vec![Stmt::For {
                            init: Box::new(Stmt::Decl {
                                ty: "size_t".into(),
                                name: k.clone(),
                                init: Some(Expr::raw(format!("{len}"))),
                            }),
                            // Last first, as a whole array's are.
                            cond: Expr::raw(format!("{k}-- > {from}")),
                            step: Expr::raw("(void)0"),
                            body: vec![Stmt::Expr(Expr::call(glue, vec![left.addr()]))],
                            brk: None,
                            cont: None,
                        }]);
                        let entry = format!("{PARTS}{}", self.part_drops.len() - 1);
                        let at = s.clone().addr();
                        self.scopes.last_mut().expect("a scope").drops.push((at, entry));
                        taken = Some(from);
                    }
                } else if (consuming || made) && !in_place {
                    if let Some(glue) = self.g.drop_glue(&looked) {
                        let at = s.clone().addr();
                        self.scopes.last_mut().expect("a scope").drops.push((at, glue));
                    }
                }
                let (data, len) = match &looked {
                    Ty::Array { len, .. } => (s.clone().field("v"), Expr::raw(format!("{len}"))),
                    _ => (s.clone().field("ptr"), s.clone().field("len")),
                };
                let idx = self.fresh("i");
                let at = Expr::Index(Box::new(data), Box::new(Expr::raw(idx.clone())));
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
                let Some(item_ty) = self.g.requested_body(&get).map(|b| b.ret.clone()) else {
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
                let made = Stmt::Decl { ty: c, name: it, init: Some(s) };
                // The loop took it, and drops it once over, however the loop is left (T-0992).
                let glue = self.g.drop_glue(&iterated);
                let init = match glue.filter(|_| !matches!(subject_ty, Ty::Ref { .. })) {
                    Some(glue) => {
                        self.push(made);
                        self.scopes.last_mut().unwrap().drops.push((it_ptr.clone(), glue));
                        Stmt::Expr(Expr::raw("(void)0"))
                    }
                    None => made,
                };
                let valid = Expr::call(valid, vec![it_ptr.clone()]);
                (init, valid, Expr::call(advance, vec![it_ptr]), pass)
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
            if let Some(n) = taken {
                l.push(Stmt::Expr(Expr::raw(format!("{n}++"))));
            }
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

    /// `parallel for` (spec §22.3). The subject is evaluated here, once, and its passes
    /// counted; the body becomes a function of its own, `(context, lo, hi)`, that walks the
    /// passes `lo..hi`, and the runtime cuts the passes into one range per core and runs it on
    /// each, returning once all have. The function reaches the locals the body names through
    /// the context, an array of pointers to them, as the C++ output's lambda captures them by
    /// reference. A range or an array is indexed; an iterator walks the part
    /// `ParallelIterate::part` makes of it. The bindings are a `for`'s.
    fn parallel_for(
        &mut self,
        bindings: &[Option<LocalId>],
        subject: ExprId,
        body: BlockId,
        shape: hir::ForShape,
    ) {
        let subject_ty = self.ty(subject).clone();
        let looked = match &subject_ty {
            Ty::Ptr { inner, .. } => inner.peeled_refs().clone(),
            t => t.peeled_refs().clone(),
        };
        let behind = matches!(subject_ty, Ty::Ref { .. } | Ty::Ptr { .. });
        // What the subject leaves for the passes: C locals of the outer function, by name and
        // C type, which the pass function reads through the context too.
        let mut held: Vec<(String, String)> = Vec::new();
        let k = "dz_k";
        enum Head {
            /// Indexed passes, `lo..hi`, each reaching `item`.
            Index(Pass),
            /// An iterator's part: `part(&it, lo, hi)`, walked with `valid`, `get`, `advance`.
            Part {
                it_c: String,
                it: String,
                part: String,
                valid: String,
                get: String,
                advance: String,
                item_ty: Ty,
                /// What drops a part, where one owns something.
                glue: Option<String>,
            },
        }
        let (count, head) = match (&self.body.expr(subject).kind, &looked) {
            (ExprKind::Range { start, end, inclusive }, Ty::Range(elem)) => {
                let (start, end, inclusive) = (*start, *end, *inclusive);
                let elem = (**elem).clone();
                let c = self.g.c_ty(&elem);
                let s = match start {
                    Some(s) => self.expr(s),
                    None => Expr::raw("0"),
                };
                let s = self.temp_of(&elem, s);
                let Some(e) = end else {
                    self.unsupported("a `parallel for` over a range with no end");
                    return;
                };
                let e = self.expr(e);
                let e = self.temp_of(&elem, e);
                let (st, et) = (s.text(), e.text());
                held.push((st.clone(), c.clone()));
                held.push((et.clone(), c.clone()));
                // Apart in unsigned arithmetic of 64 bits: the subtraction in the element's own
                // type overflows on a range spanning it, which C leaves undefined (T-0402).
                let apart = format!("((uint64_t){et} - (uint64_t){st})");
                let count = if inclusive {
                    format!("({et} >= {st} ? dz_passes_inclusive({apart}) : 0)")
                } else {
                    format!("({et} > {st} ? (size_t){apart} : 0)")
                };
                let item = Expr::raw(format!("({c})({st} + {k})"));
                (count, Head::Index(Pass { item, ty: elem, owned: false, moved: false }))
            }
            (_, Ty::Range(elem)) => {
                let elem = (**elem).clone();
                let c = self.g.c_ty(&elem);
                let v = self.expr(subject);
                let v = if behind { v.deref() } else { v };
                let rc = self.g.c_ty(&looked);
                let r = self.temp_of(&looked, v).text();
                held.push((r.clone(), rc));
                let count = format!(
                    "({r}.end > {r}.start || ({r}.inclusive && {r}.end == {r}.start) ? ({r}.inclusive ? dz_passes_inclusive((uint64_t){r}.end - (uint64_t){r}.start) : (size_t)((uint64_t){r}.end - (uint64_t){r}.start)) : 0)"
                );
                let item = Expr::raw(format!("({c})({r}.start + {k})"));
                (count, Head::Index(Pass { item, ty: elem, owned: false, moved: false }))
            }
            (_, Ty::Slice { elem, .. } | Ty::ConstSlice(elem) | Ty::Array { elem, .. }) => {
                let elem = (**elem).clone();
                let is_array = matches!(looked, Ty::Array { .. });
                let s = self.expr(subject);
                let s = match (behind, is_array) {
                    (true, true) => s.deref(),
                    (true, false) => self.viewed(s, &subject_ty),
                    _ => s,
                };
                let ec = self.g.c_ty(&elem);
                let (data, len) = match &looked {
                    Ty::Array { len, .. } => {
                        let s = if is_lvalue(&s) { s } else { self.temp_of(&looked, s) };
                        (s.field("v"), format!("{len}"))
                    }
                    _ => {
                        let s = if s.is_simple() { s } else { self.temp_of(&looked, s) };
                        let len = s.clone().field("len").text();
                        (s.field("ptr"), len)
                    }
                };
                let base = self.fresh("base");
                self.push(Stmt::Decl {
                    ty: format!("{ec}*"),
                    name: base.clone(),
                    init: Some(Expr::Cast(format!("{ec}*"), Box::new(data))),
                });
                held.push((base.clone(), format!("{ec}*")));
                let n = self.fresh("n");
                self.push(Stmt::Decl {
                    ty: "size_t".into(),
                    name: n.clone(),
                    init: Some(Expr::raw(len)),
                });
                let item = Expr::Index(Box::new(Expr::raw(base)), Box::new(Expr::raw(k)));
                // A consuming loop's pass owns its element and drops it on its own thread. The
                // array was moved out of its place, which is left empty, and no pass can stop
                // early (DZ0431), so every element is taken and none is left to drop: the
                // slot needs no reset, as a `for` that may `break` does.
                let consuming = shape == hir::ForShape::Consuming;
                let pass = Pass { item, ty: elem, owned: consuming, moved: false };
                (n, Head::Index(pass))
            }
            (_, Ty::Named { .. }) => {
                let iterated = looked.clone();
                let walk = self.g.iterate_fns(&iterated);
                let split = self.g.parallel_iterate_fns(&iterated);
                let (Some((valid, get, advance)), Some((passes, cut))) = (walk, split) else {
                    self.unsupported(format!(
                        "a `parallel for` over {}, which is not a `ParallelIterate`",
                        self.g.mangle(&iterated)
                    ));
                    return;
                };
                let Some(item_ty) = self.g.requested_body(&get).map(|b| b.ret.clone()) else {
                    self.unsupported(format!("a `parallel for` over {}", self.g.mangle(&iterated)));
                    return;
                };
                let v = self.expr(subject);
                let v = if matches!(subject_ty, Ty::Ref { .. }) { v.deref() } else { v };
                let c = self.g.c_ty(&iterated);
                let it = self.fresh("it");
                self.push(Stmt::Decl { ty: c.clone(), name: it.clone(), init: Some(v) });
                held.push((it.clone(), c.clone()));
                // Each part is an iterator of its own, dropped where it is walked (T-0992).
                let glue = self.g.drop_glue(&iterated);
                if let Some(glue) = glue.clone().filter(|_| !matches!(subject_ty, Ty::Ref { .. })) {
                    let at = Expr::raw(it.clone()).addr();
                    self.scopes.last_mut().unwrap().drops.push((at, glue));
                }
                let count = format!("{passes}(&{it})");
                (count, Head::Part { it_c: c, it, part: cut, valid, get, advance, item_ty, glue })
            }
            (_, t) => {
                let t = format!("{t:?}");
                self.unsupported(format!(
                    "a `parallel for` over {}",
                    t.split(['{', '(']).next().unwrap_or("").trim()
                ));
                return;
            }
        };
        self.keep_subject_temps();

        // The locals the body names that are declared outside it: what the context points at.
        let span = self.body.block(body).span;
        let inside = |s: dz_span::Span| s.start >= span.start && s.end <= span.end && s.end > 0;
        let mut captured: Vec<LocalId> = Vec::new();
        for e in &self.body.exprs {
            if let ExprKind::Local(l) = e.kind {
                if Some(l) == self.self_ptr {
                    // A destructor's `self`, a pointer already: copied in as one.
                    if inside(e.span) && !held.iter().any(|(n, _)| n == "self") {
                        let c = self.g.c_ty(&self.body.local(l).ty);
                        held.insert(0, ("self".to_owned(), format!("{c}*")));
                    }
                } else if inside(e.span)
                    && !inside(self.body.local(l).span)
                    && !bindings.contains(&Some(l))
                    && !captured.contains(&l)
                {
                    captured.push(l);
                }
            }
        }
        // Each one's C variable: its name, and the type it is declared with.
        let mut slots: Vec<(String, String)> = Vec::new();
        for &l in &captured {
            let c = self.g.c_ty(&self.body.local(l).ty);
            slots.push((self.names[l.index()].clone(), c));
        }
        slots.extend(held.iter().cloned());
        let fname = format!("{}__pass{}", self.fn_c_name, self.lifted_count);
        self.lifted_count += 1;
        let ctx = self.fresh("cap");
        // A local that is a pointer's target already (`*dz_out`, or one a pass around this one
        // took) is passed as that pointer.
        let addrs: Vec<String> = slots
            .iter()
            .map(|(n, _)| match n.strip_prefix(DEREF) {
                Some(p) => format!("(void*){p}"),
                None => format!("(void*)&{n}"),
            })
            .collect();
        let init = if addrs.is_empty() { "0".to_owned() } else { addrs.join(", ") };
        self.push(Stmt::Decl {
            ty: "void*".into(),
            name: format!("{ctx}[{}]", slots.len().max(1)),
            init: Some(Expr::raw(format!("{{ {init} }}"))),
        });

        // The pass function: the outer function's names for what it reaches point into the
        // context, and it has scopes and statements of its own.
        // Each is read as `*dz_cN`, a pointer the pass function declares, so it is a place
        // as the local was: a method can borrow it, an assignment write it.
        let saved_names = self.names.clone();
        for (i, &l) in captured.iter().enumerate() {
            self.names[l.index()] = format!("{DEREF}dz_c{i}");
        }
        let saved_scopes = std::mem::take(&mut self.scopes);
        let saved_drops = std::mem::take(&mut self.stmt_drops);
        let saved_mark = self.stmt_mark;
        self.stmt_mark = 0;
        let saved_depth = (self.stmt_out_depth, self.stmt_scope_depth);
        let saved_switches = std::mem::replace(&mut self.c_switches, 0);
        let saved_trace = std::mem::replace(&mut self.trace, false);
        let n_captured = captured.len();
        let stmts = self.nested(|l| {
            l.stmt_out_depth = l.out.len();
            l.stmt_scope_depth = 0;
            l.push(Stmt::Decl {
                ty: "void**".into(),
                name: "dz_cap".into(),
                init: Some(Expr::raw("(void**)dz_context")),
            });
            l.push(Stmt::Expr(Expr::raw("(void)dz_cap")));
            for (i, (_, c)) in slots.iter().take(n_captured).enumerate() {
                l.push(Stmt::Decl {
                    ty: format!("{c}*"),
                    name: format!("dz_c{i}"),
                    init: Some(Expr::raw(format!("({c}*)dz_cap[{i}]"))),
                });
            }
            // What the subject left, read once: a range's bounds, an array's elements, the
            // iterator the parts are cut from.
            for (i, (name, c)) in held.iter().enumerate() {
                let j = n_captured + i;
                l.push(Stmt::Decl {
                    ty: c.clone(),
                    name: name.clone(),
                    init: Some(Expr::raw(format!("*({c}*)dz_cap[{j}]"))),
                });
            }
            let info = l.new_loop(None);
            let count = (shape == hir::ForShape::Indexed).then(|| l.fresh("count"));
            if let Some(n) = &count {
                // A pass count starts where the part does: the passes are cut in order.
                l.push(Stmt::Decl {
                    ty: "size_t".into(),
                    name: n.clone(),
                    init: Some(Expr::raw("dz_lo")),
                });
            }
            let (init, cond, step, pass) = match &head {
                Head::Index(pass) => (
                    Stmt::Decl {
                        ty: "size_t".into(),
                        name: k.into(),
                        init: Some(Expr::raw("dz_lo")),
                    },
                    Expr::raw(format!("{k} < dz_hi")),
                    Expr::raw(format!("{k}++")),
                    Pass {
                        item: pass.item.clone(),
                        ty: pass.ty.clone(),
                        owned: pass.owned,
                        moved: pass.moved,
                    },
                ),
                Head::Part { it_c, it, part, valid, get, advance, item_ty, glue } => {
                    let p = Expr::raw("dz_part").addr();
                    let owned = !matches!(item_ty, Ty::Ref { .. });
                    let made = Stmt::Decl {
                        ty: it_c.clone(),
                        name: "dz_part".into(),
                        init: Some(Expr::raw(format!("{part}(&{it}, dz_lo, dz_hi)"))),
                    };
                    let init = match glue {
                        Some(_) => {
                            l.push(made);
                            Stmt::Expr(Expr::raw("(void)0"))
                        }
                        None => made,
                    };
                    (
                        init,
                        Expr::call(valid.clone(), vec![p.clone()]),
                        Expr::call(advance.clone(), vec![p.clone()]),
                        Pass {
                            item: Expr::call(get.clone(), vec![p]),
                            ty: item_ty.clone(),
                            owned,
                            moved: false,
                        },
                    )
                }
            };
            let body_stmts = l.nested(|l| {
                l.scopes.push(Scope { drops: Vec::new(), lp: Some(info) });
                l.scopes.push(Scope { drops: Vec::new(), lp: None });
                l.bind_pass(bindings, shape, pass, count.as_deref());
                l.block_into(body, Dest::None);
                l.end_scope();
                let scope = l.scopes.pop().unwrap();
                l.out_loop_labels = Some(scope.lp.unwrap());
            });
            let info = l.out_loop_labels.take().unwrap();
            l.push(Stmt::For {
                init: Box::new(init),
                cond,
                step,
                body: body_stmts,
                brk: info.brk_used.then_some(info.brk),
                cont: info.cont_used.then_some(info.cont),
            });
            if let Head::Part { glue: Some(glue), .. } = &head {
                let part = Expr::raw("dz_part").addr();
                l.push(Stmt::Expr(Expr::call(glue.clone(), vec![part])));
            }
        });
        self.names = saved_names;
        self.scopes = saved_scopes;
        self.stmt_drops = saved_drops;
        self.stmt_mark = saved_mark;
        (self.stmt_out_depth, self.stmt_scope_depth) = saved_depth;
        self.c_switches = saved_switches;
        self.trace = saved_trace;

        let mut stmts = stmts;
        self.at_the_head(&mut stmts);
        // A pass reads what the subject left only as far as it needs: not a range's end.
        let (text, _) = print_marked(&mut stmts, &[], &self.unread());
        let mut def =
            format!("static void {fname}(void* dz_context, size_t dz_lo, size_t dz_hi) {{\n");
        def.push_str(&text);
        def.push_str("}\n\n");
        self.lifted.push_str(&def);
        self.push(Stmt::Expr(Expr::call(
            "dz_parallel_range",
            vec![Expr::raw(count), Expr::raw(fname), Expr::raw(ctx)],
        )));
    }

    /// The C names of the body's locals that Dazzle never reads, a pass's own among them.
    fn unread(&self) -> HashSet<String> {
        hir::local_uses(self.body)
            .iter()
            .enumerate()
            .filter(|(_, u)| !u.read)
            .map(|(i, _)| self.names[i].clone())
            .collect()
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
        // Several names take a tuple apart, a consuming loop's too (T-0944).
        let apart = shape == hir::ForShape::Tuple
            || (shape == hir::ForShape::Consuming && bindings.len() > 1);
        if !apart {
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
        let init = match self.pointers(&bt).cmp(&self.pointers(&pass.ty)) {
            std::cmp::Ordering::Greater => pass.item.clone().addr(),
            std::cmp::Ordering::Less => pass.item.clone().deref(),
            std::cmp::Ordering::Equal => pass.item.clone(),
        };
        self.push(Stmt::Decl { ty: c.clone(), name: name.clone(), init: Some(init) });
        if by_ref || lent || !pass.owned {
            return;
        }
        let Some(glue) = self.g.drop_glue(&bt) else { return };
        if pass.moved && is_lvalue(&pass.item) {
            self.reset(pass.item.clone(), &bt, &c);
        }
        self.drop_local(b, Expr::raw(name).addr(), glue);
    }

    /// How many pointers C holds a `t` as: one for a `&T`, two for a `&mut &T`, which names
    /// the slot a `&T` is in (T-0916). A reference to a view or a trait object is that value
    /// in C, not a pointer to it.
    fn pointers(&self, t: &Ty) -> usize {
        match t {
            Ty::Ref { .. } if self.g.trait_object(t).is_some() => 0,
            _ if lends_view(t) => 0,
            Ty::Ref { inner, .. } if self.g.ref_to_ref(t) => self.pointers(inner),
            Ty::Ref { inner, .. } => 1 + self.pointers(inner),
            _ => 0,
        }
    }

    /// An element no binding takes: `get` still runs, and what it hands out by value is
    /// dropped at once.
    fn discard_element(&mut self, pass: Pass) {
        if is_lvalue(&pass.item) && !pass.owned {
            return;
        }
        match (pass.owned, self.g.drop_glue(&pass.ty)) {
            // An array's, where it stands: the loop owns it, and no longer drops it.
            (true, Some(glue)) if pass.moved && is_lvalue(&pass.item) => {
                let c = self.g.c_ty(&pass.ty);
                self.push(Stmt::Expr(Expr::call(glue, vec![pass.item.clone().addr()])));
                self.reset(pass.item, &pass.ty, &c);
            }
            (true, Some(glue)) => {
                let t = self.temp_of(&pass.ty, pass.item);
                self.push(Stmt::Expr(Expr::call(glue, vec![t.addr()])));
            }
            // Cast to `void`: a range's item is a pure expression, `(int32_t)(st + k)`, which
            // compilers warn is a statement with no effect (invariant 7).
            _ if !is_lvalue(&pass.item) => {
                self.push(Stmt::Expr(Expr::raw(format!("(void)({})", pass.item.text()))))
            }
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
                // `return g() or return` in the out form: `g` writes its value where this
                // body's caller wants it (`or_expr`).
                if self.out_form
                    && matches!(self.body.expr(v).kind, ExprKind::Or { .. })
                    && self.g.mangle(&vty) == self.g.mangle(&self.body.ret)
                {
                    self.value_into(v, Dest::Return);
                    return;
                }
                // `return g()` in the value out form: `g` writes where this body's does.
                if self.out_value
                    && matches!(self.body.expr(v).kind, ExprKind::Call { .. })
                    && self.g.mangle(&vty) == self.g.mangle(&self.body.ret)
                {
                    let slot = OutSlot::Ptr(Expr::raw(OUT_VALUE));
                    self.out_req = Some(OutReq { value: Some(slot), error: None });
                    self.out_used = false;
                    let x = self.expr(v);
                    self.out_req = None;
                    if std::mem::take(&mut self.out_used) {
                        self.push(Stmt::Expr(x));
                        self.return_out_value(Expr::raw(OUT_VALUE).deref());
                    } else {
                        self.return_out_value(x);
                    }
                    return;
                }
                let x = if self.is_control(v) {
                    let c = self.g.c_ty(&vty);
                    let name = self.fresh("r");
                    self.push(Stmt::Decl { ty: c, name: name.clone(), init: None });
                    self.value_into(v, Dest::Var(name.clone(), vty.clone()));
                    Expr::raw(name)
                } else {
                    self.returned(v)
                };
                // `return g()`, `g` fallible, in a body that is too: `g`'s failure is this
                // body's, and its value this body's success (spec §9.5). The checker allows it
                // only here.
                if self.body.fallible
                    && matches!(&vty, Ty::Fallible(i) if !matches!(**i, Ty::Never))
                {
                    self.return_passed(x, &vty);
                    return;
                }
                let ret = self.body.ret.clone();
                let is_error = matches!(&vty, Ty::Fallible(i) if matches!(**i, Ty::Never));
                let x = if is_error { x } else { self.coerce(x, &vty, &ret) };
                if self.body.fallible {
                    // `return error(…)` is the error.
                    self.return_result(x, is_error);
                    return;
                }
                if self.out_value {
                    self.return_out_value(x);
                    return;
                }
                let x = self.held_past_drops(x);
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
            // A bare `return` in a body whose result is optional is `or return` passing a
            // failure up: it returns `none` (spec §9.5). The checker allows no other.
            None if !self.body.fallible
                && self.ctor_ret.is_none()
                && matches!(self.body.ret, Ty::Optional(_)) =>
            {
                let c = self.g.c_ty(&self.body.ret.clone());
                let none = Expr::call(format!("dz_none__{c}"), vec![]);
                if self.out_value {
                    self.return_out_value(none);
                    return;
                }
                self.drop_temps_on_exit(0);
                self.drop_scopes_from(0);
                self.push(Stmt::Return(Some(none)));
            }
            None => self.finish_return(),
        }
    }

    /// The value a `return` hands back, read into a temporary of its own when drops run
    /// before the `return`: what is returned is the value as the `return` found it (spec
    /// §6.4). Even a plain place can change: `return r.n` reads a parameter its drop is about
    /// to destroy, and a `defer` may write to a local named. Only the local the `return`
    /// hands back as it is stays named, since its drop is left out (`returned_local`), and only
    /// where no `defer` runs.
    fn held_past_drops(&mut self, x: Expr) -> Expr {
        let has_drops =
            !self.stmt_drops.is_empty() || self.scopes.iter().any(|s| !s.drops.is_empty());
        let kept = self.returned_local.as_ref().is_some_and(|k| *k == x.clone().addr().text())
            && !defers(self.body);
        if !has_drops || kept || is_constant(&x) {
            return x;
        }
        let rc = self.ret_c.clone();
        let name = self.fresh("r");
        self.push(Stmt::Decl { ty: rc, name: name.clone(), init: Some(x) });
        Expr::raw(name)
    }

    /// Returns what the fallible call `x`, of type `ty`, gave: its error as this body's, or its
    /// value as this body's success.
    fn return_passed(&mut self, x: Expr, ty: &Ty) {
        let r = self.temp_of(ty, x);
        let void = matches!(ty, Ty::Fallible(i) if matches!(**i, Ty::Void));
        let good = self.nested(|l| {
            if void {
                l.finish_return();
            } else {
                l.return_result(r.clone().field("value"), false);
            }
        });
        let bad = self.nested(|l| l.return_result(r.clone().field("error"), true));
        self.push(Stmt::If { cond: r.field("ok"), then: good, els: bad });
    }

    fn finish_return(&mut self) {
        self.drop_temps_on_exit(0);
        self.drop_scopes_from(0);
        if let Some(v) = self.ctor_ret.clone() {
            self.push(Stmt::Return(Some(v)));
        } else if self.body.fallible {
            let ok = self.ok_result();
            self.push(Stmt::Return(Some(ok)));
        } else {
            self.push(Stmt::Return(None));
        }
    }

    /// Returns `x` from a body in its value out form: written through `dz_out` first, so
    /// nothing holds it while the drops run, unless it is that place already (`nrv_local`).
    fn return_out_value(&mut self, x: Expr) {
        let place = Expr::raw(OUT_VALUE).deref();
        if x.text() != place.text() {
            self.push(Stmt::Assign { place, op: "=", value: x });
        }
        self.drop_temps_on_exit(0);
        self.drop_scopes_from(0);
        self.push(Stmt::Return(None));
    }

    /// What a `!->` body with no value returns on success.
    fn ok_result(&self) -> Expr {
        if self.out_form {
            Expr::raw("true")
        } else {
            Expr::Compound(self.ret_c.clone(), vec![Expr::raw(".ok = true")])
        }
    }

    /// Returns `x` from a `!->` body, as its value or, with `is_error`, as its error, after
    /// dropping what is in scope: in the out form `x` is written where the caller said first,
    /// so nothing holds it while the drops run.
    fn return_result(&mut self, x: Expr, is_error: bool) {
        if self.out_form {
            let p = if is_error { OUT_ERROR } else { OUT_VALUE };
            let place = Expr::raw(p).deref();
            if !is_error && self.nrv.is_some() && x.text() == place.text() {
                // The local returned is `*dz_out` already (`nrv_local`), and leaves with the
                // `return`: its drop is not run.
                self.returned_local = Some(OUT_VALUE.to_owned());
            } else {
                self.push(Stmt::Assign { place, op: "=", value: x });
            }
            self.drop_temps_on_exit(0);
            self.drop_scopes_from(0);
            self.push(Stmt::Return(Some(Expr::raw(if is_error { "false" } else { "true" }))));
            return;
        }
        let field = if is_error { "error" } else { "value" };
        let x = Expr::Compound(
            self.ret_c.clone(),
            vec![
                Expr::raw(format!(".{field} = {}", x.text())),
                Expr::raw(format!(".ok = {}", !is_error)),
            ],
        );
        let has_drops =
            !self.stmt_drops.is_empty() || self.scopes.iter().any(|s| !s.drops.is_empty());
        let x = if has_drops {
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

    /// A call through a `view fn` (spec §7.8): a closure's function takes the captures'
    /// address first, a plain function converted to one takes only its parameters, and a
    /// null `env` says which. `vals` are the C arguments, the result's placement included.
    fn call_view_fn(&mut self, fv: Expr, params: &[Ty], ret: &Ty, vals: Vec<Expr>) -> Expr {
        let fv = if fv.is_simple() {
            fv
        } else {
            let ty = Ty::Fn {
                params: params.to_vec(),
                ret: std::rc::Rc::new(ret.clone()),
                kills: dz_hir::ty::FnKills::Unknown,
                main_thread: dz_hir::ty::MainThread(false),
                view: true,
            };
            self.temp_of(&ty, fv)
        };
        let r = self.g.c_ty(ret);
        let mut list: Vec<String> = params.iter().map(|p| self.g.c_ty(p)).collect();
        if self.g.passes_result(ret) {
            let a = self.g.allocator_ptr();
            list.push(self.g.c_ty(&a));
        }
        let plain = if list.is_empty() { "void".to_owned() } else { list.join(", ") };
        let with_env = std::iter::once("void*".to_owned()).chain(list).collect::<Vec<_>>();
        let code = fv.clone().field("code");
        let env = fv.field("env");
        let mut env_args = vec![env.clone()];
        env_args.extend(vals.iter().cloned());
        let closure = Expr::CallPtr(
            Box::new(Expr::cast(format!("{r} (*)({})", with_env.join(", ")), code.clone())),
            env_args,
        );
        let function = Expr::CallPtr(Box::new(Expr::cast(format!("{r} (*)({plain})"), code)), vals);
        Expr::Cond(Box::new(env), Box::new(closure), Box::new(function))
    }

    /// A closure (spec §7.8): its body a C function of its own, written before this one, and
    /// its value that function with the address of an array of its captures' addresses. The
    /// array is a local of the block the closure is made in, which a view never outlives.
    fn closure(&mut self, index: usize, env: &[ExprId]) -> Expr {
        let parent: &'g Body = self.body;
        let body = &parent.closures[index];
        let name = format!("{}__closure{}", self.fn_c_name, self.lifted_count);
        self.lifted_count += 1;
        let lowered = lower(self.g, body, &name);
        self.lifted.push_str(&lowered.def);
        self.lifted.push('\n');
        if let Some((_, def)) = lowered.wrapper {
            self.lifted.push_str(&def);
            self.lifted.push('\n');
        }
        let code = Expr::cast("void (*)(void)", Expr::raw(name));
        let env = if env.is_empty() {
            Expr::raw("NULL")
        } else {
            let mut vals = Vec::new();
            for &e in env {
                let c = self.g.c_ty(self.ty(e));
                // A capture of a local that is itself a reference, `&centre` of a `&Actor`,
                // is a `&&Actor`, which C holds as the `Actor*` (`c_ty`, T-0449): the `&`
                // lowers to the reference, and the array holds it (T-0450).
                let v = self.expr(e);
                if c.ends_with('*') {
                    vals.push(Expr::cast("void*", v));
                } else {
                    // A view C holds by value, `&str` or a slice, is no address: the array
                    // holds the address of a copy, a local beside it (T-0450).
                    let held = self.fresh("dz_held");
                    self.push(Stmt::Decl { ty: c, name: held.clone(), init: Some(v) });
                    vals.push(Expr::cast("void*", Expr::raw(format!("&{held}"))));
                }
            }
            let n = self.fresh("dz_env");
            let array = Expr::Compound(format!("void*[{}]", vals.len()), vals);
            self.push(Stmt::Decl { ty: "void**".to_owned(), name: n.clone(), init: Some(array) });
            Expr::raw(n)
        };
        Expr::Compound("dz_view_fn".into(), vec![code, env])
    }

    // --- values into destinations ------------------------------------------------------------

    /// `v`, of type `from`, where a `to` is wanted: a value becomes an optional holding it
    /// (spec §5.6), which C++ did by a converting constructor.
    fn coerce(&mut self, v: Expr, from: &Ty, to: &Ty) -> Expr {
        match to {
            // A plain function where a `view fn` is wanted (spec §7.8): its pointer, with no
            // captures, which a call through the `view fn` tells apart by the null `env`.
            Ty::Fn { view: true, .. } if matches!(from, Ty::Fn { view: false, .. }) => {
                Expr::Compound(
                    "dz_view_fn".into(),
                    vec![Expr::cast("void (*)(void)", v), Expr::raw("NULL")],
                )
            }
            // An `(i32, u8)` where an `(i32?, u8)` is wanted: part by part (T-0811).
            Ty::Tuple(parts)
                if matches!(from, Ty::Tuple(given) if given.len() == parts.len())
                    && self.g.mangle(from) != self.g.mangle(to) =>
            {
                let Ty::Tuple(given) = from else { unreachable!() };
                let t = if v.is_simple() { v } else { self.temp_of(from, v) };
                let c = self.g.c_ty(to);
                let each = given.iter().zip(parts).enumerate();
                let vals = each
                    .map(|(i, (f, p))| self.coerce(t.clone().field(format!("v{i}")), f, p))
                    .collect();
                Expr::Compound(c, vals)
            }
            // A `[2]i32` where a `[2]i32?` is wanted: element by element (T-0920).
            Ty::Array { len, elem }
                if matches!(from, Ty::Array { len: given, .. } if given == len)
                    && self.g.mangle(from) != self.g.mangle(to) =>
            {
                let Ty::Array { elem: given, .. } = from else { unreachable!() };
                let t = if v.is_simple() { v } else { self.temp_of(from, v) };
                let (out, i) = (self.fresh("conv"), self.fresh("i"));
                let ty = self.g.c_ty(to);
                // None to convert: GCC warns of a loop below zero.
                if *len == 0 {
                    return Expr::Compound(ty, vec![Expr::raw("{  }")]);
                }
                self.push(Stmt::Decl { ty, name: out.clone(), init: None });
                let at = |a: Expr| Expr::raw(format!("{}[{i}]", a.field("v").text()));
                let body = self.nested(|l| {
                    let value = l.coerce(at(t.clone()), given, elem);
                    l.push(Stmt::Assign { place: at(Expr::raw(out.clone())), op: "=", value });
                });
                self.push(Stmt::For {
                    init: Box::new(Stmt::Decl {
                        ty: "size_t".into(),
                        name: i.clone(),
                        init: Some(Expr::raw("0")),
                    }),
                    cond: Expr::binary("<", Expr::raw(i.clone()), Expr::raw(format!("{len}"))),
                    step: Expr::raw(format!("{i}++")),
                    body,
                    brk: None,
                    cont: None,
                });
                Expr::raw(out)
            }
            // A reference read where the optional it refers to is wanted, `let x = xs[i]` on a
            // `List<T?>`: the value, not the reference wrapped as the next arm would (T-0729).
            Ty::Optional(_)
                if matches!(from, Ty::Ref { inner, .. }
                    if !lends_view(from) && self.g.mangle(inner) == self.g.mangle(to)) =>
            {
                v.deref()
            }
            // `T` into `T?`, including where `T` is itself optional: `List<String?>::pop`.
            Ty::Optional(inner)
                if !matches!(from, Ty::Optional(_) | Ty::Never | Ty::Error)
                    || self.g.mangle(from) == self.g.mangle(inner) =>
            {
                let v = self.coerce(v, from, inner);
                // A function pointer is its own optional (T-0381), and so is a reference
                // (T-0573), which is never null: the C compiler is told, so that `if let`
                // on what a map's `get_mut` gave folds as the `has` it replaced did.
                if self.g.niche(inner) {
                    if !matches!(inner.as_ref(), Ty::Ref { .. }) {
                        return v;
                    }
                    let v = if v.is_simple() { v } else { self.temp_of(inner, v) };
                    self.push(Stmt::Expr(Expr::call(
                        "DZ_ASSUME",
                        vec![Expr::binary("!=", v.clone(), Expr::raw("NULL"))],
                    )));
                    return v;
                }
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
                    // A temporary array lives to the end of the statement, as the call does,
                    // and is dropped then: the slice only views it.
                    let t = self.temp_of(from, v);
                    if let Some(glue) = self.g.drop_glue(from) {
                        self.stmt_drops.push((t.clone().addr(), glue));
                    }
                    t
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
                    // A C++ class's base may be anywhere in it: its wrapper moves the
                    // pointer as C++ does (T-0018).
                    if let (Ty::Named { sym: d, .. }, Ty::Named { sym: b, .. }) =
                        (pointee(from), pointee(to))
                    {
                        let (d, b) = (*d, *b);
                        if self.g.wrapped(d).is_some() && self.g.wrapped(b).is_some() {
                            let Some(up) = self.g.upcast(d, b) else {
                                return self.unsupported("a C++ class passed as its base");
                            };
                            // A class kept on the heap is reached through its box, and a base
                            // kept so through the box the runtime keeps for the base's
                            // address, which lives as long as any reference to it may: it
                            // lends the object, so nothing drops it (T-0377).
                            let object = if self.g.is_boxed(d) {
                                Expr::cast("void* const*", v).deref()
                            } else {
                                v
                            };
                            let based = Expr::call(up, vec![object]);
                            if !self.g.is_boxed(b) {
                                return Expr::Cast(c, Box::new(based));
                            }
                            let anchored = Expr::call("dz_cpp_anchor".to_owned(), vec![based]);
                            return Expr::Cast(c, Box::new(anchored));
                        }
                    }
                    Expr::Cast(c, Box::new(v))
                }
                // A `&str` or `&[]T` is the view itself, but a raw pointer to one points at
                // it: `memcpy(&mut keys[i], …)` with `str` keys (spec §5.2).
                _ if lends_view(from) && matches!(to, Ty::Ptr { .. } | Ty::OwnPtr { .. }) => {
                    if is_lvalue(&v) {
                        v.addr()
                    } else {
                        self.temp_of(from, v).addr()
                    }
                }
                // A `&mut` of a view where a `&` of it is wanted: the view, read where it is.
                Ty::Ref { .. } if lends_view(to) && is_view(from.peeled_refs()) => {
                    self.viewed(v, from)
                }
                // The element of a `let mut` list of references, `let x = xs[i]`: C has the
                // slot it is in, and the reference is what is read there (T-0915).
                Ty::Ref { .. }
                    if matches!(to, Ty::Ref { .. }) && self.pointers(from) > self.pointers(to) =>
                {
                    v.deref()
                }
                Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. } => v,
                // A value lent where a reference is wanted, `a == b` calling `eq(&self,
                // rhs: &Self)`: its address, kept in a temporary if it has none.
                _ if matches!(to, Ty::Ref { .. })
                    && !lends_view(to)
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
                    if !lends_view(from) && self.g.mangle(inner) == self.g.mangle(to) =>
                {
                    // A copy of what may be a derived struct's base part is a base.
                    match self.is_poly_ty(to).then(|| self.g.copy_glue(to)).flatten() {
                        Some(copy) => Expr::call(copy, vec![v]),
                        None => v.deref(),
                    }
                }
                _ => v,
            },
        }
    }

    /// A value being returned. A local returned is moved out, as C++ moves it implicitly:
    /// the checker leaves the `move` unwritten there (spec §6.4).
    fn returned(&mut self, e: ExprId) -> Expr {
        let ty = self.ty(e).clone();
        if let ExprKind::Local(l) = self.body.expr(e).kind {
            // The local built in the caller's place is already there (`nrv_local`).
            if self.nrv == Some(l) && !self.body.is_clone(e) {
                return self.expr(e);
            }
            // A local of this body is returned as it is: not moved into a temporary, reset
            // and dropped. It is handed to the caller, so its drop is left out of what the
            // `return` drops (spec §6.5, T-0618).
            let name = &self.names[l.index()];
            if !self.body.is_clone(e)
                && self.self_ptr != Some(l)
                && !name.starts_with(DEREF)
                && self.g.drop_glue(&ty).is_some()
            {
                self.returned_local = Some(Expr::raw(name.clone()).addr().text());
                return Expr::raw(name.clone());
            }
        }
        if matches!(self.body.expr(e).kind, ExprKind::Local(_))
            && !self.body.is_clone(e)
            && self.g.drop_glue(&ty).is_some()
        {
            let p = self.expr(e);
            let t = self.temp_of(&ty, p.clone());
            let c = self.g.c_ty(&ty);
            self.reset(p, &ty, &c);
            return t;
        }
        self.expr(e)
    }

    /// `Owner::NAME`, a constant declared in a type, as `ty` (spec §7.3).
    fn assoc_const(&mut self, owner: SymbolId, name: &str, ty: &Ty) -> Expr {
        // A C++ class's `static constexpr`: its value, since C has no header to name it from
        // (spec §15.2).
        let foreign =
            self.g.table.struct_sig(owner).and_then(|s| {
                s.consts.iter().find(|c| c.name == name).and_then(|c| c.foreign.clone())
            });
        if let Some(v) = foreign {
            let c = self.g.c_ty(ty);
            return Expr::Cast(c, Box::new(Expr::raw(v)));
        }
        match self.g.assoc_const_fn(owner, name) {
            Some((f, value_ty, true)) => self.coerce(Expr::call(f, vec![]).deref(), &value_ty, ty),
            Some((f, value_ty, false)) => self.coerce(Expr::call(f, vec![]), &value_ty, ty),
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
        if name == "eq" && matches!(recv_ty, Ty::Int(_)) {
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
        // A float's `eq` and `cmp` call NaN equal to NaN and put it last, where its
        // operators are IEEE's (spec §11.2, T-0620).
        let float = matches!(self.ty(recv).peeled_refs(), Ty::Float(_));
        if name == "eq" {
            return Some(if text {
                Expr::call("dz_str_eq", vec![a, b])
            } else if float {
                Expr::call("dz_float_eq", vec![a, b])
            } else {
                Expr::binary("==", a, b)
            });
        }
        if float {
            return Some(Expr::call("dz_float_cmp", vec![a, b]));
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
            Ty::Ref { inner, .. } if !lends_view(&t) && self.g.trait_object(&t).is_none() => {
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
    /// `a.x == b.x && a.y == b.y`, every field of a plain struct of integers alike, as one
    /// `memcmp` of the two, as the C++ output's `compares_whole` is: `Key::eq`, which
    /// `ecs`'s queries call for each entity they probe, compares 8 bytes in one load and one
    /// branch where field by field it is two of each. `None` for anything else.
    fn compares_whole(&mut self, lhs: ExprId, rhs: ExprId) -> Option<Expr> {
        fn conjuncts(body: &Body, e: ExprId, out: &mut Vec<ExprId>) {
            match body.expr(e).kind {
                ExprKind::Binary { op: BinaryOp::And, lhs, rhs } => {
                    conjuncts(body, lhs, out);
                    conjuncts(body, rhs, out);
                }
                _ => out.push(e),
            }
        }
        // A local, or a field or the target of one: reading it runs nothing.
        fn is_place(body: &Body, e: ExprId) -> bool {
            match body.expr(e).kind {
                ExprKind::Local(_) => true,
                ExprKind::Deref(inner) => is_place(body, inner),
                ExprKind::Field { base, .. } => is_place(body, base),
                _ => false,
            }
        }
        fn same_place(body: &Body, a: ExprId, b: ExprId) -> bool {
            match (&body.expr(a).kind, &body.expr(b).kind) {
                (ExprKind::Local(x), ExprKind::Local(y)) => x == y,
                (ExprKind::Deref(x), ExprKind::Deref(y)) => same_place(body, *x, *y),
                (ExprKind::Field { base: x, index: i }, ExprKind::Field { base: y, index: j }) => {
                    i == j && same_place(body, *x, *y)
                }
                _ => false,
            }
        }
        let body = self.body;
        let mut leaves = Vec::new();
        conjuncts(body, lhs, &mut leaves);
        conjuncts(body, rhs, &mut leaves);
        let mut bases: Option<(ExprId, ExprId)> = None;
        let mut compared = Vec::new();
        for leaf in leaves {
            let ExprKind::Binary { op: BinaryOp::Eq, lhs, rhs } = body.expr(leaf).kind else {
                return None;
            };
            let ExprKind::Field { base: a, index } = body.expr(lhs).kind else { return None };
            let ExprKind::Field { base: b, index: other } = body.expr(rhs).kind else {
                return None;
            };
            if index != other || compared.contains(&index) {
                return None;
            }
            compared.push(index);
            match bases {
                None => bases = Some((a, b)),
                Some((x, y)) if same_place(body, a, x) && same_place(body, b, y) => {}
                Some(_) => return None,
            }
        }
        let (a, b) = bases?;
        let ty = self.ty(a).peeled_refs().clone();
        let Ty::Named { sym, args } = &ty else { return None };
        if self.ty(b).peeled_refs() != &ty {
            return None;
        }
        let s = self.g.table.struct_sig(*sym)?.clone();
        // A plain struct of the program's own: nothing else is in it, before or between.
        if s.is_union
            || s.opaque
            || s.cpp_owned
            || s.polymorphic
            || s.base.is_some()
            || self.g.foreign_c_name(*sym).is_some()
            || self.g.ws.module(self.g.res.symbol(*sym).module).foreign.is_some()
            || self.g.is_thin_impl(*sym)
            || !self.g.arena_fields(*sym).is_empty()
        {
            return None;
        }
        let fields = self.g.table.field_types(*sym, args, &s.fields);
        let first = fields.first()?.clone();
        let bytes_are_values = matches!(first, Ty::Int(_) | Ty::Bool | Ty::Char);
        if !bytes_are_values || fields.len() != compared.len() || fields.iter().any(|t| *t != first)
        {
            return None;
        }
        if !is_place(body, a) || !is_place(body, b) {
            return None;
        }
        let Ty::Int(it) = first else { return None };
        let bits = match it {
            IntTy::I8 | IntTy::U8 => 8,
            IntTy::I16 | IntTy::U16 => 16,
            IntTy::I32 | IntTy::U32 => 32,
            _ => return None,
        };
        if bits * fields.len() > 64 {
            return None;
        }
        let u = unsigned_of(it);
        let (pa, pb) = (self.pointer_to(a), self.pointer_to(b));
        let packed = |p: &Expr| -> Expr {
            let mut acc: Option<Expr> = None;
            for (i, f) in s.fields.iter().enumerate() {
                let x = Expr::cast("uint64_t", Expr::cast(u, p.clone().arrow(field_name(f))));
                let x = if i == 0 {
                    x
                } else {
                    Expr::binary("<<", x, Expr::raw(format!("{}", i * bits)))
                };
                acc = Some(match acc {
                    Some(a) => Expr::binary("|", a, x),
                    None => x,
                });
            }
            acc.unwrap_or(Expr::raw("0"))
        };
        Some(Expr::binary("==", packed(&pa), packed(&pb)))
    }

    /// `v`, a pointer of type `from`, as `to`: a `^T` is `T const*` to C (`types.rs`), so
    /// where Dazzle makes it a reference (`p or return`, a receiver), C is told.
    fn as_reference(&mut self, v: Expr, from: &Ty, to: &Ty) -> Expr {
        // A `&` of a text or a slice is the view itself, read where the pointer says it is.
        if matches!(from, Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } if is_view(inner))
            && lends_view(to)
        {
            return v.deref();
        }
        if matches!(from, Ty::Ptr { mutable: false, .. } | Ty::OwnPtr { mutable: false, .. })
            && matches!(to, Ty::Ref { .. } | Ty::Ptr { mutable: true, .. })
            && self.g.trait_object(from).is_none()
        {
            let c = self.g.c_ty(to);
            return Expr::Cast(c, Box::new(v));
        }
        v
    }

    /// Whether place `p` is reached through a `^T`, which C reads as `const`: `p[0].value`.
    fn through_read_only(&self, p: ExprId) -> bool {
        let read_only = |t: &Ty| matches!(t, Ty::Ptr { mutable: false, .. });
        match &self.body.expr(p).kind {
            ExprKind::Index { base, .. } | ExprKind::Field { base, .. } => {
                read_only(self.ty(*base)) || self.through_read_only(*base)
            }
            ExprKind::Deref(inner) => read_only(self.ty(*inner)) || self.through_read_only(*inner),
            _ => false,
        }
    }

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
                // A constant's or a default's is its value's type, where it is given none.
                let ret =
                    if self.value_body { body_value_ty(self.body) } else { self.body.ret.clone() };
                let v = self.coerce(v, ty, &ret);
                if self.body.fallible {
                    self.return_result(v, false);
                    return;
                }
                if self.out_value {
                    self.return_out_value(v);
                    return;
                }
                let x = self.held_past_drops(v);
                self.drop_temps_on_exit(0);
                self.drop_scopes_from(0);
                self.push(Stmt::Return(Some(x)));
            }
        }
    }

    /// Lowers `e`, whose value goes to `dest`.
    fn value_into(&mut self, e: ExprId, dest: Dest) {
        let ty = self.ty(e).clone();
        // `(a or b).clone()`: the copy goes there, made from what the `or` gives, which is
        // dropped as any temporary copied from is (T-0917). A made text's copy is the same
        // text, so a `format!` is still written where it goes.
        let copied = self.body.is_clone(e)
            && self.is_control(e)
            && !matches!(self.body.expr(e).kind, ExprKind::Formatted { .. })
            && self.g.copy_glue(&ty).is_some();
        if copied {
            let v = if matches!(dest, Dest::Return) { self.returned(e) } else { self.expr(e) };
            self.put(&dest, v, &ty);
            return;
        }
        self.made_into(e, dest);
    }

    /// `value_into`, of `e` itself where it is copied too.
    fn made_into(&mut self, e: ExprId, dest: Dest) {
        let ty = self.ty(e).clone();
        match &self.body.expr(e).kind {
            ExprKind::Block(b) => self.block_into(*b, dest),
            ExprKind::If { cond, then, else_branch } => {
                let (cond, then, else_branch) = (*cond, *then, *else_branch);
                // A condition made of compile-time queries alone, decided for this instance:
                // only the branch it takes is emitted. Both were checked (spec §8.3, T-0630).
                if let Some(taken) = self.folded_cond(cond) {
                    let live = if taken { Some(then) } else { else_branch };
                    if let Some(b) = live {
                        let stmts = self.nested(|l| l.block_into(b, dest.clone()));
                        self.push(Stmt::Block(stmts));
                    }
                    return;
                }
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
                // value takes what it holds, and drops it where the `if let` ends. Asked of the
                // Dazzle expression too: `if let s = striker` moves `striker` out, into a
                // temporary whose C is a bare name, as a place's is (T-0640).
                let made = !is_lvalue(&o) || !names_place(self.body, operand);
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
                        let (has, v) = opt_parts(o.clone(), self.g.niche(inner));
                        let points = matches!(bt, Ty::Ref { .. })
                            && !lends_view(&bt)
                            && self.g.trait_object(&bt).is_none()
                            && !matches!(**inner, Ty::Ref { .. });
                        (has, if points { v.addr() } else { v })
                    }
                    // A pointer, or a handle's target: a binding that is not a reference
                    // copies what it points at (`if let v = rc_of_i32`).
                    Ty::Ptr { .. } | Ty::OwnPtr { .. } => {
                        let bt = self.body.local(binding).ty.clone();
                        let copies =
                            !matches!(bt, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. })
                                && self.g.trait_object(&oty).is_none();
                        let v = if copies {
                            o.clone().deref()
                        } else {
                            self.as_reference(o.clone(), &oty, &bt)
                        };
                        (self.non_null(o.clone(), &oty), v)
                    }
                    // Through a reference: the binding is the value's address when it is a
                    // reference itself, the value otherwise.
                    Ty::Ref { inner, .. } if matches!(**inner, Ty::Optional(_)) => {
                        let Ty::Optional(held) = &**inner else { unreachable!() };
                        let (has, v) = opt_parts(o.clone().deref(), self.g.niche(held));
                        let bt = &self.body.local(binding).ty;
                        let by_ref = matches!(bt, Ty::Ref { .. }) && !lends_view(bt);
                        (has, if by_ref { v.addr() } else { v })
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
                    // Bound by reference, what the optional holds stays in it, and goes with
                    // it as the statement ends.
                    (Ty::Optional(_), Ty::Ref { .. }) => {
                        if let Some(glue) = self.g.drop_glue(&oty).filter(|_| made) {
                            self.stmt_drops.push((o.clone().addr(), glue));
                        }
                        None
                    }
                    (Ty::Optional(_), _) if made => self.g.drop_glue(&bt),
                    _ => None,
                };
                let t = self.nested(|l| {
                    l.scopes.push(Scope { drops: Vec::new(), lp: None });
                    l.push(Stmt::Decl { ty: bc, name: name.clone(), init: Some(value) });
                    if let Some(glue) = drop {
                        l.drop_local(binding, Expr::raw(name).addr(), glue);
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
                let at = self.body.expr(e).span;
                self.switch(*subject, arms, *default, dest, at)
            }
            ExprKind::Or { operand, clause } => self.or_expr(*operand, clause, &ty, dest),
            ExprKind::Formatted { args, params, body } => {
                let (args, params, body) = (args.clone(), params.clone(), *body);
                self.copy_formatted(&args);
                let vals = self.args_in_order(&args);
                for (p, v) in params.iter().zip(vals) {
                    let pt = self.body.local(*p).ty.clone();
                    let c = self.g.c_ty(&pt);
                    let name = self.names[p.index()].clone();
                    self.push(Stmt::Decl { ty: c, name, init: Some(v) });
                }
                if matches!(ty, Ty::Never) && self.self_contained(body, &params) {
                    self.cold_message(&params, body);
                    return;
                }
                if let (true, Dest::Var(text, _)) = (std::mem::take(&mut self.in_error), &dest) {
                    if self.self_contained(body, &params) && !self.text_placed_here(body) {
                        self.cold_text(&params, body, text.clone());
                        return;
                    }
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

    fn switch(
        &mut self,
        subject: ExprId,
        arms: &[hir::Arm],
        default: Option<BlockId>,
        dest: Dest,
        at: dz_span::Span,
    ) {
        let sty = self.ty(subject).clone();
        let s = self.expr(subject);
        // A text is compared as the view, wherever it is kept.
        let (s, sty) = match is_view(sty.peeled_refs()) {
            true => (self.viewed(s, &sty), sty.peeled_refs().clone()),
            false => (s, sty),
        };
        let by_pointer = matches!(sty, Ty::Ref { .. });
        let peeled = sty.peeled_refs().clone();
        let is_union = matches!(&peeled, Ty::Named { sym, .. } if matches!(self.g.table.get(*sym), Some(ItemSig::Union { .. })));
        // A value the switch owns, not a place it reads: `switch rx.recv() or unreachable`,
        // whose C is the temporary the `or` filled, as simple as a local's name. Asked of the
        // Dazzle expression, since its C cannot tell the two apart (T-0639).
        let s = if s.is_simple() {
            if by_pointer {
                s
            } else {
                self.unowned(subject, s)
            }
        } else if !by_pointer && is_union && is_lvalue(&s) {
            // A union in a place, `g->item.kind`: an arm's `&mut` binding writes its payload,
            // so the switch reads it where it is, through a pointer taken once, never a copy
            // (T-0559). Only a union: an enum, an integer or a `str` is only compared, and a
            // pointer to a C library's enum would be typed with Dazzle's name for it, which
            // MSVC refuses (C4133).
            let c = self.g.c_ty(&sty);
            let name = self.fresh("t");
            self.push(Stmt::Decl { ty: format!("{c}*"), name: name.clone(), init: Some(s.addr()) });
            Expr::raw(name).deref()
        } else {
            // A value, `switch holder()`: the switch's own temporary, dropped when its
            // statement ends, or as a jump in an arm leaves it (T-0562). No arm moves its
            // payload out, since a payload that is not plain is bound by reference (DZ0403).
            let t = self.temp_of(&sty, s);
            if let Some(glue) = self.g.drop_glue(&sty) {
                self.stmt_drops.push((t.clone().addr(), glue));
            }
            t
        };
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
        // A `switch` on a `bool` is valid C that gcc and clang warn about (`-Wswitch-bool`).
        let tag = if matches!(peeled, Ty::Bool) {
            Expr::raw(format!("(int)({})", tag.text()))
        } else {
            tag
        };
        let mut cases = Vec::new();
        self.c_switches += 1;
        for arm in arms {
            let values: Vec<Expr> = if arm.values.is_empty() {
                match &peeled {
                    Ty::Named { sym, .. } if self.g.is_enum(*sym) => {
                        let sym = *sym;
                        // Two names of one value, `case A, B`, are one label (spec §7.4).
                        let mut values: Vec<Expr> = Vec::new();
                        for &i in &arm.variants {
                            let v = self.g.enum_value(sym, i);
                            if values.iter().all(|x| x.text() != v.text()) {
                                values.push(v);
                            }
                        }
                        values
                    }
                    _ => arm.variants.iter().map(|i| Expr::raw(format!("{i}"))).collect(),
                }
            } else {
                arm.values.iter().map(|&v| self.expr(v)).collect()
            };
            let body = arm.body;
            let binding = arm.binding;
            let variant = arm.variants.first().copied();
            // A variant with nothing in it has no member in the C union (`types.rs`), so its
            // binding, `case Null(&_)`, is the union's own place as the variant's type:
            // nothing can be read through it.
            let empty = match (&peeled, variant) {
                (Ty::Named { sym, args }, Some(vi)) => match self.g.table.get(*sym) {
                    Some(ItemSig::Union { variants, .. }) => variants
                        .get(vi)
                        .is_some_and(|v| self.g.table.payload_types(*sym, args, v).is_empty()),
                    _ => false,
                },
                _ => false,
            };
            let s2 = s.clone();
            let stmts = self.nested(|l| {
                if let (Some(b), Some(vi)) = (binding, variant) {
                    let bt = l.body.local(b).ty.clone();
                    let c = l.g.c_ty(&bt);
                    let u = if by_pointer { s2.arrow("u") } else { s2.field("u") };
                    let by_ref = matches!(bt, Ty::Ref { .. } | Ty::Ptr { .. });
                    let init = match (empty, by_ref) {
                        (true, true) => Expr::raw(format!("({c})&{}", u.text())),
                        (true, false) => Expr::raw(format!("({c}){{0}}")),
                        (false, true) => u.field(format!("v{vi}")).addr(),
                        (false, false) => u.field(format!("v{vi}")),
                    };
                    let name = l.names[b.index()].clone();
                    l.push(Stmt::Decl { ty: c, name, init: Some(init) });
                }
                l.block_into(body, dest.clone());
            });
            cases.push((values, stmts));
        }
        let mut default = default.map(|b| self.nested(|l| l.block_into(b, dest.clone())));
        // An enum's `switch` covers every variant (spec §10.3), but one from C or C++ can
        // hold a value none of them has, which would fall through every case and leave the
        // switch's result unset: it panics, naming the value and the enum (spec §15.2,
        // T-0379). For a Dazzle enum the path is never taken.
        if let (None, Ty::Named { sym, .. }) = (&default, &peeled) {
            if let Some(ItemSig::Enum { backing, .. }) = self.g.table.get(*sym) {
                let signed = backing.is_signed();
                let name = self.g.res.symbol(*sym).name.clone();
                let value = Expr::cast("uint64_t", tag.clone());
                let flag = Expr::raw(if signed { "true" } else { "false" });
                let at = self.location(at).addr();
                let panic = Expr::call(
                    "dz_panic_enum",
                    vec![value, flag, Expr::raw(format!("\"{name}\"")), at],
                );
                default = Some(vec![Stmt::Expr(panic)]);
            }
        }
        self.c_switches -= 1;
        let closed = matches!(&peeled, Ty::Named { sym, .. }
            if matches!(self.g.table.get(*sym), Some(ItemSig::Union { .. })));
        self.push(Stmt::Switch { subject: tag, cases, default, closed });
    }

    fn or_expr(&mut self, operand: ExprId, clause: &hir::OrClause, ty: &Ty, dest: Dest) {
        let oty = self.ty(operand).clone();
        // `x or ignore` has no value of its own, but `x` has one, which nothing takes: it is
        // dropped (spec §9.3, T-0951).
        let ignored = match (clause, oty.peeled_refs()) {
            (hir::OrClause::Ignore, Ty::Optional(inner) | Ty::Fallible(inner))
                if !matches!(oty, Ty::Ref { .. }) =>
            {
                Some((**inner).clone())
            }
            _ => None,
        };
        let (ty, dest) = match &ignored {
            Some(inner) => (inner, Dest::None),
            None => (ty, dest),
        };
        // A call in its out form is asked to write where the value and the error go; whether
        // it is one is only known once it is lowered, so the slots it would need are only
        // made by the call if it is.
        let plan = match &oty {
            Ty::Fallible(inner)
                if matches!(self.body.expr(operand).kind, ExprKind::Call { .. }) =>
            {
                let (plan, req) = self.out_plan(inner, clause, ty, &dest);
                self.out_req = Some(req);
                self.out_used = false;
                Some(plan)
            }
            _ => None,
        };
        let o = self.expr(operand);
        self.out_req = None;
        if let (Some(plan), true) = (plan, std::mem::take(&mut self.out_used)) {
            let good = self.nested(|l| match &plan.value {
                // Where it goes already: a `let`'s local, or this body's caller's place,
                // which only its `return` is left of.
                OutValue::InPlace => {
                    if matches!(dest, Dest::Return) {
                        l.drop_temps_on_exit(0);
                        l.drop_scopes_from(0);
                        l.push(Stmt::Return(Some(Expr::raw("true"))));
                    }
                }
                OutValue::Temp(n) => {
                    if !matches!(ty, Ty::Void) {
                        l.put(&dest, Expr::raw(n.clone()), ty);
                    }
                }
                OutValue::None => {}
            });
            let error = plan.error.clone();
            let at = self.body.expr(operand).span;
            // The error owns its message (T-0617): a clause that neither keeps it nor passes
            // it on drops it first, unless the region the call was placed in frees it whole.
            let freed = self
                .placement
                .as_ref()
                .and_then(|p| p.region_for(operand))
                .is_some_and(|(_, b)| self.regions.contains(&b));
            let rehome = self.error_elsewhere(operand);
            let bad = self.nested(|l| {
                l.error_freed = freed;
                l.error_rehome = rehome;
                if let OutError::Local(name) = &error {
                    if !freed && l.drops_error(clause) {
                        let ty = l.g.error_ty();
                        if let Some(glue) = l.g.drop_glue(&ty) {
                            let place = Expr::raw(name.clone()).addr();
                            l.push(Stmt::Expr(Expr::call(glue, vec![place])));
                        }
                    }
                }
                l.or_failure(clause, at, &dest, Some(error), true)
            });
            self.push(Stmt::If { cond: o, then: good, els: bad });
            return;
        }
        let o = if o.is_simple() { o } else { self.temp_of(&oty, o) };
        let (ok, value, error) = match &oty {
            Ty::Optional(inner) => {
                let (has, value) = opt_parts(o.clone(), self.g.niche(inner));
                (has, value, None)
            }
            // A `&T?` is read through: the checker allows it only for a copyable optional,
            // so the value is copied out (18.35).
            Ty::Ref { inner, .. } if matches!(**inner, Ty::Optional(_)) => {
                let Ty::Optional(held) = &**inner else { unreachable!() };
                let (has, value) = opt_parts(o.clone().deref(), self.g.niche(held));
                (has, value, None)
            }
            Ty::Fallible(_) => {
                (o.clone().field("ok"), o.clone().field("value"), Some(o.clone().field("error")))
            }
            // `^cstr or …`: the same pointer, once it is not null (spec §15.2).
            Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::RawCStr => {
                let value = self.as_reference(o.clone(), &oty, ty);
                (self.non_null(o.clone(), &oty), value, None)
            }
            other => {
                let what = format!("`or` on {other:?}");
                self.unsupported(what);
                return;
            }
        };
        // `a or b` with both a `T?` is one too, and what `a` held is wrapped again.
        let held = match (oty.peeled_refs(), ty) {
            (Ty::Optional(held), Ty::Optional(whole)) if held == whole => &**held,
            _ => ty,
        };
        let good = self.nested(|l| {
            if !matches!(ty, Ty::Void) {
                l.put(&dest, value, held);
            }
        });
        let at = self.body.expr(operand).span;
        let rehome = self.error_elsewhere(operand);
        // As above: a call through a function value gives its error with its result, and that one
        // owns its message as well (T-0951).
        let freed = names_place(self.body, operand)
            || (self.placement.as_deref())
                .and_then(|p| p.region_for(operand))
                .is_some_and(|(_, b)| self.regions.contains(&b));
        let bad = self.nested(|l| {
            l.error_freed = freed;
            l.error_rehome = rehome;
            if let Some(place) = error.clone().filter(|_| !freed && l.drops_error(clause)) {
                let ty = l.g.error_ty();
                if let Some(glue) = l.g.drop_glue(&ty) {
                    l.push(Stmt::Expr(Expr::call(glue, vec![place.addr()])));
                }
            }
            l.or_failure(clause, at, &dest, error.map(OutError::Field), false)
        });
        self.push(Stmt::If { cond: ok, then: good, els: bad });
    }

    /// `let x = f() or <leave>`, where `f` returns `x`'s type as an optional with nothing in
    /// it to drop, and the clause leaves (`return`, `break`, `continue`, a panic): `x` is
    /// the optional's value where the call's result is, named in place, as the C++ output's
    /// `let` was (T-0222). Copied out, it was read in wide loads across the stores the call
    /// had made: `raytrace`'s `let hit = self.closest(ray, 1000) or return …`. The call
    /// still goes through its by-value wrapper, when it has an out form: called straight
    /// into the temporary, gcc's `raytrace` ran 1.5% faster again but clang's 2% slower. The
    /// name `x` is to be known by, or `None`, having lowered nothing.
    fn or_in_place(&mut self, e: ExprId, lt: &Ty) -> Option<String> {
        let ExprKind::Or { operand, clause } = &self.body.expr(e).kind else { return None };
        let (operand, clause) = (*operand, clause.clone());
        let oty = self.ty(operand).clone();
        let Ty::Optional(inner) = &oty else { return None };
        let leaves = match &clause {
            hir::OrClause::Value(v) => {
                matches!(self.ty(*v), Ty::Never)
                    || matches!(
                        self.body.expr(*v).kind,
                        ExprKind::Return(_) | ExprKind::Break(_) | ExprKind::Continue(_)
                    )
            }
            _ => false,
        };
        // A number is copied out in a register; named in place it only moved gcc's `frame`
        // about, 1% slower.
        let aggregate = matches!(**inner, Ty::Named { .. } | Ty::Tuple(_) | Ty::Array { .. });
        if !leaves
            || !aggregate
            || self.g.mangle(inner) != self.g.mangle(lt)
            || self.g.drop_glue(&oty).is_some()
        {
            return None;
        }
        if !matches!(self.body.expr(operand).kind, ExprKind::Call { .. }) {
            return None;
        }
        let o = self.expr(operand);
        let o = if is_lvalue(&o) && o.is_simple() { o } else { self.temp_of(&oty, o) };
        let at = self.body.expr(operand).span;
        let bad = self.nested(|l| l.or_failure(&clause, at, &Dest::None, None, false));
        self.push(Stmt::If { cond: o.clone().field("has"), then: Vec::new(), els: bad });
        Some(o.field("value").text())
    }

    /// Whether `call` was placed in memory this body frees, or may: a region or a shared one
    /// it opens, or a container's home or arena. The heap and the result placement outlive
    /// it.
    fn placed_here(&self, call: ExprId) -> bool {
        use dz_flow::placement::Placed;
        match self.placed(call).map(|(_, p)| p) {
            Some(Placed::Region(b)) => self.regions.contains(&b),
            Some(Placed::Shared(b)) => self.shared.contains(&b),
            Some(Placed::Home(_) | Placed::Arena { .. }) => true,
            _ => false,
        }
    }

    /// Whether the error of a failed `call`, handed on by `or return`, is somewhere other than
    /// where this body's caller keeps it: anywhere but this body's own result placement. In
    /// memory this body frees ([`Self::placed_here`], T-0617), and on the heap too, where a
    /// call placed nowhere made it: the caller keeps errors where it placed this body's call,
    /// a region it frees whole, which never frees the heap's (T-0638). With regions off,
    /// everything is on the heap, the caller's errors too, and so it is for a body that takes
    /// no result placement, a closure's: its caller keeps what it returns on the heap.
    fn error_elsewhere(&self, call: ExprId) -> bool {
        use dz_flow::placement::Placed;
        match self.placed(call).map(|(_, p)| p) {
            Some(Placed::Result) => false,
            Some(_) => self.placed_here(call),
            None => self.g.placements.is_some() && self.g.takes_result(&self.body.owner),
        }
    }

    /// The error at `place`, its message copied into this body's result placement, where
    /// the caller keeps the error `or return` hands it, and the one in memory this body frees
    /// dropped (spec §9.2, T-0617).
    fn rehome_error(&mut self, place: Expr) {
        let Some(sym) = self.g.res.lookup(self.g.res.prelude, "passed_message") else { return };
        let Some(copy) = self.g.fn_name(sym, &[]) else { return };
        let string = self.g.res.lookup(self.g.res.prelude, "String");
        let Some(string) = string.map(|s| Ty::Named { sym: s, args: Vec::new() }) else { return };
        let message = place.field("message");
        // Where the caller keeps it: the placement it passed, or the heap for a body that
        // takes none.
        let to = if self.g.takes_result(&self.body.owner) {
            Expr::raw(RESULT_PLACEMENT)
        } else {
            self.heap_placement()
        };
        let copied = Expr::call(copy, vec![message.clone().addr(), to]);
        let t = self.fresh("t");
        let c = self.g.c_ty(&string);
        let mut stmts = vec![Stmt::Decl { ty: c, name: t.clone(), init: Some(copied) }];
        if let Some(glue) = self.g.drop_glue(&string) {
            stmts.push(Stmt::Expr(Expr::call(glue, vec![message.clone().addr()])));
        }
        stmts.push(Stmt::Assign { place: message, op: "=", value: Expr::raw(t) });
        self.push(Stmt::Block(stmts));
    }

    /// Where a call in its out form under `or` writes (`or_expr`), and what it is asked. The
    /// value goes straight to a `let`'s local, or to this body's own caller's place when the
    /// `or` is what it returns, where no conversion is wanted, and to a temporary otherwise.
    /// The error goes straight to this body's own caller under `or return`, to the clause's
    /// binding under `or { e -> … }`, and to a temporary otherwise.
    fn out_plan(
        &mut self,
        inner: &Ty,
        clause: &hir::OrClause,
        ty: &Ty,
        dest: &Dest,
    ) -> (OutPlan, OutReq) {
        let m = self.g.mangle(inner);
        let same = m == self.g.mangle(ty);
        let (value, value_slot) = if matches!(inner, Ty::Void) {
            (OutValue::None, None)
        } else {
            match dest {
                Dest::Var(n, t) if same && self.g.mangle(t) == m => {
                    (OutValue::InPlace, Some(OutSlot::Ptr(Expr::raw(n.clone()).addr())))
                }
                Dest::Return if same && self.out_form && self.g.mangle(&self.body.ret) == m => {
                    (OutValue::InPlace, Some(OutSlot::Ptr(Expr::raw(OUT_VALUE))))
                }
                _ => {
                    let n = self.fresh("v");
                    let c = self.g.c_ty(inner);
                    (OutValue::Temp(n.clone()), Some(OutSlot::Decl(c, n)))
                }
            }
        };
        let propagates = self.out_form
            && matches!(clause, hir::OrClause::Value(v)
                if matches!(self.body.expr(*v).kind, ExprKind::Return(None)));
        let (error, error_slot) = if propagates {
            (OutError::Passed, OutSlot::Ptr(Expr::raw(OUT_ERROR)))
        } else {
            let n = match clause {
                hir::OrClause::Block { binding: Some(b), .. } => self.names[b.index()].clone(),
                _ => self.fresh("e"),
            };
            (OutError::Local(n.clone()), OutSlot::Decl(self.g.error_c(), n))
        };
        (OutPlan { value, error }, OutReq { value: value_slot, error: Some(error_slot) })
    }

    /// What an `or`'s clause does when its operand failed, `error` being the operand's error
    /// when it has one. With `out`, the operand was a call in its out form, and the error is
    /// where `out_plan` put it.
    /// `at` is the operand's span, which `or unreachable` names when it panics.
    /// Whether `clause`, run on a failed `!->` call, leaves the error to be dropped where it
    /// starts: it neither binds it, `{ e -> … }`, nor passes it on, `or return`, nor panics.
    fn drops_error(&self, clause: &hir::OrClause) -> bool {
        match clause {
            hir::OrClause::Block { binding, .. } => binding.is_none(),
            hir::OrClause::Value(v) => {
                !(self.body.fallible && matches!(self.body.expr(*v).kind, ExprKind::Return(None)))
            }
            hir::OrClause::Ignore => true,
            hir::OrClause::Unreachable => false,
        }
    }

    fn or_failure(
        &mut self,
        clause: &hir::OrClause,
        at: dz_span::Span,
        dest: &Dest,
        error: Option<OutError>,
        out: bool,
    ) {
        match clause {
            hir::OrClause::Value(v) => {
                let v = *v;
                if matches!(self.ty(v), Ty::Never)
                    || matches!(
                        self.body.expr(v).kind,
                        ExprKind::Return(_) | ExprKind::Break(_) | ExprKind::Continue(_)
                    )
                {
                    // `or return` on a `!->` call passes its error on (spec §9.4).
                    if let (ExprKind::Return(None), Some(err)) = (&self.body.expr(v).kind, &error) {
                        if self.body.fallible {
                            if std::mem::take(&mut self.error_rehome) {
                                let place = match err {
                                    OutError::Passed => Expr::raw(OUT_ERROR).deref(),
                                    OutError::Local(e) => Expr::raw(e.clone()),
                                    OutError::Field(e) => e.clone(),
                                };
                                self.rehome_error(place);
                            }
                            match err {
                                OutError::Passed => {
                                    self.drop_temps_on_exit(0);
                                    self.drop_scopes_from(0);
                                    self.push(Stmt::Return(Some(Expr::raw("false"))));
                                }
                                OutError::Local(e) => {
                                    self.return_result(Expr::raw(e.clone()), true)
                                }
                                OutError::Field(e) => self.return_result(e.clone(), true),
                            }
                            return;
                        }
                    }
                    self.value_into(v, Dest::None);
                } else {
                    self.value_into(v, dest.clone());
                }
            }
            hir::OrClause::Block { binding, body } => {
                // In the out form the call wrote the error into the binding itself.
                if let (Some(b), Some(OutError::Field(err)), false) = (binding, &error, out) {
                    let name = self.names[b.index()].clone();
                    let ty = self.g.error_c();
                    self.push(Stmt::Decl { ty, name, init: Some(err.clone()) });
                }
                // The error owns its message, and the binding owns the error: dropped as the
                // clause ends, unless it was moved (T-0617).
                let Some(b) = binding else {
                    self.block_into(*body, dest.clone());
                    return;
                };
                let (b, body) = (*b, *body);
                // Placed in a region and never written, it is freed with the region.
                let freed =
                    std::mem::take(&mut self.error_freed) && !writes_local(self.g, self.body, b);
                let stmts = self.nested(|l| {
                    l.scopes.push(Scope { drops: Vec::new(), lp: None });
                    let ty = l.body.local(b).ty.clone();
                    if let (false, Some(glue)) = (freed, l.g.drop_glue(&ty)) {
                        let place = Expr::raw(l.names[b.index()].clone()).addr();
                        l.drop_local(b, place, glue);
                    }
                    l.block_stmts(body, dest.clone());
                    l.end_scope();
                });
                self.push(Stmt::Block(stmts));
            }
            hir::OrClause::Ignore => {}
            // Every build panics with the location. Only inside `unsafe` may an optimised
            // build assume the success path and drop the check: a wrong assumption there is
            // undefined behaviour, which safe code never reaches (spec §9.4, D-0020, D-0094).
            hir::OrClause::Unreachable => {
                let call = if self.unsafe_depth > 0 && self.g.optimized {
                    Expr::call("DZ_UNREACHABLE", vec![])
                } else {
                    // Naming the line of what failed (spec §9.4, T-0575).
                    let loc = self.location(at).addr();
                    Expr::call("dz_panic_unreachable", vec![loc])
                };
                self.push(Stmt::Expr(call));
            }
        }
    }

    // --- expressions -----------------------------------------------------------------------

    /// The arguments of a call, in order: each evaluated before the next lifts anything.
    fn args_in_order(&mut self, args: &[ExprId]) -> Vec<Expr> {
        self.args_before(args, false)
    }

    /// [`Self::args_in_order`], where `calls_follow` says that what the caller puts after them
    /// calls something, a default left out: each argument is then complete before it (spec
    /// §7.2, T-0948).
    fn args_before(&mut self, args: &[ExprId], calls_follow: bool) -> Vec<Expr> {
        // A call that passes some by name runs them as they are written, and passes them in
        // the order of its parameters (spec §7.2).
        if let Some(order) = self.run_order(args) {
            let ran: Vec<ExprId> = order.iter().map(|&k| args[k as usize]).collect();
            let vals = self.args_as_listed(&ran, calls_follow);
            let mut out: Vec<Option<Expr>> = vec![None; args.len()];
            for (&k, v) in order.iter().zip(vals) {
                out[k as usize] = Some(v);
            }
            return out.into_iter().map(|v| v.unwrap_or(Expr::raw("0"))).collect();
        }
        self.args_as_listed(args, calls_follow)
    }

    /// The order a call's arguments `args` run in, where it is not the order they are passed
    /// in ([`hir::Body::arg_orders`]): found by the call that passes exactly these.
    fn run_order(&self, args: &[ExprId]) -> Option<Vec<u32>> {
        if args.is_empty() {
            return None;
        }
        let (_, order) = self.body.arg_orders.iter().find(|(c, _)| {
            matches!(&self.body.expr(*c).kind, ExprKind::Call { args: a, .. } if a == args)
        })?;
        (order.len() == args.len()).then(|| order.clone())
    }

    /// `args` evaluated in the order they are listed.
    fn args_as_listed(&mut self, args: &[ExprId], calls_follow: bool) -> Vec<Expr> {
        // A pack's spread and copies are entries of their own (spec §8.7).
        let items = self.flat_items(args);
        let tys: Vec<Ty> = items.iter().map(|it| self.item_ty(it)).collect();
        // The last entry that may leave, `make(2) or return`, itself or within a call of its
        // own: a value an earlier one makes, or moved out of its place, is not yet anyone's,
        // so the way out must drop it (spec §6.4).
        let last_leaving = items
            .iter()
            .rposition(|it| matches!(*it, ArgItem::Expr(a) if may_leave(self.body, a)))
            .unwrap_or(0);
        let mut held_for_exit: Vec<String> = Vec::new();
        let mut spread_bases: HashMap<ExprId, (Expr, bool)> = HashMap::new();
        let mut vals: Vec<Expr> = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let before = self.out.last().map_or(0, Vec::len);
            let v = match *item {
                ArgItem::Elem { spread, index } => {
                    let (base, through) = match spread_bases.get(&spread) {
                        Some(b) => b.clone(),
                        None => {
                            let place = self.spread_place(spread);
                            let pty = self.ty(place).clone();
                            let through = matches!(pty, Ty::Ref { .. } | Ty::Ptr { .. });
                            let b = self.expr(place);
                            let b = if b.is_simple() || is_lvalue(&b) {
                                b
                            } else {
                                self.temp_of(&pty, b)
                            };
                            spread_bases.insert(spread, (b.clone(), through));
                            (b, through)
                        }
                    };
                    let elem = if through {
                        base.arrow(format!("v{index}"))
                    } else {
                        base.field(format!("v{index}"))
                    };
                    // An element that is dropped is moved out, which leaves its place
                    // empty (spec §6.4, §8.7): the tuple's own drop then finds nothing.
                    let ety = self.item_ty(item);
                    if self.g.drop_glue(&ety).is_some() && is_lvalue(&elem) {
                        let t = self.temp_of(&ety, elem.clone());
                        let c = self.g.c_ty(&ety);
                        self.reset(elem, &ety, &c);
                        let ArgItem::Elem { spread, index } = *item else { unreachable!() };
                        if let Some((l, mut path)) =
                            moved_path(self.body, self.spread_place(spread))
                        {
                            path.push(index);
                            self.clear_flag(l, &path);
                        }
                        t
                    } else {
                        elem
                    }
                }
                ArgItem::Expr(a) if self.is_control(a) => match self.sliced_branch(a) {
                    Some(v) => v,
                    None => {
                        let c = self.g.c_ty(self.ty(a));
                        let name = self.fresh("t");
                        self.push(Stmt::Decl { ty: c, name: name.clone(), init: None });
                        let at = self.ty(a).clone();
                        self.value_into(a, Dest::Var(name.clone(), at));
                        Expr::raw(name)
                    }
                },
                ArgItem::Expr(a) => {
                    let v = self.expr(a);
                    // A union's literal passed by value is built in a local, member by
                    // member, as `union_stores` says why: a list's `push(Token::Number{..})`.
                    if union_stores(&Expr::raw("dz_probe"), &v).is_some() {
                        let at = self.ty(a).clone();
                        self.temp_of(&at, v)
                    } else {
                        v
                    }
                }
            };
            // A value with a drop, before an entry that may leave: held in a local the way out
            // drops, until the list takes it.
            let v = if i < last_leaving && self.hands_over(item) {
                self.hold_for_exit(v, &tys[i], &mut held_for_exit)
            } else {
                v
            };
            let lifted = self.out.last().map_or(0, Vec::len) > before;
            if lifted && !vals.is_empty() {
                // Something before this argument may read what its lifted work changes: the
                // earlier arguments are put in locals first, above that work.
                let mut lifted_stmts: Vec<Stmt> =
                    self.out.last_mut().unwrap().drain(before..).collect();
                for (i, earlier) in vals.iter_mut().enumerate() {
                    // A plain local is read where the call is, after that work, so one the
                    // work may write is put in a local too (T-0947).
                    let written = |l: &mut Self| {
                        !is_constant(earlier)
                            && item_expr(&items[i]).is_some_and(|e| names_place(l.body, e))
                            && l.may_be_written(&items[i..], &tys[i])
                    };
                    if !earlier.is_simple() || written(self) {
                        let ety = tys[i].clone();
                        if self.views_in_place(item_expr(&items[i]), earlier) {
                            *earlier = self.pointer_temp(&ety, earlier.clone()).deref();
                            continue;
                        }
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
        // it is a number or a pointer, which a copy cannot change the meaning of; any other plain
        // value, an array or a struct, where a later argument may write it.
        let last = match calls_follow {
            true => Some(vals.len()),
            // The last call itself is one of them, where a plain value after it reads what
            // a call may write: C may read `n` before `bump` runs in `pair(bump(&mut n), n)`
            // (T-0946).
            false => vals.iter().rposition(Expr::has_call).map(|last| {
                let after = last + 1..vals.len();
                let reads = after.into_iter().any(|i| {
                    !is_constant(&vals[i]) && self.reads_what_is_written(&items[i], &items[..=last])
                });
                last + usize::from(reads)
            }),
        };
        if let Some(last) = last {
            for i in 0..last {
                let scalar = matches!(
                    tys[i],
                    Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char | Ty::Ptr { .. }
                );
                let held = vals[i].has_call()
                    || (scalar && !is_constant(&vals[i]))
                    || (!scalar
                        && is_lvalue(&vals[i])
                        && (self.may_be_written(&items[i..], &tys[i])
                            || (calls_follow && self.default_may_write(&items[i], &tys[i]))));
                if held {
                    let ty = tys[i].clone();
                    let v = std::mem::replace(&mut vals[i], Expr::raw("0"));
                    vals[i] = if self.views_in_place(item_expr(&items[i]), &v) {
                        self.pointer_temp(&ty, v).deref()
                    } else {
                        self.hold(v, &ty)
                    };
                }
            }
        }
        // Taken by the list now: nothing drops them but what they went into.
        if !held_for_exit.is_empty() {
            self.stmt_drops.retain(|(p, _)| !held_for_exit.contains(&p.text()));
        }
        vals
    }

    /// A formatting macro is given a reference to each place it writes, though it evaluates its
    /// arguments as a call does (spec §12.9): `println!("{} {}", n, inc(&mut n))` writes `n` as it
    /// was. One of plain data that a later argument may write is copied where it stands (T-0927).
    /// Any other value is given as a reference, as a call that reads it is.
    fn copy_formatted(&mut self, args: &[ExprId]) {
        for (i, a) in args.iter().enumerate() {
            let ExprKind::Ref { place, temporary: true, .. } = self.body.expr(*a).kind else {
                continue;
            };
            let ty = self.ty(place).clone();
            let mut items = vec![ArgItem::Expr(place)];
            items.extend(args[i + 1..].iter().map(|e| ArgItem::Expr(*e)));
            if self.may_be_written(&items, &ty) {
                self.formatted_copies.insert(*a);
            }
        }
    }

    /// Whether running the rest of `items` may write what the first of them, of type `ty`, reads
    /// from memory: `by_value(xs, bump(&mut xs))` is given `xs` as it was before `bump` (spec
    /// §7.2, T-0773). Asked of plain values only: any other is moved, which leaves its place.
    fn may_be_written(&mut self, items: &[ArgItem], ty: &Ty) -> bool {
        let Some(first) = item_expr(&items[0]) else { return false };
        if self.g.drop_glue(ty).is_some() {
            return false;
        }
        if matches!(self.body.expr(first).kind, ExprKind::Const(_)) {
            return false;
        }
        let own = self.own_place(first);
        if own.is_some_and(|l| !self.is_lent(l)) {
            return false;
        }
        let mut later = items[1..].iter().filter_map(item_expr);
        later.any(|e| self.has_writer(e, own.is_none()))
    }

    /// The local of this body `place` is, or is a part of. A method's `self` is its caller's,
    /// as what a reference names is.
    fn own_place(&self, place: ExprId) -> Option<LocalId> {
        own_local(self.body, place).filter(|l| Some(*l) != self.self_ptr)
    }

    /// Whether anything in the body may write `local` from within an expression: it is lent
    /// `&mut`, a closure that writes it included, or assigned, which a block's statements do.
    fn is_lent(&mut self, local: LocalId) -> bool {
        if self.lent.is_none() {
            let body = self.body;
            let lent = body.exprs.iter().filter_map(|e| match &e.kind {
                ExprKind::Ref { mutable: true, place, .. } => own_local(body, *place),
                ExprKind::Call { callee, .. } => own_local(body, self.writes_receiver(callee)?),
                _ => None,
            });
            let assigned = body.stmts.iter().filter_map(|s| match &s.kind {
                hir::StmtKind::Assign { target, .. } => own_local(body, *target),
                _ => None,
            });
            self.lent = Some(lent.chain(assigned).collect());
        }
        self.lent.as_ref().is_some_and(|all| all.contains(&local))
    }

    /// Whether `item` reads a place that running `earlier` may write.
    fn reads_what_is_written(&mut self, item: &ArgItem, earlier: &[ArgItem]) -> bool {
        let writer = |l: &Self, anywhere: bool| {
            earlier.iter().filter_map(item_expr).any(|e| l.has_writer(e, anywhere))
        };
        let Some(e) = item_expr(item) else { return writer(self, true) };
        let mut places = Vec::new();
        read_places(self.body, e, &mut places);
        places.into_iter().any(|place| match self.own_place(place) {
            Some(l) => self.is_lent(l) && writer(self, false),
            None => writer(self, true),
        })
    }

    /// Whether a parameter's default, which sees nothing of this body's, may write the plain
    /// value `item` names: one that is no local's own, a static or what a reference names.
    fn default_may_write(&mut self, item: &ArgItem, ty: &Ty) -> bool {
        self.g.drop_glue(ty).is_none()
            && item_expr(item).is_none_or(|e| self.own_place(e).is_none())
    }

    /// The receiver of a call of a `&mut self` method.
    fn writes_receiver(&self, callee: &hir::Callee) -> Option<ExprId> {
        let (hir::Callee::Method { recv, owner, name, .. }
        | hir::Callee::BaseMethod { recv, owner, name }) = callee
        else {
            return None;
        };
        let sig = self.g.table.methods_sig(*owner).and_then(|s| s.methods.get(name));
        sig.is_none_or(|s| s.takes_self == Some(true)).then_some(*recv)
    }

    /// Whether a call in `e` may write memory its caller sees: one of a `&mut self` method, one
    /// given a `&mut`, a pointer or a function, or, `anywhere`, one of the program's, which may write a static or go through
    /// an `Rc`.
    fn has_writer(&self, e: ExprId, anywhere: bool) -> bool {
        let kind = &self.body.expr(e).kind;
        if let ExprKind::Call { callee, args } = kind {
            let owner = match callee {
                hir::Callee::Fn { sym, .. } => Some(*sym),
                hir::Callee::Method { owner, .. }
                | hir::Callee::BaseMethod { owner, .. }
                | hir::Callee::Assoc { owner, .. }
                | hir::Callee::TraitFn { trait_sym: owner, .. }
                | hir::Callee::Ctor { owner, .. } => Some(*owner),
                hir::Callee::Value(_) => None,
            };
            let of_program = owner.is_none_or(|s| {
                let file = self.g.map.try_get(self.g.res.symbol(s).file);
                file.is_none_or(|f| {
                    !f.path().starts_with("<std>")
                        && f.path().extension().is_some_and(|x| x == "dz")
                })
            });
            let hands_over = |a: &ExprId| {
                let ty = self.ty(*a);
                matches!(ty.peeled_refs(), Ty::Slice { mutable: true, .. })
                    || matches!(
                        ty,
                        Ty::Ref { mutable: true, .. }
                            | Ty::Ptr { .. }
                            | Ty::OwnPtr { .. }
                            | Ty::Fn { .. }
                    )
            };
            if owner.is_none()
                || (anywhere && of_program)
                || self.writes_receiver(callee).is_some()
                || args.iter().any(hands_over)
            {
                return true;
            }
        }
        let mut found = false;
        let looked = hir::remap_children(kind, &mut |c| {
            found = found || self.has_writer(c, anywhere);
            c
        });
        found || looked.is_none()
    }

    /// `v`, a value of type `ty` on its way to what will own it, in a local that a way out
    /// taken before then drops. Whoever takes it unlists it again, by its place in `held`.
    fn hold_for_exit(&mut self, v: Expr, ty: &Ty, held: &mut Vec<String>) -> Expr {
        let Some(glue) = self.g.drop_glue(ty) else { return v };
        let t = if is_lvalue(&v) { v } else { self.temp_of(ty, v) };
        held.push(t.clone().addr().text());
        self.stmt_drops.push((t.clone().addr(), glue));
        t
    }

    /// Whether `item`'s value is no place's: made here, copied, or moved out of its place,
    /// which is left empty. A place only read is dropped by its scope instead.
    fn hands_over(&self, item: &ArgItem) -> bool {
        match *item {
            ArgItem::Expr(e) => self.body.is_clone(e) || !names_place(self.body, e),
            // Moved out of the tuple it is spread from, when it is dropped.
            ArgItem::Elem { .. } => true,
        }
    }

    /// The entries `args` stand for: a pack's copies each, and a spread's elements each, as
    /// monomorphization left them (spec §8.7).
    fn flat_items(&self, args: &[ExprId]) -> Vec<ArgItem> {
        let mut out = Vec::new();
        for &a in args {
            self.flat_into(a, &mut out);
        }
        out
    }

    fn flat_into(&self, a: ExprId, out: &mut Vec<ArgItem>) {
        match &self.body.expr(a).kind {
            ExprKind::Expanded(copies) => {
                for &c in copies {
                    self.flat_into(c, out);
                }
            }
            ExprKind::Spread { from, to, .. } => {
                let n = self.spread_parts(a).len();
                let (lo, hi) = (from.index(n), to.index(n).max(from.index(n)));
                out.extend((lo..hi).map(|index| ArgItem::Elem { spread: a, index }));
            }
            ExprKind::SpreadRest { of, from, to } => {
                let n = self.spread_parts(*of).len();
                let (lo, hi) = (from.index(n), to.index(n).max(from.index(n)));
                out.extend((lo..hi).map(|index| ArgItem::Elem { spread: *of, index }));
            }
            _ => out.push(ArgItem::Expr(a)),
        }
    }

    /// The tuple place a spread reads its elements from.
    fn spread_place(&self, spread: ExprId) -> ExprId {
        let ExprKind::Spread { base, .. } = self.body.expr(spread).kind else { return spread };
        match self.body.expr(base).kind {
            ExprKind::Move(p) => p,
            _ => base,
        }
    }

    fn spread_parts(&self, spread: ExprId) -> Vec<Ty> {
        match self.ty(self.spread_place(spread)).peeled_refs() {
            Ty::Tuple(parts) => parts.clone(),
            _ => Vec::new(),
        }
    }

    fn item_ty(&self, item: &ArgItem) -> Ty {
        match *item {
            ArgItem::Expr(e) => self.ty(e).clone(),
            ArgItem::Elem { spread, index } => {
                self.spread_parts(spread).get(index).cloned().unwrap_or(Ty::Error)
            }
        }
    }

    /// The type of each entry `args` stand for, as `args_in_order` lowers them.
    fn flat_tys(&self, args: &[ExprId]) -> Vec<Ty> {
        self.flat_items(args).iter().map(|it| self.item_ty(it)).collect()
    }

    /// `v`, of type `ty`, in a local of its own. A reference read as the value it refers
    /// to (`*index_mut(…)`) keeps the pointer and reads through it.
    fn hold(&mut self, v: Expr, ty: &Ty) -> Expr {
        match v {
            Expr::Deref(inner) if matches!(ty, Ty::Ref { .. }) && !lends_view(ty) => {
                self.temp_of(ty, *inner).deref()
            }
            v => self.temp_of(ty, v),
        }
    }

    /// `&v` for `v`, the value of `e`, which is no place: it lives to the end of the block
    /// the statement is in (spec §6.5, T-0138), as `&5` does. Made on a branch, it is built
    /// only if the branch runs, and dropped at the block's end only if it was.
    fn held(&mut self, e: ExprId, v: Expr) -> Expr {
        let ty = self.ty(e).clone();
        let c = self.g.c_ty(&ty);
        let name = self.fresh("held");
        let glue = self.g.drop_glue(&ty);
        let depth = self.stmt_out_depth.clamp(1, self.out.len());
        let scope = self.stmt_scope_depth.clamp(1, self.scopes.len().max(1)) - 1;
        if depth == self.out.len() {
            self.push(Stmt::Decl { ty: c, name: name.clone(), init: Some(v) });
            if let (Some(glue), Some(sc)) = (glue, self.scopes.get_mut(scope)) {
                sc.drops.push((Expr::raw(name.clone()).addr(), glue));
            }
            return Expr::raw(name).addr();
        }
        let flag = format!("{name}_built");
        let outer = &mut self.out[depth - 1];
        outer.push(Stmt::Decl { ty: c, name: name.clone(), init: None });
        if glue.is_some() {
            outer.push(Stmt::Decl {
                ty: "bool".into(),
                name: flag.clone(),
                init: Some(Expr::raw("false")),
            });
        }
        // A `while`'s condition makes one on each pass: the last pass's is dropped first (T-0987).
        if let (Some(glue), true) = (&glue, self.in_while_cond) {
            let last = Expr::raw(name.clone()).addr();
            self.push(Stmt::If {
                cond: Expr::raw(flag.clone()),
                then: vec![Stmt::Expr(Expr::call(glue.clone(), vec![last]))],
                els: Vec::new(),
            });
        }
        self.push(Stmt::Assign { place: Expr::raw(name.clone()), op: "=", value: v });
        if let Some(glue) = glue {
            self.push(Stmt::Assign {
                place: Expr::raw(flag.clone()),
                op: "=",
                value: Expr::raw("true"),
            });
            if let Some(sc) = self.scopes.get_mut(scope) {
                sc.drops.push((
                    Expr::raw(name.clone()).addr(),
                    format!("{HELD}{flag}{HELD_GLUE}{glue}"),
                ));
            }
        }
        Expr::raw(name).addr()
    }

    /// `e` as a place: something whose address can be taken. A value that is no place is
    /// a temporary, dropped as the statement ends (spec §6.5). Which it is comes from the
    /// HIR, not the C's shape: `if`, `switch`, `or` and `format!` write their value into
    /// a fresh local, a name like any place's, and were never dropped (T-0389).
    fn place(&mut self, e: ExprId) -> Expr {
        let v = self.expr(e);
        self.unowned(e, v)
    }

    /// `v`, the value of `e`, where whoever asked only reads it: a place is left as it is, and
    /// a value made here, which nobody owns, is put in a temporary the statement drops. The one
    /// answer to whether an expression made a value nobody owns: a receiver, the right side of
    /// a comparison, what `.clone()` copies, an `if let &x` and a `switch` each had their own,
    /// and some never dropped it (T-0808).
    fn unowned(&mut self, e: ExprId, v: Expr) -> Expr {
        let held = names_place(self.body, e) || self.held_roots.contains_key(&e);
        if is_lvalue(&v) && held {
            return v;
        }
        let ty = self.ty(e).clone();
        let t = if is_lvalue(&v) { v } else { self.temp_of(&ty, v) };
        if let Some(glue) = self.g.drop_glue(&ty) {
            self.stmt_drops.push((t.clone().addr(), glue));
        }
        t
    }

    /// `v`, the value of argument `item`, as a parameter of type `to` takes it. One given by
    /// value where a reference is wanted, `a == make()` calling `eq(&self, rhs: &Self)`, is
    /// only lent: the statement drops it.
    fn coerce_arg(&mut self, item: Option<ExprId>, v: Expr, from: &Ty, to: &Ty) -> Expr {
        let lent = matches!(to, Ty::Ref { .. }) && !matches!(from, Ty::Ref { .. });
        let v = match item {
            Some(e) if lent && self.g.drop_glue(from).is_some() => self.unowned(e, v),
            _ => v,
        };
        self.coerce(v, from, to)
    }

    /// The value of `part`, at `path` of the value `root` makes, moved out of it (spec §6.4):
    /// the rest is dropped as the statement ends, and the part is whoever takes it to drop.
    fn take_part(&mut self, root: ExprId, part: ExprId, path: &[usize]) -> Expr {
        let (rty, pty) = (self.ty(root).clone(), self.ty(part).clone());
        let v = self.expr(root);
        let whole = if is_lvalue(&v) { v } else { self.temp_of(&rty, v) };
        // `part` is read from the temporary just made, not from another of its own.
        self.held_roots.insert(root, whole.clone());
        let at = self.expr(part);
        self.held_roots.remove(&root);
        let taken = self.temp_of(&pty, at.clone());
        let mut rest = Vec::new();
        if !self.drops_beside(whole, &rty, path, &mut rest) {
            let c = self.g.c_ty(&pty);
            self.reset(at, &pty, &c);
        }
        // They run last first (`flush_stmt_drops`).
        self.stmt_drops.extend(rest.into_iter().rev());
        taken
    }

    /// The drops of all of `place`, a `ty`, but the part at `path`, in the order the type's
    /// own drop runs them. Whether the part was left out: a type that is only dropped whole
    /// is, and the part has to be reset for it.
    fn drops_beside(
        &mut self,
        place: Expr,
        ty: &Ty,
        path: &[usize],
        out: &mut Vec<(Expr, String)>,
    ) -> bool {
        let Some((&first, deeper)) = path.split_first() else { return true };
        let Some(order) = self.g.drop_order(ty) else {
            if let Some(glue) = self.g.drop_glue(ty) {
                out.push((place.addr(), glue));
            }
            return false;
        };
        let mut left_out = true;
        for (i, name, part) in order {
            let at = place.clone().field(name);
            if i == first {
                left_out &= self.drops_beside(at, &part, deeper, out);
            } else if let Some(glue) = self.g.drop_glue(&part) {
                out.push((at.addr(), glue));
            }
        }
        left_out
    }

    /// A pointer to the value of `e`, which is of type `T` (a place, or a temporary) or of
    /// type `&T` (already a pointer).
    fn pointer_to(&mut self, e: ExprId) -> Expr {
        match self.ty(e) {
            t @ Ty::Ref { .. } if !lends_view(t) => self.expr(e),
            _ => self.place(e).addr(),
        }
    }

    /// `v`, of type `t`, a slice or a text or a reference to one, as the view itself.
    fn viewed(&self, v: Expr, t: &Ty) -> Expr {
        match t {
            Ty::Ref { .. } if lends_view(t) => v,
            Ty::Ref { inner, .. } if self.g.ref_to_ref(t) => self.viewed(v, inner),
            Ty::Ref { inner, .. } => self.viewed(v.deref(), inner),
            _ => v,
        }
    }

    fn expr(&mut self, e: ExprId) -> Expr {
        let outer = std::mem::replace(&mut self.at, self.body.expr(e).span);
        let v = self.expr_here(e);
        self.at = outer;
        v
    }

    fn expr_here(&mut self, e: ExprId) -> Expr {
        // `x.clone()` is `x` marked as copied (spec §6.3): its copy, made from where it is.
        if self.body.is_clone(e) {
            let ty = self.ty(e).clone();
            // A copy the compiler placed is built where it was placed (T-0140).
            let placed = self.placed(e).is_some();
            if let Some(glue) = self.g.placed_copy_glue(&ty).filter(|_| placed) {
                let v = self.expr_value(e);
                let p = self.unowned(e, v);
                let at = self.call_placement(e);
                let p = self.copied_from(e, p);
                return Expr::call(glue, vec![p, at]);
            }
            if let Some(glue) = self.g.copy_glue(&ty) {
                let v = self.expr_value(e);
                let p = self.unowned(e, v);
                let p = self.copied_from(e, p);
                return Expr::call(glue, vec![p]);
            }
        }
        self.expr_value(e)
    }

    /// The address of `p`, the value of `e`, for the function that copies it, which takes a
    /// plain pointer: a place behind a `^T` is `const` to C.
    fn copied_from(&mut self, e: ExprId, p: Expr) -> Expr {
        if !self.through_read_only(e) {
            return p.addr();
        }
        let c = self.g.c_ty(self.ty(e));
        Expr::cast(format!("{c}*"), p.addr())
    }

    /// Holds the temporary `place` is a part of, `make()` for `&make().name` or
    /// `make()[0..2]`, to the end of the block, as `&make()` is: the ownership checks take a
    /// view of one to live that long (`dz_check::storage::temporary_root`, T-0769). `whole`
    /// where the view is of all of it too.
    fn hold_root(&mut self, place: ExprId, whole: bool) {
        let root = storage::temporary_root(self.g.hir, self.g.table, self.body, place);
        let Some(root) = root.filter(|r| whole || *r != place) else { return };
        self.held_roots.remove(&root);
        let v = self.expr(root);
        // A constant array may be held already, where it is named.
        let named =
            matches!(self.body.expr(root).kind, ExprKind::Const(_) | ExprKind::AssocConst { .. });
        let at = if named && is_lvalue(&v) { v } else { self.held(root, v).deref() };
        self.held_roots.insert(root, at);
    }

    /// `v`, the constant `e` names. An array computed where it is used is held to the end of
    /// the block, which is how long the ownership checks take a slice of it to live (T-0769).
    /// One that owns memory is held only where a slice is made of it: read by value it is the
    /// reader's, to drop.
    fn held_constant(&mut self, e: ExprId, v: Expr) -> Expr {
        let ty = self.ty(e).clone();
        if !matches!(ty, Ty::Array { .. })
            || is_lvalue(&v)
            || (self.g.drop_glue(&ty).is_some() && !self.arrays_viewed.contains(&e))
        {
            return v;
        }
        self.held(e, v).deref()
    }

    /// The value of the imported integer constant `e` is, or is the negative of.
    fn foreign_int(&self, e: ExprId) -> Option<i128> {
        match self.body.expr(e).kind {
            ExprKind::Const(sym) => self.g.table.foreign_ints.get(&sym).copied(),
            ExprKind::Unary { op: UnaryOp::Neg, operand } => self.foreign_int(operand).map(|v| -v),
            _ => None,
        }
    }

    /// The value of imported integer constant `sym`, where an `i32` does not hold it.
    fn wide_foreign_int(&self, sym: SymbolId) -> Option<i128> {
        let v = *self.g.table.foreign_ints.get(&sym)?;
        (v < i128::from(i32::MIN) || v > i128::from(i32::MAX)).then_some(v)
    }

    fn expr_value(&mut self, e: ExprId) -> Expr {
        if let Some(at) = self.held_roots.get(&e) {
            return at.clone();
        }
        let ex = self.body.expr(e);
        let ty = ex.ty.clone();
        match &ex.kind {
            ExprKind::Error => self.unsupported("an expression the checker refused"),
            ExprKind::Fields { .. } | ExprKind::FieldIndex(_) | ExprKind::FieldName(_) => {
                self.unsupported("a `#for` no instance wrote out")
            }
            ExprKind::Closure { index, env } => self.closure(*index, env),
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
                Expr::call(format!("dz_none__{c}"), vec![])
            }
            ExprKind::Local(l) if self.self_ptr == Some(*l) => Expr::raw("self").deref(),
            ExprKind::Local(l) => match self.names[l.index()].strip_prefix(DEREF) {
                Some(p) => Expr::raw(p).deref(),
                None => Expr::raw(self.names[l.index()].clone()),
            },
            ExprKind::Const(sym) => {
                let sym = *sym;
                // A C++ header's constant, which no C header names: its value (T-0352).
                if let Some(v) = self.g.wrapped_const(sym) {
                    let c = self.g.c_ty(&ty);
                    return Expr::Cast(c, Box::new(Expr::raw(v)));
                }
                // A C header's integer past an `i32` is written as its value: `-1u` by name is a
                // warning of MSVC's, and an enumerator past an `int` is one to it (T-0949).
                if let (Some(v), Ty::Int(_) | Ty::Float(_)) = (self.wide_foreign_int(sym), &ty) {
                    return int_literal(v, &ty);
                }
                // A C header's constant, an enumerator or a macro: its own name (spec §15.2).
                if self.g.ws.module(self.g.res.symbol(sym).module).foreign.is_some() {
                    if let Some(path) = self.g.res.cpp_path(sym) {
                        if !path.trim_start_matches("::").contains("::") {
                            let v = Expr::raw(path.trim_start_matches("::").to_owned());
                            // A number is a value, not a place: cast, `&` takes a temporary.
                            // A struct macro is a compound literal, which is a place in C.
                            // A pointer or function pointer is cast to Dazzle's spelling of
                            // it, as the C++ output's is: a loader's `#define
                            // glGetShaderInfoLog glad_glGetShaderInfoLog` takes a `GLchar *`
                            // that Dazzle passes as `int8_t *`, which `-Wall` calls a
                            // difference in signedness. The two are the same on every ABI
                            // Dazzle targets (spec §15.2).
                            if matches!(
                                ty,
                                Ty::Int(_)
                                    | Ty::Float(_)
                                    | Ty::Bool
                                    | Ty::Char
                                    | Ty::Ptr { .. }
                                    | Ty::Fn { .. }
                            ) {
                                let c = self.g.c_ty(&ty);
                                return Expr::Cast(c, Box::new(v));
                            }
                            return v;
                        }
                    }
                }
                match self.g.const_fn(sym) {
                    Some((f, true)) => Expr::call(f, vec![]).deref(),
                    Some((f, false)) => self.held_constant(e, Expr::call(f, vec![])),
                    None => {
                        self.unsupported(format!("the constant {}", self.g.res.symbol(sym).name))
                    }
                }
            }
            ExprKind::Static(sym) => {
                let sym = *sym;
                // A header's global: C++ owns it, so the C reaches it where it is (T-0364).
                if self.g.ws.module(self.g.res.symbol(sym).module).foreign.is_some() {
                    let c = self.g.c_ty(&ty);
                    return match self.g.foreign_static(sym) {
                        Some(at) => Expr::Cast(format!("{c}*"), Box::new(Expr::raw(at))).deref(),
                        None => self.unsupported(format!(
                            "the global variable `{}`",
                            self.g.res.symbol(sym).name
                        )),
                    };
                }
                match self.g.static_place(sym, &ty) {
                    Some(global) if self.g.constant_statics.contains(&global) => Expr::raw(global),
                    Some(get) => Expr::call(get, vec![]).deref(),
                    None => {
                        self.unsupported(format!("the static `{}`", self.g.res.symbol(sym).name))
                    }
                }
            }
            ExprKind::AssocConst { owner, name } => {
                let (owner, name) = (*owner, name.clone());
                let v = self.assoc_const(owner, &name, &ty);
                self.held_constant(e, v)
            }
            ExprKind::FnItem { sym, type_args } => {
                let (sym, args) = (*sym, type_args.clone());
                match self.g.fn_name(sym, &args) {
                    Some(f) => {
                        // A function with a pack parameter, as a value, takes the pack's
                        // elements as parameters of their own (spec §8.7); its C function
                        // takes them as one tuple, so the value is a wrapper that makes it.
                        let packed = self.g.fn_body(sym, &args).filter(|b| b.pack_param.is_some());
                        match (packed, ty.clone()) {
                            (Some(b), Ty::Fn { params, ret, .. }) => {
                                self.flat_wrapper(&f, &b, &params, &ret)
                            }
                            (None, Ty::Fn { params, ret, .. }) => {
                                let fails = matches!(
                                    self.g.table.get(sym),
                                    Some(ItemSig::Fn(s)) if s.fallible
                                );
                                Expr::raw(self.g.value_of_type(&f, fails, &params, &ret))
                            }
                            _ => Expr::raw(f),
                        }
                    }
                    None => self.unsupported("a function used as a value"),
                }
            }
            // `Counter::add` as a value: the method's own C function, which takes the receiver
            // as its first parameter, as the function type does (spec §8.1, T-0261).
            ExprKind::MethodItem { owner, owner_args, name, method_args } => {
                let (owner, oargs, name, margs) =
                    (*owner, owner_args.clone(), name.clone(), method_args.clone());
                let f = if margs.is_empty() {
                    let member = BodyOwner::Method { owner, name: name.clone() };
                    self.g.member_name(owner, &oargs, &member, &names::method(&name))
                } else {
                    self.g.method_instance_name(owner, &oargs, &name, &margs)
                };
                let fails = self.g.table.with_bases(owner).into_iter().any(|s| {
                    self.g
                        .table
                        .methods_sig(s)
                        .and_then(|m| m.methods.get(&name))
                        .is_some_and(|m| m.fallible)
                });
                match (f, ty.clone()) {
                    (Some(f), Ty::Fn { params, ret, .. }) => {
                        Expr::raw(self.g.value_of_type(&f, fails, &params, &ret))
                    }
                    (Some(f), _) => Expr::raw(f),
                    (None, _) => self.unsupported("a method used as a value"),
                }
            }
            ExprKind::Field { base, index } => {
                let (base, index) = (*base, *index);
                self.field(base, index)
            }
            ExprKind::TupleIndex { base, index } => {
                let (base, index) = (*base, *index);
                let bty = self.ty(base).clone();
                // As a field is: a part of a tuple nothing holds leaves the rest to be dropped.
                if matches!(bty, Ty::Ref { .. } | Ty::Ptr { .. }) {
                    self.expr(base).arrow(format!("v{index}"))
                } else {
                    self.place(base).field(format!("v{index}"))
                }
            }
            ExprKind::Index { base, index } => {
                let (base, index) = (*base, *index);
                self.index(e, base, index)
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
                    _ if lends_view(&it) => v,
                    // A reference to a reference is the reference (`c_ty`, T-0449): read
                    // through, it is what it refers to already.
                    _ if self.g.ref_to_ref(&it) => v,
                    _ => v.deref(),
                }
            }
            ExprKind::Ref { place, temporary, .. } => {
                let (place, temporary) = (*place, *temporary);
                let pty = self.ty(place).clone();
                // A slice and a string are views already: a `&` of one is the view. A `&mut` is
                // where it is kept.
                if is_view(&pty) && !matches!(ty, Ty::Ref { mutable: true, .. }) {
                    let v = self.expr(place);
                    let copied = self.formatted_copies.remove(&e) && is_lvalue(&v);
                    return if copied { self.hold(v, &pty) } else { v };
                }
                if lends_view(&ty) && is_view(pty.peeled_refs()) {
                    let v = self.expr(place);
                    return self.viewed(v, &pty);
                }
                // `&mut xs[i]` on a container: its `index_mut` lends the reference already, and
                // `&r` on a reference C holds as one pointer is that pointer. Not `&` of an
                // element that is a `&Named`: C holds a trait object by value, two words, so
                // its address is another C type, `Named__dyn*` (T-0689).
                if matches!(pty, Ty::Ref { .. })
                    && self.g.mangle(pty.peeled_refs()) == self.g.mangle(ty.peeled_refs())
                    && self.g.c_ty(&pty) == self.g.c_ty(&ty)
                {
                    return self.expr(place);
                }
                if temporary {
                    let v = self.place(place);
                    if self.formatted_copies.remove(&e) && is_lvalue(&v) {
                        return self.hold(v, &pty).addr();
                    }
                    return v.addr();
                }
                self.hold_root(place, false);
                let v = self.expr(place);
                // Control flow's value is in a fresh local, which only looks like a place
                // (T-0389): it is held, as any other value is. So does a function named as a
                // value: `&double` refers to a value that holds it, not to its code.
                let function = matches!(
                    self.body.expr(place).kind,
                    ExprKind::FnItem { .. }
                        | ExprKind::MethodItem { .. }
                        | ExprKind::Closure { .. }
                );
                if is_lvalue(&v) && !function && !self.is_control(place) {
                    // `&p[0].value` through a `^T` is a `T const*` to C, which the
                    // reference's type is not.
                    if self.through_read_only(place) {
                        return Expr::Cast(self.g.c_ty(&ty), Box::new(v.addr()));
                    }
                    return v.addr();
                }
                self.held(place, v)
            }
            ExprKind::Unary { .. } | ExprKind::Binary { .. } | ExprKind::Cast { .. }
                if let Some(v) =
                    folded_int(self.body, e, self.g.ws.target.pointer_bits(), None) =>
            {
                int_literal(v, &ty)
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
                // A header's constant cut to a narrower type is the value it makes, as a
                // literal is (`folded_int`): MSVC warns of a constant a cast cuts (C4310).
                if let (Some(v), Ty::Int(i)) = (self.foreign_int(operand), &ty) {
                    let bits = self.g.ws.target.pointer_bits();
                    if wrap_int(v, *i, bits) != v {
                        return int_literal(wrap_int(v, *i, bits), &ty);
                    }
                }
                // `&Vec3` as `&Vec2`, which it begins with: the same address as the base's
                // pointer, how `Vec2::eq(self, rhs)` reaches the base's implementation (spec
                // §7.3, T-0619).
                if let (Ty::Ref { inner: have, .. }, Ty::Ref { inner: want, .. }) = (&from, &ty) {
                    if matches!((&**have, &**want), (Ty::Named { .. }, Ty::Named { .. }))
                        && self.g.mangle(have) != self.g.mangle(want)
                    {
                        let v = self.expr(operand);
                        let c = format!("{}*", self.g.c_ty(want));
                        return Expr::Cast(c, Box::new(v));
                    }
                }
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
                self.struct_lit(sym, &fields, &ty, Some(e))
            }
            ExprKind::Tuple(parts) => {
                let parts = parts.clone();
                let c = self.g.c_ty(&ty);
                let vals = self.args_in_order(&parts);
                let vals = self.settle_typed(&parts, vals);
                let part_tys = self.flat_tys(&parts);
                let vals = match &ty {
                    Ty::Tuple(tys) if tys.len() == vals.len() && tys.len() == part_tys.len() => {
                        let each = vals.into_iter().zip(&part_tys).zip(tys);
                        each.map(|((v, from), to)| self.coerce(v, from, to)).collect()
                    }
                    _ => vals,
                };
                Expr::Compound(c, vals)
            }
            ExprKind::ArrayLit(parts) => {
                let parts = parts.clone();
                let c = self.g.c_ty(&ty);
                let vals = self.args_in_order(&parts);
                let vals = self.settle_typed(&parts, vals);
                // Each element as the element type: `[&log, &loud]` of `^Writer` is two
                // trait objects, not two pointers. A pack's copies are elements of their own,
                // each of its own type: the `Expanded` node's is not theirs.
                let part_tys = self.flat_tys(&parts);
                let vals: Vec<Expr> = match &ty {
                    Ty::Array { elem, .. } | Ty::Slice { elem, .. } | Ty::ConstSlice(elem)
                        if vals.len() == part_tys.len() =>
                    {
                        let et = (**elem).clone();
                        let mut out = Vec::with_capacity(vals.len());
                        for (v, pt) in vals.into_iter().zip(&part_tys) {
                            out.push(self.coerce(v, pt, &et));
                        }
                        out
                    }
                    _ => vals,
                };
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
                    // The arguments are the call's, which views them: dropped as the
                    // statement ends, the last first, as an array is.
                    if let Some(glue) = self.g.drop_glue(elem) {
                        for i in 0..n {
                            self.stmt_drops.push((Expr::raw(format!("&{a}[{i}]")), glue.clone()));
                        }
                    }
                    return Expr::Compound(c, vec![Expr::raw(a), Expr::raw(format!("{n}"))]);
                }
                Expr::Compound(c, vec![Expr::raw(format!("{{ {} }}", inner.join(", ")))])
            }
            ExprKind::EnumVariant { owner, index } => {
                let (owner, index) = (*owner, *index);
                self.g.enum_value(owner, index)
            }
            ExprKind::UnionVariant { owner, index, payload, whole } => {
                let (owner, index, payload, whole) = (*owner, *index, payload.clone(), *whole);
                self.union_lit(owner, index, &payload, whole, &ty)
            }
            ExprKind::Call { callee, args } => {
                let (callee, args) = (callee.clone(), args.clone());
                // The call's own span, for a `#location` default it leaves out (spec §7.2).
                let span = self.body.expr(e).span;
                let outer = self.call_span.replace(span);
                let outer_call = self.call_expr.replace(e);
                let v = self.call(e, &callee, &args, &ty);
                self.call_span = outer;
                self.call_expr = outer_call;
                // Clearing a field its owner keeps an arena for resets the arena, after the
                // elements are dropped: nothing else in it is alive (T-0120).
                match &callee {
                    hir::Callee::Method { recv, name, .. }
                        if name == "clear" && args.is_empty() =>
                    {
                        match self.arena_cleared(*recv) {
                            // `clear` returns nothing: it is a statement of its own.
                            Some(r) => {
                                self.push(Stmt::Expr(v));
                                r
                            }
                            None => v,
                        }
                    }
                    _ => v,
                }
            }
            ExprKind::Move(inner) => {
                let inner = *inner;
                let ity = self.ty(inner).clone();
                if self.g.drop_glue(&ity).is_none() {
                    return self.expr(inner);
                }
                if let Some((root, path)) = self.body.part_of_temporary(inner) {
                    return self.take_part(root, inner, &path);
                }
                let p = self.expr(inner);
                if !is_lvalue(&p) {
                    return p;
                }
                // A move takes the value and leaves the place reset (spec §6.4), and no
                // longer there to be dropped (spec §6.5).
                let t = self.temp_of(&ity, p.clone());
                let c = self.g.c_ty(&ity);
                self.reset(p, &ity, &c);
                self.clear_moved_flag(inner);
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
                self.made_into(e, Dest::Var(name.clone(), ty.clone()));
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
                // Nothing in the block kills the handle: the guard is the handle itself,
                // reached through a pointer, and no count changes, as in the C++ output.
                // An atomic count up and down for each element was most of `parallel_rc`.
                if self.unguarded.contains(&e) {
                    if let ExprKind::Call { callee: dz_hir::Callee::Method { recv, .. }, .. } =
                        &self.body.expr(init).kind
                    {
                        let p = self.pointer_to(*recv);
                        self.push(Stmt::Decl {
                            ty: format!("{c}*"),
                            name: name.clone(),
                            init: Some(p),
                        });
                        self.names[guard.index()] = format!("{DEREF}{name}");
                        return self.expr(value);
                    }
                }
                let v = self.expr(init);
                self.push(Stmt::Decl { ty: c, name: name.clone(), init: Some(v) });
                if let Some(glue) = self.g.drop_glue(&gty) {
                    self.drop_local(guard, Expr::raw(name).addr(), glue);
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
                let it = self.ty(inner).clone();
                match it.peeled_refs() {
                    Ty::Array { len, .. } => Expr::raw(format!("{len}")),
                    _ => {
                        let v = self.expr(inner);
                        self.viewed(v, &it).field("len")
                    }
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
                    _ => self.viewed(v, &it).field("ptr"),
                }
            }
            ExprKind::TypeQuery { ty: t, query } => {
                let (t, query) = (t.clone(), *query);
                self.type_query(&t, query)
            }
            ExprKind::Reflect { ty: reflected, open } => {
                let (reflected, open) = (reflected.clone(), *open);
                self.g.reflect_expr(&reflected, open)
            }
            ExprKind::Builtin { name, args } => {
                let (name, args) = (name.clone(), args.clone());
                self.builtin(&name, &args, ex.span)
            }
            ExprKind::Intrinsic { name, .. } => {
                let name = name.clone();
                match name.as_str() {
                    "location" => self.location(ex.span).addr(),
                    // Where this body's own value goes: the placement its caller passed, or
                    // the heap where it takes none, and with regions off (spec §14.6).
                    "placement" => {
                        if self.g.takes_result(&self.body.owner) {
                            return Expr::raw(RESULT_PLACEMENT);
                        }
                        self.heap_placement()
                    }
                    "line" | "column" => {
                        let (line, col) = self.line_column(ex.span);
                        Expr::raw(format!("{}u", if name == "line" { line } else { col }))
                    }
                    "file" => {
                        let f = self.location_file.clone();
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
                    // A file's bytes, read by the driver, in a static array (spec §12.7).
                    "load" | "load_bytes" => {
                        let path = match &ex.kind {
                            ExprKind::Intrinsic { args, .. } => {
                                args.first().map(|a| self.body.expr(*a).span)
                            }
                            _ => None,
                        };
                        let Some(path) = path else {
                            return self.unsupported(format!("`#{name}` with no path"));
                        };
                        let bytes = self.g.loaded_bytes(self.body.file, path).to_vec();
                        let n = self.g.byte_literal(&bytes);
                        if name == "load" {
                            return Expr::raw(format!("dz_str_of({n}, {})", bytes.len()));
                        }
                        let c = self.g.c_ty(&ty);
                        Expr::raw(format!("(({c}){{ (uint8_t*){n}, {} }})", bytes.len()))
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
            ExprKind::Defaults => self.defaults(e, &ty),
            // A pack's copies and a spread are lowered by the list they stand in
            // (`args_in_order`); here only where no list holds them (spec §8.7).
            ExprKind::Spread { .. }
            | ExprKind::SpreadRest { .. }
            | ExprKind::Expand { .. }
            | ExprKind::Expanded(_) => self.unsupported("a pack outside a list"),
        }
    }

    fn location(&mut self, span: dz_span::Span) -> Expr {
        let (line, col) = self.line_column(span);
        let file = self.location_file.clone();
        let function = self.function_name();
        Expr::raw(self.g.location(&self.fn_c_name, &file, &function, line, col))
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
        // A `&mut &T`, what indexing a `mut` list of references gives, is two pointers in C.
        let b = match &bty {
            Ty::Ref { mutable: true, inner }
                if matches!(**inner, Ty::Ref { .. })
                    && !lends_view(inner)
                    && self.g.trait_object(inner).is_none() =>
            {
                b.deref()
            }
            _ => b,
        };
        let name = match bty.peeled() {
            Ty::Named { sym, .. } => match self.g.table.struct_sig(*sym) {
                Some(s) => s.fields.get(index).map(field_name),
                None => None,
            },
            Ty::Variant(sym, vi, _) => match self.g.table.get(*sym) {
                Some(ItemSig::Union { variants, .. }) => {
                    variants.get(*vi).and_then(|v| v.fields.get(index)).map(field_name)
                }
                _ => None,
            },
            Ty::Builtin(_) => Some(builtin_field(&bty, index).to_owned()),
            _ => None,
        };
        let Some(name) = name else {
            return self.unsupported(format!("a field of {:?}", bty.peeled()));
        };
        if let Ty::Named { sym, args } = bty.peeled() {
            let class = self.g.res.symbol(*sym).name.clone();
            if !self.g.mirror_has(*sym, index) {
                return self.unsupported(format!(
                    "`{name}` of the C++ class {class}, which starts inside another of its \
                     fields, so a C struct has no place for it (T-0352)"
                ));
            }
            // A class kept on the heap is a pointer to it: the field is at its offset there.
            if let Some(at) = self.g.boxed_field(*sym, index) {
                let Some(off) = at else {
                    return self.unsupported(format!(
                        "the bit-field `{name}` of the C++ class {class}, which is kept on the \
                         heap (T-0352)"
                    ));
                };
                let ft = self.g.table.struct_sig(*sym).and_then(|s| {
                    self.g.table.field_types(*sym, args, &s.fields).get(index).cloned()
                });
                let Some(ft) = ft else {
                    return self.unsupported(format!("a field of {class}"));
                };
                let c = self.g.c_ty(&ft);
                let obj = if through { b.arrow("dzw_obj") } else { b.field("dzw_obj") };
                let at = Expr::Binary(
                    "+",
                    Box::new(Expr::cast("char*", obj)),
                    Box::new(Expr::raw(off.to_string())),
                );
                return Expr::cast(format!("{c}*"), at).deref();
            }
        }
        // A `SourceLocation` is its constant's address (`dz_loc`, T-0625).
        // Its fields are read-only (spec §12.7), and read as values: the constant is `const`,
        // so a field lent, `println!`'s `&here.line`, is a copy's address.
        if matches!(bty.peeled(), Ty::Builtin(dz_hir::ty::BuiltinTy::SourceLocation)) {
            let c =
                if matches!(name.as_str(), "line" | "column") { "uint32_t" } else { "const char*" };
            return Expr::cast(c, if through { b.deref() } else { b }.arrow(name));
        }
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
                    // A pointer the header spells as another C type, `char **` for Dazzle's
                    // `^mut ^mut i8`, is read and written as Dazzle's, as a parameter is cast
                    // (spec §15.2): through its address, so it stays a place.
                    let mismatched = s.fields.get(index).is_some_and(|f| f.c_cast.is_some());
                    if let (true, Some(ft)) = (mismatched, ft) {
                        let c = self.g.c_ty(&ft);
                        return Expr::Cast(format!("{c}*"), Box::new(member.addr())).deref();
                    }
                }
            }
        }
        member
    }

    fn index(&mut self, e: ExprId, base: ExprId, index: ExprId) -> Expr {
        let bty = self.ty(base).clone();
        let steps = self.body.steps_by_pointee(e, base);
        let b = self.expr(base);
        let before = self.out.last().map_or(0, Vec::len);
        let i = self.expr(index);
        // What is indexed is complete before the index runs (spec §7.2, T-0961): in a local,
        // or where it is a place that a call finds, as `xs[f()]` is in `xs[f()][g()]`, that
        // place's address.
        let lifted = self.out.last().map_or(0, Vec::len) > before;
        let view = is_view(bty.peeled_refs());
        let rewritten = |l: &mut Self| {
            view && names_place(l.body, base)
                && l.may_be_written(&[ArgItem::Expr(base), ArgItem::Expr(index)], &bty)
        };
        let b = if (lifted || i.has_call()) && (b.has_call() || (lifted && rewritten(self))) {
            let work: Vec<Stmt> = self.out.last_mut().unwrap().drain(before..).collect();
            let b = if !view && is_lvalue(&b) {
                self.pointer_temp(&bty, b).deref()
            } else {
                let t = self.hold(b, &bty);
                if let (false, Some(glue)) = (view, self.g.drop_glue(&bty)) {
                    self.stmt_drops.push((t.clone().addr(), glue));
                }
                t
            };
            self.out.last_mut().unwrap().extend(work);
            b
        } else {
            b
        };
        let span = self.body.expr(base).span;
        match bty.peeled_refs() {
            Ty::Array { len, .. } => {
                // An array a call returns is put in a temporary first: in C the array in a
                // returned struct lives only to the end of the full expression, so
                // `&SIGNS().v[0]`, a `const` array's element passed by reference to
                // `println!`, pointed at nothing by the next statement (`-Wdangling`).
                let arr = if matches!(bty, Ty::Ref { .. }) {
                    b.deref()
                } else if is_lvalue(&b) {
                    b
                } else {
                    let t = self.temp_of(&bty, b);
                    if let Some(glue) = self.g.drop_glue(&bty) {
                        self.stmt_drops.push((t.clone().addr(), glue));
                    }
                    t
                };
                let checked = Expr::call(
                    "dz_index",
                    vec![i, Expr::raw(format!("{len}")), self.location(span).addr()],
                );
                Expr::Index(Box::new(arr.field("v")), Box::new(checked))
            }
            Ty::Slice { .. } | Ty::ConstSlice(_) => {
                let b = self.viewed(b, &bty);
                let s = if b.is_simple() { b } else { self.temp_of(bty.peeled_refs(), b) };
                let checked = Expr::call(
                    "dz_index",
                    vec![i, s.clone().field("len"), self.location(span).addr()],
                );
                Expr::Index(Box::new(s.field("ptr")), Box::new(checked))
            }
            // A pointer to an array is indexed as the array is, through it; not the `^T` of a
            // generic body whose `T` is an array here, which is the `i`-th array (T-0787).
            Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. }
                if !steps && matches!(**inner, Ty::Array { .. }) =>
            {
                let Ty::Array { len, .. } = &**inner else { unreachable!() };
                let checked = Expr::call(
                    "dz_index",
                    vec![i, Expr::raw(format!("{len}")), self.location(span).addr()],
                );
                Expr::Index(Box::new(b.deref().field("v")), Box::new(checked))
            }
            Ty::Ptr { .. } | Ty::OwnPtr { .. } => Expr::Index(Box::new(b), Box::new(i)),
            other => {
                let what = format!("indexing {other:?}");
                self.unsupported(what)
            }
        }
    }

    fn binary(&mut self, op: BinaryOp, lhs: ExprId, rhs: ExprId, ty: &Ty) -> Expr {
        if op == BinaryOp::And {
            if let Some(whole) = self.compares_whole(lhs, rhs) {
                return whole;
            }
        }
        if matches!(op, BinaryOp::And | BinaryOp::Or) {
            let a = self.expr(lhs);
            let drops_before = self.stmt_drops.len();
            // In a list of its own from the start, so a value lent in it knows it is made on a
            // branch, and is declared above it (`held`, T-0994).
            self.out.push(Vec::new());
            let b = self.expr(rhs);
            let lifted = self.out.pop().expect("the list just pushed");
            if lifted.is_empty() {
                return Expr::binary(if op == BinaryOp::And { "&&" } else { "||" }, a, b);
            }
            // The right side lifted work: it may run only when the left side says so.
            let t = self.temp_of(&Ty::Bool, a);
            let mut then = lifted;
            then.push(Stmt::Assign { place: t.clone(), op: "=", value: b });
            // Its temporaries are made only there, so they are dropped there too, once the
            // answer is taken: at the end of the statement they are out of scope, and on the
            // path that skipped the right side they were never made (T-0452).
            let drops = self.stmt_drops.split_off(drops_before.min(self.stmt_drops.len()));
            for (place, glue) in drops.into_iter().rev() {
                then.push(Stmt::Expr(Expr::call(glue, vec![place])));
            }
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
                // `x == x` where C compares with its own operator: its answer, which Dazzle
                // warned about (DZ0923), so the C compiler has nothing to warn of (T-0622).
                // Not a float's, whose `x == x` is false for a NaN, and which C does not warn
                // about; nor a type whose `==` is a function, which may say anything.
                let itself = !matches!(peeled, Ty::Float(_)) && same_place(self.body, lhs, rhs);
                let sym_or_answer = |a: Expr, b: Expr| {
                    if itself {
                        let always = matches!(op, BinaryOp::Eq | BinaryOp::Le | BinaryOp::Ge);
                        Expr::raw(if always { "true" } else { "false" })
                    } else {
                        Expr::binary(sym, a, b)
                    }
                };
                match &peeled {
                    // Equality is the lengths first, then one `memcmp`: no three-way order,
                    // which costs a call and the comparison of lengths after it (T-0341).
                    Ty::Str | Ty::ConstStr if matches!(op, BinaryOp::Eq | BinaryOp::Ne) => {
                        let eq = Expr::call("dz_str_eq", vec![a, b]);
                        if matches!(op, BinaryOp::Eq) {
                            eq
                        } else {
                            Expr::Unary("!", Box::new(eq))
                        }
                    }
                    Ty::Str | Ty::ConstStr => {
                        let cmp = Expr::call("dz_str_cmp", vec![a, b]);
                        Expr::binary(sym, cmp, Expr::raw("0"))
                    }
                    // Two trait objects are the same when their objects are.
                    Ty::Ptr { .. } | Ty::OwnPtr { .. }
                        if self.g.trait_object(&peeled).is_some() =>
                    {
                        sym_or_answer(a.field("data"), b.field("data"))
                    }
                    Ty::Int(_)
                    | Ty::Float(_)
                    | Ty::Bool
                    | Ty::Char
                    | Ty::Ptr { .. }
                    | Ty::OwnPtr { .. }
                    | Ty::RawCStr => sym_or_answer(a, b),
                    Ty::Named { sym: s, .. } if self.g.is_enum(*s) => sym_or_answer(a, b),
                    // Two plain functions, as the C pointers they are: the same function or
                    // not (spec §5.4, T-0612). The checker refuses a `view fn` and an order.
                    Ty::Fn { view: false, .. } => sym_or_answer(a, b),
                    Ty::Optional(inner)
                        if matches!(self.body.expr(rhs).kind, ExprKind::NoneOpt)
                            || matches!(self.body.expr(lhs).kind, ExprKind::NoneOpt) =>
                    {
                        let (o, o_id) = if matches!(self.body.expr(rhs).kind, ExprKind::NoneOpt) {
                            (a, lhs)
                        } else {
                            (b, rhs)
                        };
                        // An optional the expression made, a call's result most often, is a
                        // temporary only its `has` is read of: dropped at the statement's
                        // end, as any other (spec §6.5). `Process::env("PATH") != none`
                        // leaked the variable's text.
                        let oty = self.ty(o_id).clone();
                        let o = match self.g.drop_glue(&oty) {
                            Some(_) if !matches!(oty, Ty::Ref { .. }) => self.unowned(o_id, o),
                            _ => o,
                        };
                        let (has, _) = opt_parts(o, self.g.niche(inner));
                        if op == BinaryOp::Eq {
                            Expr::Unary("!", Box::new(has))
                        } else {
                            has
                        }
                    }
                    // Two optionals of a plain value, or of text, are equal when both are
                    // empty or both hold equal values (spec §5.6, §9.4): `image.uri() ==
                    // "planks.png"` compares the text (T-0735).
                    Ty::Optional(inner)
                        if matches!(op, BinaryOp::Eq | BinaryOp::Ne)
                            && (self.plain_eq(inner)
                                || matches!(**inner, Ty::Str | Ty::ConstStr)) =>
                    {
                        let text = matches!(**inner, Ty::Str | Ty::ConstStr);
                        let b = self.coerce(b, &rt, &peeled);
                        let a = if a.is_simple() { a } else { self.temp_of(&peeled, a) };
                        let b = if b.is_simple() { b } else { self.temp_of(&peeled, b) };
                        let same_has =
                            Expr::binary("==", a.clone().field("has"), b.clone().field("has"));
                        let same_value = if text {
                            Expr::call(
                                "dz_str_eq",
                                vec![a.clone().field("value"), b.field("value")],
                            )
                        } else {
                            Expr::binary("==", a.clone().field("value"), b.field("value"))
                        };
                        let empty_or_same = Expr::binary(
                            "||",
                            Expr::Unary("!", Box::new(a.field("has"))),
                            same_value,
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
            _ => {
                let at = self.body.expr(lhs).span;
                self.arith(op, ty, a, b, at)
            }
        }
    }

    /// Arithmetic on `ty`, wrapping as Dazzle's integers do (spec §5.1).
    /// `at` is where the operation is written, which a division by zero names.
    fn arith(&mut self, op: BinaryOp, ty: &Ty, a: Expr, b: Expr, at: dz_span::Span) -> Expr {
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
                        // A literal divisor other than 0 and -1 cannot make C's operator
                        // undefined, so it is C's, which a C compiler folds as it likes.
                        let literal = match &b {
                            Expr::Raw(t) => {
                                t.trim_end_matches(['u', 'U', 'l', 'L']).parse::<i128>().ok()
                            }
                            _ => None,
                        };
                        if literal.is_some_and(|n| n != 0 && n != -1) {
                            let sym = if op == BinaryOp::Div { "/" } else { "%" };
                            return Expr::cast(c, Expr::binary(sym, a, b));
                        }
                        let where_ = self.location(at).addr();
                        Expr::call(f, vec![a, b, where_])
                    }
                    BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul
                        if i.is_signed() || int_bits(*i) < 32 =>
                    {
                        let u = wrapping_of(*i);
                        let a = wrapping_operand(u, c, a);
                        Expr::cast(c, Expr::binary(sym, a, Expr::cast(u, b)))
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
                            let u = wrapping_of(*i);
                            Expr::cast(c, Expr::binary("<<", Expr::cast(u, a), count))
                        } else {
                            Expr::cast(c, Expr::binary(">>", a, count))
                        }
                    }
                    _ => Expr::cast(c, Expr::binary(sym, a, b)),
                }
            }
            // `0.0 / 0.0` is NaN, but MSVC rejects a constant float division by zero (C2124).
            Ty::Float(f) if op == BinaryOp::Div && is_zero_literal(&b) => {
                let f = if *f == FloatTy::F32 { "dz_fdiv_f32" } else { "dz_fdiv_f64" };
                Expr::call(f, vec![a, b])
            }
            // C's `%` takes integers only: a float's is `fmod`'s remainder, the dividend's sign
            // (spec §5.1, T-0730).
            Ty::Float(f) if op == BinaryOp::Rem => {
                Expr::call(if *f == FloatTy::F32 { "fmodf" } else { "fmod" }, vec![a, b])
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
        if matches!(bty, Ty::Array { .. }) {
            self.hold_root(base, true);
        }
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
                let b = self.viewed(b, &bty);
                let s = if b.is_simple() { b } else { self.temp_of(bty.peeled_refs(), b) };
                (s.clone().field("ptr"), Some(s.field("len")))
            }
            Ty::Ptr { .. } | Ty::OwnPtr { .. } => {
                // Read twice below, where the start is not known to be zero.
                let p = if b.is_simple() { b } else { self.temp_of(&bty, b) };
                (p, None)
            }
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
            let at = self.location(self.body.expr(base).span).addr();
            self.push(Stmt::Expr(Expr::call("dz_check_range", vec![s.clone(), e.clone(), l, at])));
        }
        let c = self.g.c_ty(ty);
        let ptr_c = match ty {
            Ty::Str | Ty::ConstStr => "const uint8_t*".to_owned(),
            Ty::Slice { elem, .. } | Ty::ConstSlice(elem) => format!("{}*", self.g.c_ty(elem)),
            _ => "void*".to_owned(),
        };
        // An empty list's array, and an empty slice's pointer, may be null, and C leaves even
        // `NULL + 0` undefined (C11 6.5.6; T-0372). A start of zero adds nothing, and any
        // other adds only when it is not zero, which an optimising compiler folds back into
        // the addition, the two being equal wherever both are defined.
        let at = if matches!(&s, Expr::Raw(r) if r == "0") {
            data
        } else {
            Expr::Cond(
                Box::new(s.clone()),
                Box::new(Expr::binary("+", data.clone(), s.clone())),
                Box::new(data),
            )
        };
        let ptr = Expr::cast(ptr_c, at);
        Expr::Compound(c, vec![ptr, Expr::binary("-", e, s)])
    }

    fn cast(&mut self, v: Expr, from: &Ty, to: &Ty) -> Expr {
        // A pointer to an implementation, made a trait object (spec §7.6).
        if let Some(trait_sym) = self.g.trait_object(to) {
            if self.g.trait_object(from).is_some() {
                return v;
            }
            // A reference to one, `index_mut`'s `&mut &Named` read into a `let t`: the
            // object it refers to, not a table for `&Named` as if that were the type (T-0689).
            if let Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } = from {
                if self.g.trait_object(inner) == Some(trait_sym) {
                    return v.deref();
                }
            }
            let concrete = from.peeled().clone();
            let handle = self.g.c_ty(to);
            let thin = self.g.thin_trait(trait_sym);
            if matches!(v, Expr::Raw(ref s) if s == "NULL") {
                let words = if thin { 1 } else { 2 };
                return Expr::Compound(handle, vec![Expr::raw("NULL"); words]);
            }
            let data = match from {
                Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Ref { .. } => v,
                _ => v.addr(),
            };
            if thin {
                // The object holds its table (D-0103).
                return Expr::Compound(handle, vec![Expr::cast("void*", data)]);
            }
            let vt = self.g.vtable(trait_sym, &concrete);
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
            // Out of range saturates and NaN is 0, where C leaves it undefined (spec §11).
            (Ty::Float(_), Ty::Int(i)) => Expr::call(format!("dz_f2i_{}", i.name()), vec![v]),
            // A function to or from a data pointer (T-0094), through an integer: C leaves
            // the direct conversion out of the standard, and MSVC warns of it at `/W4`.
            (Ty::Fn { .. } | Ty::Optional(_), Ty::Ptr { .. })
            | (Ty::Ptr { .. }, Ty::Fn { .. } | Ty::Optional(_)) => {
                let c = self.g.c_ty(to);
                Expr::cast(c, Expr::cast("uintptr_t", v))
            }
            (_, Ty::Int(_) | Ty::Float(_) | Ty::Char | Ty::Bool)
            | (_, Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::RawCStr | Ty::CStr | Ty::ConstCStr) => {
                let c = self.g.c_ty(to);
                Expr::cast(c, v)
            }
            (Ty::Ref { .. }, Ty::Ref { .. }) => v,
            // Bits to a `#[flags]` enum, which is its backing integer in C (D-0175).
            (Ty::Int(_) | Ty::IntLit, t) if self.g.table.is_flags_enum(t) => {
                let c = self.g.c_ty(to);
                Expr::cast(c, v)
            }
            _ if from == to => v,
            _ => {
                let what = format!("a conversion from {from:?} to {to:?}");
                self.unsupported(what)
            }
        }
    }

    /// Whether a statement is an `if` known not to run, a log call below the build's level
    /// (spec §12.9) being one: nothing of it is written, its line neither.
    fn never_runs(&self, s: &hir::Stmt) -> bool {
        let StmtKind::Expr(e) = s.kind else { return false };
        match self.body.expr(e).kind {
            ExprKind::If { cond, else_branch: None, .. } => self.folded_cond(cond) == Some(false),
            _ => false,
        }
    }

    /// The answer of a condition made only of what is known at compile time (spec §8.3):
    /// `bool` literals and type queries, `!`, and `&&` and `||` of two such, and a comparison
    /// of two numbers so known, `T::count` and literals. `T::size` and `T::align` are the C
    /// compiler's to know, so a comparison of them is emitted, and the C compiler folds it.
    fn folded_cond(&self, e: ExprId) -> Option<bool> {
        match &self.body.expr(e).kind {
            ExprKind::Bool(b) => Some(*b),
            ExprKind::TypeQuery { ty, query } => {
                let table = self.g.table;
                match query {
                    hir::TypeQuery::IsTriviallyCopyable => Some(table.trivially_copyable(ty)),
                    hir::TypeQuery::IsRelocatable => Some(table.relocatable(ty)),
                    hir::TypeQuery::IsCopyable => Some(table.copyable(ty)),
                    hir::TypeQuery::HasDrop => Some(table.needs_drop(ty)),
                    hir::TypeQuery::CountedAcrossThreads => {
                        Some(self.g.shared_counts.counted_across_threads(table, ty))
                    }
                    _ => None,
                }
            }
            ExprKind::Unary { op: UnaryOp::Not, operand } => Some(!self.folded_cond(*operand)?),
            ExprKind::Binary { op: BinaryOp::And, lhs, rhs } => {
                Some(self.folded_cond(*lhs)? & self.folded_cond(*rhs)?)
            }
            ExprKind::Binary { op: BinaryOp::Or, lhs, rhs } => {
                Some(self.folded_cond(*lhs)? | self.folded_cond(*rhs)?)
            }
            ExprKind::Binary { op, lhs, rhs } => {
                let ordered = |a: i128, b: i128| match op {
                    BinaryOp::Eq => Some(a == b),
                    BinaryOp::Ne => Some(a != b),
                    BinaryOp::Lt => Some(a < b),
                    BinaryOp::Gt => Some(a > b),
                    BinaryOp::Le => Some(a <= b),
                    BinaryOp::Ge => Some(a >= b),
                    _ => None,
                };
                match (self.folded_number(*lhs), self.folded_number(*rhs)) {
                    (Some(a), Some(b)) => ordered(a, b),
                    _ => {
                        let (a, b) = (self.folded_cond(*lhs)?, self.folded_cond(*rhs)?);
                        match op {
                            BinaryOp::Eq => Some(a == b),
                            BinaryOp::Ne => Some(a != b),
                            _ => None,
                        }
                    }
                }
            }
            _ => None,
        }
    }

    /// A number known at compile time: a literal, arithmetic of literals, or `T::count`.
    fn folded_number(&self, e: ExprId) -> Option<i128> {
        match &self.body.expr(e).kind {
            ExprKind::TypeQuery { ty, query: hir::TypeQuery::Count } => match ty {
                Ty::Tuple(ts) => Some(ts.len() as i128),
                _ => Some(1),
            },
            _ => folded_int(self.body, e, self.g.ws.target.pointer_bits(), None),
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
            hir::TypeQuery::CountedAcrossThreads => {
                flag(self.g.shared_counts.counted_across_threads(self.g.table, t))
            }
            hir::TypeQuery::Count => match t {
                Ty::Tuple(ts) => Expr::raw(format!("{}", ts.len())),
                _ => Expr::raw("1"),
            },
            // The type as its source writes it (spec §5.5), at this instance when in a generic
            // (T-0586): a `&str` of a literal, as a string literal is.
            hir::TypeQuery::Name => {
                let name = dz_check::type_name(self.g.res, t);
                let n = self.g.string_literal(&name);
                Expr::raw(format!("dz_str_of({n}, {})", name.len()))
            }
        }
    }

    /// A struct literal. `at`, the literal's own expression, is a placement site when a field
    /// it leaves out has a default that takes its struct's placement (T-0398): those defaults
    /// are built where the site is placed.
    fn struct_lit(
        &mut self,
        sym: SymbolId,
        fields: &[Option<ExprId>],
        ty: &Ty,
        at: Option<ExprId>,
    ) -> Expr {
        let c = self.g.c_ty(ty);
        let args = match ty {
            Ty::Named { args, .. } => args.clone(),
            _ => Vec::new(),
        };
        let Some(sig) = self.g.table.struct_sig(sym) else {
            return self.unsupported("a literal of a type that is not a struct");
        };
        let names: Vec<String> = sig.fields.iter().map(field_name).collect();
        let field_tys = self.g.table.field_types(sym, &args, &sig.fields);
        let given: Vec<ExprId> = fields.iter().flatten().copied().collect();
        let mut vals = self.as_written(&given).into_iter();
        let mut parts = Vec::new();
        // A C header's struct leaves the fields a literal does not name to C, which makes
        // them zero (spec §15.2).
        let foreign = self.g.foreign_c_name(sym).is_some() || self.g.wrapped(sym).is_some();
        // Where the defaults it leaves out are built, when the literal is a placed site: once,
        // before any of them.
        let placed = at.filter(|e| self.placed(*e).is_some());
        let place = match placed {
            Some(e) => {
                let p = self.call_placement(e);
                let p = if p.is_simple() { p } else { self.temp_of(&self.g.allocator_ptr(), p) };
                Some(p.text())
            }
            None => None,
        };
        // A C++ aggregate C++ does not make by zeroing it, one with a member's initialiser
        // (`int cap = 16;`), is value-initialised by its default constructor, `T()` as C++
        // writes `T{}`, and the fields the literal names are set over that (T-0375).
        let constructs = self.g.wrapped(sym).is_some()
            && matches!(self.g.wrapped_class(sym), Some(Some(l)) if l.constructs && !l.ctor_only);
        if let Some(make) = constructs.then(|| self.g.wrapper_default(sym)).flatten() {
            let mut sets = Vec::new();
            for (i, f) in fields.iter().enumerate() {
                let Some(e) = f else { continue };
                let v = vals.next().unwrap_or(Expr::raw("0"));
                let et = self.ty(*e).clone();
                sets.push((i, self.coerce(v, &et, &field_tys[i])));
            }
            let name = self.fresh("lit");
            self.push(Stmt::Decl { ty: c, name: name.clone(), init: None });
            let at = match at {
                Some(e) => self.location(self.body.expr(e).span).addr(),
                None => Expr::raw("NULL"),
            };
            self.push(Stmt::Expr(Expr::call(make, vec![Expr::raw(name.clone()).addr(), at])));
            for (i, v) in sets {
                // A class kept on the heap is a pointer to it: the field is at its offset.
                let place = match self.g.boxed_field(sym, i) {
                    None => Expr::raw(name.clone()).field(names[i].clone()),
                    Some(Some(off)) => {
                        let fc = self.g.c_ty(&field_tys[i]);
                        let obj = Expr::cast("char*", Expr::raw(name.clone()).field("dzw_obj"));
                        let at =
                            Expr::Binary("+", Box::new(obj), Box::new(Expr::raw(off.to_string())));
                        Expr::cast(format!("{fc}*"), at).deref()
                    }
                    Some(None) => {
                        return self.unsupported(format!(
                            "a literal setting the bit-field `{}` of a C++ class kept on the \
                             heap (T-0352)",
                            names[i]
                        ));
                    }
                };
                self.push(Stmt::Assign { place, op: "=", value: v });
            }
            return Expr::raw(name);
        }
        // A C header's array member is the C array itself, which Dazzle's array struct cannot
        // initialise: it is left out of the compound literal, so C zeroes it, and its value
        // is copied in after, out of the struct's `v` (spec §15.2, T-0744).
        let mut arrays = Vec::new();
        for (i, f) in fields.iter().enumerate() {
            let v = match f {
                Some(e) => {
                    let v = vals.next().unwrap_or(Expr::raw("0"));
                    let et = self.ty(*e).clone();
                    self.coerce(v, &et, &field_tys[i])
                }
                None if foreign => continue,
                None => self.g.field_default_in(sym, &args, i, place.as_deref()),
            };
            if foreign && matches!(field_tys[i], Ty::Array { .. }) {
                // In a local of its own when it is more than a name, before the literal, so
                // it is evaluated where it is written among the others.
                let v = if v.is_simple() { v } else { self.temp_of(&field_tys[i], v) };
                arrays.push((i, v));
                continue;
            }
            parts.push(Expr::raw(format!(".{} = {}", names[i], v.text())));
        }
        if self.g.is_poly(sym) {
            let table = self.g.poly_table(sym, &args);
            parts.push(Expr::raw(format!(".dz_vt = &{table}")));
        }
        if let Some(table) = self.g.thin_table(sym) {
            parts.push(Expr::raw(format!(".dz_vt = &{table}")));
        }
        if arrays.is_empty() {
            return Expr::Compound(c, parts);
        }
        let name = self.fresh("lit");
        self.push(Stmt::Decl {
            ty: c.clone(),
            name: name.clone(),
            init: Some(Expr::Compound(c, parts)),
        });
        for (i, v) in arrays {
            let member = Expr::raw(name.clone()).field(names[i].clone());
            let size = Expr::raw(format!("sizeof {}", member.text()));
            self.push(Stmt::Expr(Expr::call("memcpy", vec![member.addr(), v.field("v"), size])));
        }
        Expr::raw(name)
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
        let tys = self.flat_tys(ids);
        let of: Vec<Option<ExprId>> = self.flat_items(ids).iter().map(item_expr).collect();
        tys.iter()
            .zip(of)
            .zip(vals)
            .map(|((t, e), v)| if v.is_simple() { v } else { self.settled(e, t, v) })
            .collect()
    }

    /// Whether `v`, the value of `e`, is an array a slice is made of, there already: the slice
    /// views it, so a temporary may hold only its address.
    fn views_in_place(&self, e: Option<ExprId>, v: &Expr) -> bool {
        e.is_some_and(|e| self.arrays_sliced.contains(&e)) && is_lvalue(v)
    }

    /// `v`, the value of `e`, evaluated into a temporary: its address, where a slice views it.
    fn settled(&mut self, e: Option<ExprId>, ty: &Ty, v: Expr) -> Expr {
        if self.views_in_place(e, &v) {
            self.pointer_temp(ty, v).deref()
        } else {
            self.temp_of(ty, v)
        }
    }

    /// `f(if wide { t.rows } else { ROW })` for a slice `f` takes: whichever array it is, where
    /// that is, when each outlives the branches. Any other is a value of its own. Only an
    /// argument may be one: the checker refuses it where a slice is kept.
    fn sliced_branch(&mut self, e: ExprId) -> Option<Expr> {
        if !self.arrays_sliced.contains(&e)
            || !self.is_control(e)
            || !self.hands_on_places(e, self.body.expr(e).span)
        {
            return None;
        }
        let ty = self.ty(e).clone();
        let c = self.g.c_ty(&ty);
        let name = self.fresh("p");
        self.push(Stmt::Decl { ty: format!("{c}*"), name: name.clone(), init: None });
        let to = Ty::Ref { mutable: false, inner: ty.into() };
        self.value_into(e, Dest::Var(name.clone(), to));
        Some(Expr::raw(name).deref())
    }

    /// Whether every value `e` may be is a place that was there before `within`, the whole
    /// expression it is part of.
    fn hands_on_places(&self, e: ExprId, within: dz_span::Span) -> bool {
        let body = self.body;
        let tail = |b: BlockId| match body.block(b).stmts.last().map(|s| &body.stmt(*s).kind) {
            Some(StmtKind::Expr(e)) => self.hands_on_places(*e, within),
            _ => false,
        };
        match &body.expr(e).kind {
            ExprKind::Block(b) => tail(*b),
            ExprKind::If { then, else_branch: Some(other), .. } => tail(*then) && tail(*other),
            ExprKind::Switch { arms, default, .. } => {
                arms.iter().map(|a| a.body).chain(*default).all(tail)
            }
            ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. } => {
                self.hands_on_places(*base, within)
            }
            ExprKind::Index { base, .. } if matches!(body.ty(*base), Ty::Array { .. }) => {
                self.hands_on_places(*base, within)
            }
            ExprKind::Local(l) => {
                let at = body.local(*l).span;
                at.start < within.start || at.start >= within.end
            }
            // One computed where it is named is held as a temporary (`held`).
            ExprKind::Const(_) | ExprKind::AssocConst { .. } => {
                storage::temporary_root(self.g.hir, self.g.table, body, e).is_none()
            }
            ExprKind::Static(_) | ExprKind::Deref(_) => true,
            _ => false,
        }
    }

    fn union_lit(
        &mut self,
        owner: SymbolId,
        index: usize,
        payload: &[Option<ExprId>],
        whole: bool,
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
        // `Event::Sound(5)` and `Event::Sound(s)` give the struct itself (T-0041).
        if let Some(carried) = v.carries {
            let value = match payload {
                [Some(e)] if whole => self.as_written(&[*e]).pop().unwrap_or(Expr::raw("0")),
                _ => self.struct_lit(carried, payload, &Ty::plain(carried), None),
            };
            return Expr::Compound(
                c,
                vec![
                    Expr::raw(format!(".tag = {index}")),
                    Expr::raw(format!(".u.v{index} = {}", value.text())),
                ],
            );
        }
        let names: Vec<String> = v.fields.iter().map(field_name).collect();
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
                        None => self.g.default_built(&ty, None),
                    };
                    // `std::replace`, and `take` through it, fill a place a reference named,
                    // which may be the base of a derived struct (T-0807). Every other
                    // `construct` makes a whole value in raw storage.
                    let replace = self.g.res.lookup(self.g.res.prelude, "replace");
                    let refills = matches!(self.body.owner, BodyOwner::Fn(f) if Some(f) == replace);
                    let store = if refills { self.g.base_store_fn(&ty) } else { None };
                    self.push(stored(store, place, v));
                    return Expr::raw("0");
                }
                "destroy" => {
                    if let Some(glue) = self.g.drop_glue(&ty) {
                        self.push(Stmt::Expr(Expr::call(glue, vec![place.addr()])));
                    }
                    return Expr::raw("0");
                }
                _ => {
                    // The value leaves the storage, which is left raw. An aggregate leaves
                    // through a function that returns it (`Gen::move_out_fn`).
                    let aggregate = matches!(
                        ty,
                        Ty::Named { .. } | Ty::Tuple(_) | Ty::Optional(_) | Ty::Array { .. }
                    );
                    let value = if aggregate {
                        Expr::call(self.g.move_out_fn(&ty), vec![place.addr()])
                    } else {
                        place
                    };
                    return self.temp_of(&ty, value);
                }
            }
        }
        // An error's message is written by a cold function of its own (T-0617).
        let outer = std::mem::replace(&mut self.in_error, name == "error");
        let vals = self.args_in_order(args);
        self.in_error = outer;
        match name {
            // A `SourceLocation` given after the message is where the panic says it
            // happened: `assert` passes its caller's (spec §9.8, §12.7).
            "panic" => {
                let mut vals = vals.into_iter();
                let msg = vals.next().unwrap_or(Expr::raw("dz_str_of(\"\", 0)"));
                let loc = match vals.next() {
                    Some(loc) => loc,
                    None => self.location(span).addr(),
                };
                Expr::call("dz_panic_str", vec![msg, loc])
            }
            "unreachable" => {
                let loc = self.location(span).addr();
                Expr::call("dz_panic_unreachable", vec![loc])
            }
            "memcpy" | "memmove" => {
                // The two places are raw pointers: a `&str` or `&[]T` given for one is the
                // view's own address, not the view (spec §5.2).
                let tys: Vec<Ty> = args.iter().map(|a| self.ty(*a).clone()).collect();
                let vals = vals
                    .into_iter()
                    .zip(tys)
                    .map(|(v, t)| match &t {
                        _ if lends_view(&t) => {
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
            // A view of C memory kept for good, its pointer checked (spec §5.3, D-0176).
            "static_slice" => {
                let (Some(&first), [p, n]) = (args.first(), vals.as_slice()) else {
                    return self.unsupported("`static_slice` without two arguments");
                };
                let (Ty::Ptr { inner: elem, .. } | Ty::OwnPtr { inner: elem, .. }) =
                    self.ty(first).clone()
                else {
                    return self.unsupported("`static_slice` of what is no pointer");
                };
                let at = self.location(span).addr();
                let checked = Expr::call("dz_static_ptr", vec![p.clone(), at]);
                let ptr = Expr::cast(format!("{}*", self.g.c_ty(&elem)), checked);
                Expr::Compound(self.g.c_ty(&Ty::ConstSlice(elem)), vec![ptr, n.clone()])
            }
            // The value is put in memory and passed through a barrier the optimiser cannot
            // see into (`DZ_BLACKBOX`), so what comes back is opaque and what went in has
            // escaped: a benchmark's work is neither folded nor deleted (spec §19 M15). Passed
            // through as it was, `tests/bench` timed an empty loop at 1 ns.
            "blackbox" => {
                let (Some(&first), Some(v)) = (args.first(), vals.into_iter().next()) else {
                    return self.unsupported("`blackbox` with no argument");
                };
                let t = self.ty(first).clone();
                let tmp = self.temp_of(&t, v);
                self.push(Stmt::Expr(Expr::call("DZ_BLACKBOX", vec![tmp.clone().addr()])));
                tmp
            }
            // The size and alignment of what a pointer points at, as it was made (`Box`,
            // D-0104): a trait object's are in its table; anything else is its own type.
            "dyn_sizeof" | "dyn_alignof" => {
                let Some(&first) = args.first() else {
                    return self.unsupported("a builtin with no argument");
                };
                let pt = self.ty(first).clone();
                let v = vals.into_iter().next().unwrap_or(Expr::raw("0"));
                let size = name == "dyn_sizeof";
                if let Some(t) = self.g.trait_object(&pt) {
                    let v = if v.is_simple() { v } else { self.temp_of(&pt, v) };
                    let table = self.g.handle_table(t, v);
                    return table.arrow(if size { "dz_size" } else { "dz_align" });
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
            // `error(…)`: the checker built its `Error`, whose message is placed as any
            // `String` is (spec §9.2, T-0617); failing with it is the `return`'s.
            "error" => vals.into_iter().next().unwrap_or(Expr::raw("0")),
            // `str::from_utf8(bytes)`: the bytes as text when they are UTF-8 (spec §5.3).
            "str_from_utf8" => {
                let Some(&first) = args.first() else {
                    return self.unsupported("`str_from_utf8` with no argument");
                };
                let given = self.ty(first).clone();
                let v = vals.into_iter().next().unwrap_or(Expr::raw("0"));
                // An array, or a reference to one, is viewed as the slice, as any argument is.
                let st = Ty::Slice { mutable: false, elem: std::rc::Rc::new(Ty::Int(IntTy::U8)) };
                let v = self.coerce_arg(Some(first), v, &given, &st);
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
            // `char::from_u32(n)`: `n` as a `char` when it is a Unicode scalar value, below
            // the surrogates or above them up to 0x10FFFF (spec §5.1, §10.6, T-0394).
            "char_from_u32" => {
                let v = vals.into_iter().next().unwrap_or(Expr::raw("0"));
                let v = if v.is_simple() { v } else { self.temp_of(&Ty::Int(IntTy::U32), v) };
                let n = v.text();
                let opt = self.g.c_ty(&Ty::Optional(std::rc::Rc::new(Ty::Char)));
                let scalar = format!("({n} < 0xD800u || ({n} >= 0xE000u && {n} <= 0x10FFFFu))");
                Expr::Compound(opt, vec![Expr::raw(scalar), Expr::cast(self.g.c_ty(&Ty::Char), v)])
            }
            // `std`'s reading of the type table (spec §13.5).
            "dz_type_row" => {
                let index = vals.into_iter().next().unwrap_or(Expr::raw("0"));
                self.g.type_row(index)
            }
            other => self.unsupported(format!("the builtin `{other}`")),
        }
    }

    // --- calls -------------------------------------------------------------------------------

    /// The native a profiled build calls for `native`, one that may wait (T-0515): it does the
    /// same, and says how long it waited and for what, which is told here by whose lock it is.
    /// `std` is as it is in any other build, so the other's C has nothing of this in it.
    fn timed_wait(&mut self, native: String) -> String {
        if self.g.profile.is_none() {
            return native;
        }
        let timed = match native.as_str() {
            "dz_native_signal_wait" => "profile_signal_wait",
            "dz_native_mutex_lock" => {
                let of = match &self.body.owner {
                    BodyOwner::Fn(s) | BodyOwner::Method { owner: s, .. } => {
                        self.g.res.symbol(*s).name.as_str()
                    }
                    _ => "",
                };
                match of {
                    "Once" => "profile_lock_once",
                    "channel_lock" => "profile_lock_channel",
                    "SharedArena" => "profile_lock_region",
                    _ => "profile_lock_mutex",
                }
            }
            _ => return native,
        };
        self.g.natives.insert(timed.to_owned());
        format!("dz_native_{timed}")
    }

    fn call(&mut self, e: ExprId, callee: &hir::Callee, args: &[ExprId], ty: &Ty) -> Expr {
        use hir::Callee as C;
        // Only this call's argument types, not those of a call among its arguments.
        let want_arg_tys = std::mem::take(&mut self.want_arg_tys);
        // Likewise what an `or` on this call asks of it (`or_expr`).
        let out_req = self.out_req.take();
        if let Some(v) = self.wrapped_call(e, callee, args, ty) {
            return self.static_text(callee, v);
        }
        let (fname, recv, callee_body): (Option<String>, Option<ExprId>, Option<crate::BodyRef>) =
            match callee {
                C::Fn { sym, type_args } => {
                    let f = self.g.fn_name(*sym, type_args);
                    let b = self.g.fn_body(*sym, type_args);
                    (f.map(|f| self.timed_wait(f)), None, b)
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
                    // `k.name()`: an enum's `Enum`, made per enum (D-0130).
                    if is_trait
                        && self.g.table.is_dazzle_enum(&recv_ty)
                        && self.g.table.prelude_names_of(*owner) == Some("Enum")
                    {
                        let Some(f) = self.g.enum_fn(&recv_ty, name, ty) else {
                            return self.unsupported(format!("`Enum::{name}`"));
                        };
                        let r = self.expr(*recv);
                        let r = if matches!(self.ty(*recv), Ty::Ref { .. } | Ty::Ptr { .. }) {
                            r.deref()
                        } else {
                            r
                        };
                        return Expr::call(f, vec![r]);
                    }
                    // `f.has(.A)`: a `#[flags]` enum's `Flags`, made per enum (D-0175). The
                    // two that change `f` take it by address.
                    if is_trait
                        && self.g.table.is_flags_enum(&recv_ty)
                        && self.g.table.prelude_names_of(*owner) == Some("Flags")
                    {
                        let Some(f) = self.g.flags_fn(&recv_ty, name) else {
                            return self.unsupported(format!("`Flags::{name}`"));
                        };
                        let by_ref = matches!(self.ty(*recv), Ty::Ref { .. } | Ty::Ptr { .. });
                        let r = self.expr(*recv);
                        let r = match (name.as_str(), by_ref) {
                            ("has", true) => r.deref(),
                            ("has", false) => r,
                            (_, true) => r,
                            (_, false) => r.addr(),
                        };
                        let mut vals = vec![r];
                        vals.extend(self.args_in_order(args));
                        return Expr::call(f, vals);
                    }
                    if is_trait && matches!(recv_ty, Ty::Int(_) | Ty::Float(_)) {
                        // `std`'s number traits and the operators on a number (spec §14.4).
                        // A method neither handles (`format`) is called as any other is,
                        // which lowers the receiver and arguments again: what lowering them
                        // here emitted is taken back first, or a receiver that is a block,
                        // `unsafe { (value as ^f32)^ }.format(f)`, ran twice.
                        let mark = (
                            self.out.last().map_or(0, Vec::len),
                            self.stmt_drops.len(),
                            self.lifted.len(),
                        );
                        let r = self.expr(*recv);
                        let r =
                            if matches!(self.ty(*recv), Ty::Ref { .. }) { r.deref() } else { r };
                        let mut operands = vec![r];
                        operands.extend(self.args_in_order(args));
                        // `2.0 * v`: an operator whose right operand is no number is the
                        // number's implementation for that type, `impl Mul<Vec2> for f32`,
                        // called as any other is (spec §11.2, T-0753).
                        let numbers = !args.first().is_some_and(|a| {
                            !matches!(self.ty(*a).peeled(), Ty::Int(_) | Ty::Float(_))
                        });
                        if let Some(op) = operator_method(name).filter(|_| numbers) {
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
                                    _ => {
                                        let at = self.body.expr(e).span;
                                        self.arith(op, &recv_ty, a, b, at)
                                    }
                                };
                            }
                        }
                        if let Some(c) = self.g.num_call(name, &recv_ty, operands) {
                            return c;
                        }
                        if let Some(out) = self.out.last_mut() {
                            out.truncate(mark.0);
                        }
                        self.stmt_drops.truncate(mark.1);
                        self.lifted.truncate(mark.2);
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
                            let f =
                                self.g.member_name(*owner, &oargs, &member, &names::method(name));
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
                        let f =
                            self.g.member_name(*owner, type_args, &member, &names::method(name));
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
                    let Some(f) = self.g.enum_fn(self_ty, name, ty) else {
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
                    let f = self.g.member_name(owner, &oargs, &member, &names::method(name));
                    let b = self.g.member_body(owner, &oargs, &member);
                    (f, Some(*recv), b)
                }
                C::Value(f) => {
                    let f = *f;
                    let fv = self.expr(f);
                    let vals = self.args_in_order(args);
                    // Each argument as the function type's parameter: a variadic function
                    // as a value takes its slice, which `[5, 6]` becomes (spec §8.7).
                    let vals = match self.ty(f).peeled().clone() {
                        Ty::Fn { params, .. }
                            if params.len() == vals.len() && args.len() == vals.len() =>
                        {
                            let mut out = Vec::with_capacity(vals.len());
                            for ((v, a), p) in vals.into_iter().zip(args).zip(params.iter()) {
                                let at = self.ty(*a).clone();
                                out.push(self.coerce(v, &at, p));
                            }
                            out
                        }
                        _ => vals,
                    };
                    let mut vals = vals;
                    let fty = self.ty(f).peeled().clone();
                    if let Ty::Fn { ret, .. } = &fty {
                        if self.g.passes_result(ret) {
                            vals.push(self.call_placement(e));
                        }
                    }
                    if let Ty::Fn { params, ret, view: true, .. } = &fty {
                        return self.call_view_fn(fv, params, ret, vals);
                    }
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
            let by_ref = callee_body.as_deref().map(self_behind_pointer);
            let rv = match by_ref {
                // A method called through a pointer is given the pointer (spec §5.2). A `^T`
                // is `T const*` to C, and `self` a plain pointer: `p^.format(…)`.
                Some(true) if matches!(self.ty(r), Ty::Ptr { .. } | Ty::OwnPtr { .. }) => {
                    let v = self.expr(r);
                    let rt = self.ty(r).clone();
                    let want = Ty::Ref { mutable: true, inner: rt.peeled().clone().into() };
                    self.as_reference(v, &rt, &want)
                }
                Some(true) if self.through_read_only(r) => {
                    let v = self.pointer_to(r);
                    let pt = self.ty(r).peeled().clone();
                    let c = format!("{}*", self.g.c_ty(&pt));
                    Expr::Cast(c, Box::new(v))
                }
                Some(true) => self.pointer_to(r),
                _ => {
                    let rt = self.ty(r).clone();
                    let v = self.expr(r);
                    if is_view(rt.peeled_refs()) {
                        self.viewed(v, &rt)
                    } else if matches!(rt, Ty::Ref { .. }) {
                        v.deref()
                    } else {
                        v
                    }
                }
            };
            vals.push(rv);
        }
        // The defaults it leaves out, and whether any calls something: what is given is then
        // complete before it (spec §7.2).
        let trait_defaults = self.trait_defaults(callee);
        let defaults_call = callee_body.as_ref().is_some_and(|b| {
            let given = self.flat_items(args).len();
            let first = usize::from(recv.is_some()) + usize::from(takes_self_ctor(b));
            (given..b.params.len().saturating_sub(first)).any(|i| {
                let of = |b: &Body| b.param_defaults.get(i).copied().flatten();
                match (of(b), &trait_defaults) {
                    (Some(d), _) => default_calls(b, d),
                    (None, Some((tb, _))) => of(tb).is_some_and(|d| default_calls(tb, d)),
                    (None, None) => false,
                }
            })
        });
        if (!args.is_empty() || defaults_call) && !vals.is_empty() {
            let r = vals.pop().unwrap();
            let r = if r.is_simple() {
                r
            } else {
                // The receiver is evaluated before the arguments.
                let rt = self.ty(recv.unwrap()).clone();
                let by_ref = callee_body.as_deref().is_some_and(self_behind_pointer);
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
        let outer = self.call_defaults.replace(CallDefaults {
            callee: callee_body.clone().map(|b| (b, fname.clone())),
            from_trait: trait_defaults.clone(),
        });
        let given = self.args_before(args, defaults_call);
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
        let given_tys = self.flat_tys(args);
        let given_ids: Vec<_> = self.flat_items(args).iter().map(item_expr).collect();
        let given_n = given.len();
        for (i, v) in given.into_iter().enumerate() {
            let v = match (param_tys.get(i), given_tys.get(i)) {
                (Some(pt), Some(at)) => {
                    self.coerce_arg(given_ids.get(i).copied().flatten(), v, at, pt)
                }
                _ => v,
            };
            vals.push(v);
        }
        // Arguments left out take the callee's defaults, written here (spec §7.2).
        if let Some(b) = &callee_body {
            let first = usize::from(recv.is_some()) + usize::from(takes_self_ctor(b));
            let wanted = b.params.len().saturating_sub(first);
            let mut defaults = Vec::new();
            for i in given_n..wanted {
                let own = b.param_defaults.get(i).copied().flatten();
                let v = match (own, &trait_defaults) {
                    (Some(d), _) => self.default_arg(b, d, &format!("{fname}__default{i}")),
                    (None, Some((tb, tname))) => {
                        match tb.param_defaults.get(i).copied().flatten() {
                            Some(d) => self.default_arg(tb, d, &format!("{tname}__default{i}")),
                            None => self.unsupported("a call missing an argument"),
                        }
                    }
                    (None, None) => self.unsupported("a call missing an argument"),
                };
                let ty = param_tys.get(i).cloned().unwrap_or(Ty::Error);
                defaults.push((v, ty));
            }
            vals.extend(self.defaults_in_order(defaults));
        }
        // A variadic C function of `printf`'s kind takes its text after a `"%s"` format, so
        // a `%` in the text is printed rather than read (spec §15.2, T-0008).
        if let C::Fn { sym, .. } = callee {
            // An imported parameter's own C spelling, where Dazzle's pointer is another C
            // type: `char *` for a `^mut i8` (spec §15.2).
            if let Some(ItemSig::Fn(sig)) = self.g.table.get(*sym) {
                // A slice the recipe's `spans` made of a pointer and its length is passed
                // as the two again: its `ptr` where the pointer was, and its `len`, cast to
                // the length's type, where C wants that (spec §15.1, T-0378).
                let mut lengths = Vec::new();
                for (i, (v, p)) in vals.iter_mut().zip(&sig.params).enumerate() {
                    if let Some((at, len_ty)) = &p.span_len {
                        // An array given for it is made a slice first, as for any slice.
                        let value = match given_tys.get(i) {
                            Some(given) => self.coerce(v.clone(), given, &p.ty),
                            None => v.clone(),
                        };
                        let slice =
                            if value.is_simple() { value } else { self.temp_of(&p.ty, value) };
                        let c = self.g.c_ty(len_ty);
                        lengths.push((*at, Expr::Cast(c, Box::new(slice.clone().field("len")))));
                        *v = slice.field("ptr");
                    }
                    if let Some(c) = &p.c_cast {
                        if !c.contains("::") {
                            *v = Expr::Cast(c.clone(), Box::new(v.clone()));
                        }
                    }
                }
                lengths.sort_by_key(|(at, _)| *at);
                for (at, len) in lengths {
                    vals.insert(at.min(vals.len()), len);
                }
            }
            if self.g.table.printf_fns.contains(sym) && !vals.is_empty() {
                vals.insert(vals.len() - 1, Expr::raw("\"%s\""));
            }
        }
        if want_arg_tys {
            self.call_arg_tys = callee_body.as_ref().map(|b| self.param_c_tys(b));
        }
        // A function that takes a result placement is passed where this call's value goes,
        // after every argument it writes (spec §14.6, T-0117 stage 2).
        if callee_body.as_ref().is_some_and(|b| self.g.takes_result(&b.owner)) {
            let p = self.call_placement(e);
            vals.push(p);
        }
        // Under an `or`, a body in its out form is called so, writing its value and its error
        // where the `or` said: a `bool`, not the result struct; a large value is written where
        // the `let` declares it ([`out_kind`]).
        let kind = self.g.out_form(&fname);
        if let Some(req) = out_req.filter(|r| kind == Some(r.kind())) {
            for slot in req.value.into_iter().chain(req.error) {
                let p = match slot {
                    OutSlot::Ptr(p) => p,
                    OutSlot::Decl(ty, name) => {
                        self.push(Stmt::Decl { ty, name: name.clone(), init: None });
                        Expr::raw(name).addr()
                    }
                };
                vals.push(p);
            }
            self.out_used = true;
            return Expr::call(format!("{fname}{OUT_SUFFIX}"), vals);
        }
        let call = self.static_text(callee, Expr::call(fname, vals));
        // `xs[i]` on a container is its `index`, which lends `&T`; the checker types the
        // call as the `T` it reads (spec §7.7).
        let lends = callee_body
            .as_ref()
            .is_some_and(|b| matches!(b.ret, Ty::Ref { .. }) && !lends_view(&b.ret));
        if lends
            && !matches!(ty, Ty::Ref { .. })
            && self.g.trait_object(&callee_body.as_ref().unwrap().ret).is_none()
        {
            return call.deref();
        }
        call
    }

    /// A header's function the recipe's `static_text` names returns C's `char *`, and
    /// Dazzle's `const &str` is it measured, once, here (spec §15.1, T-0421). No header's
    /// function returns a `dz_str` of its own, so its result typed `const &str` is one.
    fn static_text(&mut self, callee: &hir::Callee, call: Expr) -> Expr {
        let hir::Callee::Fn { sym, .. } = callee else { return call };
        if self.g.ws.module(self.g.res.symbol(*sym).module).foreign.is_none() {
            return call;
        }
        match self.g.table.get(*sym) {
            Some(ItemSig::Fn(sig)) if sig.ret == Ty::ConstStr => {
                Expr::call("dz_cstr_as_str", vec![Expr::cast("const char*", call)])
            }
            // A `char *` result is Dazzle's `^mut i8`, which C spells `int8_t *`, a pointer
            // to another type: cast as a parameter is (spec §15.2).
            Some(ItemSig::Fn(sig)) if sig.ret_cast => {
                let ret = sig.ret.clone();
                Expr::Cast(self.g.c_ty(&ret), Box::new(call))
            }
            _ => call,
        }
    }

    /// A call of what a C++ header declares, through the wrapper `dz` writes over it
    /// (T-0352, `wrap.rs`): the receiver, a class by value and a class result go by pointer,
    /// everything else as C passes it, and the defaults a call leaves out are the wrapper's.
    /// `None` for any other call.
    /// The overload of C++ class `owner`'s member `name` the call `e` reached, and its
    /// wrapper's target. The checker keys overloads `name`, `name#1`, … in the order the
    /// class declares them (spec §15.3), and the wrapper counts them the same way.
    fn wrapped_overload(
        &self,
        e: ExprId,
        owner: SymbolId,
        name: &str,
    ) -> Option<(dz_check::FnSig, Option<crate::wrap::Target>)> {
        self.g.wrapped(owner)?;
        let s = self.g.table.struct_sig(owner)?;
        let key = match (self.body.method_key(e), s.overloads.get(name)) {
            (Some(k), _) => k.to_owned(),
            (None, Some(keys)) if keys.len() == 1 => keys[0].clone(),
            _ => name.to_owned(),
        };
        let sig = s.methods.get(&key)?.clone();
        let nth = key.split_once('#').map_or(0, |(_, n)| n.parse().unwrap_or(0));
        Some((sig, self.g.wrapped_method(owner, Some(name), nth)))
    }

    fn wrapped_call(
        &mut self,
        e: ExprId,
        callee: &hir::Callee,
        args: &[ExprId],
        ty: &Ty,
    ) -> Option<Expr> {
        use crate::wrap::Target;
        use hir::Callee as C;
        let (owner, sig, target, recv) = match callee {
            // `Buffer::make(8)`: a C++ class's `static` member function (spec §15.2).
            C::Assoc { owner, name, .. } => {
                let (sig, target) = self.wrapped_overload(e, *owner, name)?;
                (*owner, sig, target, None)
            }
            // `a + b` on a C++ class: the operator trait's implementation the checker made
            // from its `operator+`, which has no body, only the operator's wrapper (T-0358).
            C::Method { recv, owner, name, .. }
                if self.g.res.symbol(*owner).kind == SymbolKind::Trait =>
            {
                let recv_ty = self.ty(*recv).peeled().clone();
                let class = recv_ty.named()?;
                let (_, i) = self.g.wrapped(class)?;
                let arg = args.first().map(|a| self.ty(*a).clone());
                let (imp, _) =
                    self.g.table.resolve_impl(*owner, &recv_ty, name, arg.as_ref(), Some(ty))?;
                let imp = &self.g.table.impls()[imp];
                let k = imp.foreign?;
                let sig = imp.methods.get(name)?.clone();
                (class, sig, Some(Target::Method(i, k)), Some(*recv))
            }
            C::Fn { sym, .. } => {
                let (_, i) = self.g.wrapped(*sym)?;
                let Some(ItemSig::Fn(sig)) = self.g.table.get(*sym) else { return None };
                (*sym, sig.clone(), Some(Target::Fn(i)), None)
            }
            C::Method { recv, owner, name, .. } => {
                let (sig, target) = self.wrapped_overload(e, *owner, name)?;
                (*owner, sig, target, Some(*recv))
            }
            C::Ctor { owner, index } => {
                self.g.wrapped(*owner)?;
                let sig = self.g.table.struct_sig(*owner)?.ctors.get(*index)?.clone();
                (*owner, sig, self.g.wrapped_method(*owner, None, *index), None)
            }
            _ => return None,
        };
        let ctor = matches!(callee, C::Ctor { .. });
        let wrapper = target.and_then(|t| self.g.wrapper_of(owner, t, args.len()));
        let Some(fname) = wrapper else {
            let what = format!("a call of {}", self.g.res.symbol(owner).name);
            return Some(self.unsupported(format!(
                "{what}, whose C++ declaration has a type no wrapper passes yet (T-0352)"
            )));
        };
        let mut params: Vec<String> = Vec::new();
        let mut vals: Vec<Expr> = Vec::new();
        // A class result is built where the C says, a temporary of the call's own.
        let made = ctor || self.g.is_class_value(&sig.ret);
        let out = if made {
            let c = self.g.c_ty(ty);
            let name = self.fresh("made");
            self.push(Stmt::Decl { ty: c, name: name.clone(), init: None });
            params.push("void*".into());
            vals.push(Expr::raw(name.clone()).addr());
            Some(Expr::raw(name))
        } else {
            None
        };
        if let Some(r) = recv {
            let p = match self.ty(r) {
                Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. } => self.expr(r),
                _ => self.pointer_to(r),
            };
            let p = if p.is_simple() {
                p
            } else {
                let rt = self.ty(r).peeled().clone();
                let c = format!("{}*", self.g.c_ty(&rt));
                let name = self.fresh("recv");
                self.push(Stmt::Decl { ty: c, name: name.clone(), init: Some(p) });
                Expr::raw(name)
            };
            params.push("const void*".into());
            vals.push(p);
        }
        let given = self.args_in_order(args);
        for ((v, a), p) in given.into_iter().zip(args).zip(&sig.params) {
            let at = self.ty(*a).clone();
            let v = self.coerce_arg(Some(*a), v, &at, &p.ty);
            if self.g.is_class_value(&p.ty) {
                // Its bytes, which the wrapper moves into the call and then destroys.
                let t = self.temp_of(&p.ty, v);
                params.push("void*".into());
                vals.push(t.addr());
            } else {
                params.push(self.g.c_ty(&p.ty));
                vals.push(v);
            }
        }
        // Where the call is, for the panic an exception reaching the wrapper becomes (D-0149).
        params.push("const void*".into());
        vals.push(self.location(self.body.expr(e).span).addr());
        let ret = if made {
            "void".to_owned()
        } else if sig.ret == Ty::ConstStr {
            // A recipe's `static_text`: the wrapper returns C++'s `const char*`, which
            // `static_text` measures, as a C function's is (T-0746).
            "const char*".to_owned()
        } else {
            self.g.c_ty(&sig.ret)
        };
        self.g.declare_wrapper(&fname, &ret, &params);
        let call = Expr::call(fname, vals);
        Some(match out {
            Some(made) => {
                self.push(Stmt::Expr(call));
                made
            }
            None => call,
        })
    }

    /// In a debug build, a guard per tie the function's clause promises not to kill (spec
    /// §6.7, T-0116): for each `&mut` input whose type ties a pointer field, the field's value
    /// is remembered on entry, and on every way out a different one traps, naming the
    /// function and the tie. With `check_trusted`, the blocks the elements own are remembered
    /// too, unless the clause kills `[*]`. The checks are entries of the outermost scope, so
    /// they run last on every way out, as the C++ output's `TieGuard`s are destroyed.
    fn tie_guards(&mut self) {
        let root = self.g.ws.module(self.g.ws.root);
        if root.build.optimize != dz_project::Optimize::Debug {
            return;
        }
        let check_trusted = root.build.check_trusted;
        let body = self.body;
        let (sig, name) = match &body.owner {
            BodyOwner::Method { owner, name } => {
                let Some(sig) = self.g.table.methods_sig(*owner).and_then(|s| s.methods.get(name))
                else {
                    return;
                };
                (sig.clone(), format!("{}::{name}", self.g.res.symbol(*owner).name))
            }
            BodyOwner::Fn(sym) => {
                let Some(ItemSig::Fn(sig)) = self.g.table.get(*sym) else { return };
                (sig.clone(), self.g.res.symbol(*sym).name.clone())
            }
            _ => return,
        };
        if sig.kills_unknown {
            return;
        }
        let mut inputs: Vec<(String, String, SymbolId)> = Vec::new();
        for p in &body.params {
            let local = body.local(*p);
            let (writable, pointee) = match &local.ty {
                Ty::Named { .. } if local.name == "self" => {
                    (sig.takes_self == Some(true), local.ty.clone())
                }
                Ty::Ref { mutable, inner } => (*mutable, (**inner).clone()),
                _ => continue,
            };
            let Ty::Named { sym, .. } = pointee else { continue };
            if writable {
                inputs.push((local.name.clone(), self.names[p.index()].clone(), sym));
            }
        }
        for (param, c, sym) in inputs {
            let table = self.g.table;
            let Some(s) = table.struct_sig(sym) else { continue };
            let arrays: Vec<(String, String)> = s
                .fields
                .iter()
                .filter(|f| matches!(f.ty, Ty::Ptr { .. } | Ty::OwnPtr { .. }))
                .filter_map(|f| f.tie.clone().map(|t| (t, field_name(f))))
                .collect();
            for (tie, field) in &arrays {
                let killed = sig.kills.iter().any(|path| {
                    path.root.name == param
                        && match path.steps.first() {
                            None => true,
                            Some(dz_ast::TieStep::Tie(t)) => t.name == *tie,
                            Some(dz_ast::TieStep::Field(f)) => names::field(&f.name) == *field,
                            Some(dz_ast::TieStep::Elements(_)) => false,
                            // One type's part, which may be any of them: not checked here.
                            Some(dz_ast::TieStep::Keyed(..)) => true,
                        }
                });
                if killed {
                    continue;
                }
                let was = self.fresh("tie");
                let at = format!("(const void*){c}->{field}");
                self.push(Stmt::Decl {
                    ty: "const void*".into(),
                    name: was.clone(),
                    init: Some(Expr::raw(at.clone())),
                });
                self.guard(format!("{at} != {was}"), &name, &format!("{param}@{tie}"));
            }
            // `[*]`: the blocks the elements own, found by walking the tracker's live blocks
            // from the input, must all still be the same allocations when the function ends.
            // The container's own arrays are its pointer ties', so they are left out.
            let elements_killed = sig.kills.iter().any(|path| {
                path.root.name == param
                    && matches!(path.steps.first(), None | Some(dz_ast::TieStep::Elements(_)))
            });
            let arrays: Vec<String> = s
                .fields
                .iter()
                .filter(|f| f.tie.is_some() && matches!(f.ty, Ty::Ptr { .. } | Ty::OwnPtr { .. }))
                .map(field_name)
                .collect();
            if !check_trusted || elements_killed || arrays.is_empty() {
                continue;
            }
            let prelude = self.g.ws.prelude;
            let (Some(snap), Some(kept)) = (
                self.g.res.lookup(prelude, "trusted_elements"),
                self.g.res.lookup(prelude, "trusted_elements_kept"),
            ) else {
                continue;
            };
            let (Some(snap), Some(kept)) = (self.g.fn_name(snap, &[]), self.g.fn_name(kept, &[]))
            else {
                continue;
            };
            let skip = self.fresh("skip");
            let list: Vec<String> = arrays.iter().map(|f| format!("(size_t){c}->{f}")).collect();
            self.push(Stmt::Decl {
                ty: "size_t".into(),
                name: format!("{skip}[]"),
                init: Some(Expr::raw(format!("{{ {} }}", list.join(", ")))),
            });
            let handle = self.fresh("elems");
            self.push(Stmt::Decl {
                ty: "size_t".into(),
                name: handle.clone(),
                init: Some(Expr::raw(format!(
                    "{snap}((size_t){c}, sizeof *{c}, {skip}, {})",
                    arrays.len()
                ))),
            });
            self.guard(format!("!{kept}({handle})"), &name, &format!("{param}[*]"));
        }
    }

    /// A trap if `killed`, run on every way out of the function, after what it declared is dropped.
    fn guard(&mut self, killed: String, function: &str, tie: &str) {
        let trap = Expr::call(
            "dz_tie_killed".to_owned(),
            vec![Expr::raw(format!("\"{function}\"")), Expr::raw(format!("\"{tie}\""))],
        );
        let k = self.defers.len();
        self.defers.push(vec![Stmt::If {
            cond: Expr::raw(killed),
            then: vec![Stmt::Expr(trap)],
            els: Vec::new(),
        }]);
        if let Some(sc) = self.scopes.first_mut() {
            sc.drops.insert(0, (Expr::raw("0"), format!("{DEFER}{k}")));
        }
    }

    /// The opening `field = value` statements of the constructor being lowered, as the C++
    /// output picks them (`ctor_opening_inits`): each field's index and the assignment's
    /// target. Those build their fields, whose defaults then never run (T-0263). Only where a
    /// default would run code the program can see; in declaration order; and a value with
    /// effects never runs ahead of a later field's default that has them.
    fn ctor_opening(&self, value_ty: &Ty) -> Vec<(usize, ExprId)> {
        let body = self.body;
        let Ty::Named { sym, args } = value_ty else { return Vec::new() };
        let Some(s) = self.g.table.struct_sig(*sym) else { return Vec::new() };
        let tys = self.g.table.field_types(*sym, args, &s.fields);
        let is_self = |e: ExprId| match body.expr(e).kind {
            ExprKind::Local(l) => body.local(l).name == "self",
            ExprKind::Deref(inner) => {
                matches!(body.expr(inner).kind, ExprKind::Local(l) if body.local(l).name == "self")
            }
            _ => false,
        };
        let mut picked: Vec<(usize, ExprId, ExprId)> = Vec::new();
        for st in &body.block(body.root).stmts {
            let StmtKind::Assign { target, op: AssignOp::Assign, value, bind: false } =
                body.stmt(*st).kind
            else {
                break;
            };
            let ExprKind::Field { base, index } = body.expr(target).kind else { break };
            if !is_self(base)
                || index < s.inherited
                || picked.last().is_some_and(|p| p.0 >= index)
                || !self.liftable(value, true)
            {
                break;
            }
            picked.push((index, target, value));
        }
        let effects = |e: ExprId| matches!(body.expr(e).kind, ExprKind::Call { .. });
        loop {
            let lifted: Vec<usize> = picked.iter().map(|p| p.0).collect();
            let early = picked.iter().position(|&(i, _, v)| {
                effects(v)
                    && (i + 1..tys.len()).any(|j| {
                        !lifted.contains(&j)
                            && self.g.default_is_seen(
                                s.fields[j].declared_in.unwrap_or(*sym),
                                j,
                                &tys[j],
                            )
                    })
            });
            match early {
                Some(p) => picked.truncate(p),
                None => break,
            }
        }
        let Some(last) = picked.iter().rposition(|&(i, _, _)| {
            self.g.default_is_seen(s.fields[i].declared_in.unwrap_or(*sym), i, &tys[i])
        }) else {
            return Vec::new();
        };
        picked.truncate(last + 1);
        picked.into_iter().map(|(i, t, _)| (i, t)).collect()
    }

    /// Whether a constructor's opening assignment may build its field from `e`: a literal,
    /// a parameter, or a call of those.
    fn liftable(&self, e: ExprId, top: bool) -> bool {
        let body = self.body;
        let param = |l: LocalId| body.params.contains(&l) && body.local(l).name != "self";
        match &body.expr(e).kind {
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Char(_)
            | ExprKind::Str(_) => true,
            ExprKind::Local(l) => param(*l) && !self.g.table.needs_drop(&body.local(*l).ty),
            ExprKind::Move(inner) => match body.expr(*inner).kind {
                ExprKind::Local(l) if param(l) => {
                    top || !self.g.table.needs_drop(&body.local(l).ty)
                }
                _ => false,
            },
            ExprKind::Call { callee: hir::Callee::Ctor { .. } | hir::Callee::Fn { .. }, args } => {
                args.iter().all(|a| self.liftable(*a, false))
            }
            _ => false,
        }
    }

    /// Leaves `place`, a `ty` (`c` in C) moved from, reset (spec §6.4, D-0116): all zero, or
    /// its type's reset where a default is a constant or it carries a table.
    fn reset(&mut self, place: Expr, ty: &Ty, c: &str) {
        let s = match self.g.reset_fn(ty) {
            Some(f) => Expr::call(f, vec![place.addr()]),
            None => Expr::call(
                "memset",
                vec![place.addr(), Expr::raw("0"), Expr::raw(format!("sizeof({c})"))],
            ),
        };
        self.push(Stmt::Expr(s));
    }

    /// The C type of each parameter of `b`, as `function` writes its prototype.
    fn param_c_tys(&mut self, b: &Body) -> Vec<String> {
        let is_ctor = matches!(b.owner, BodyOwner::Ctor { .. });
        let self_behind = self_behind_pointer(b);
        let mut out = Vec::new();
        for (i, &p) in b.params.iter().enumerate() {
            let local = b.local(p);
            if is_ctor && local.name == "self" {
                continue;
            }
            let c = self.g.c_ty(&local.ty);
            if self_behind && i == 0 && !matches!(local.ty, Ty::Ref { .. }) {
                out.push(format!("{c}*"));
            } else {
                out.push(c);
            }
        }
        out
    }

    /// `f`, whose body `b` takes a pack as one tuple, as a function taking the pack's
    /// elements one by one, `flat` being every parameter that function takes (spec §8.7).
    fn flat_wrapper(&mut self, f: &str, b: &Body, flat: &[Ty], ret: &Ty) -> Expr {
        let name = format!("{f}__flat");
        if !self.g.helpers.insert(name.clone()) {
            return Expr::raw(name);
        }
        let flat_c: Vec<String> = flat.iter().map(|t| self.g.c_ty(t)).collect();
        let ret_c = self.g.c_ty(ret);
        let params: Vec<String> =
            flat_c.iter().enumerate().map(|(i, c)| format!("{c} p{i}")).collect();
        let pack_at = b.params.iter().position(|p| Some(*p) == b.pack_param).unwrap_or(0);
        let elems = flat.len() + 1 - b.params.len().min(flat.len() + 1);
        let mut passed = Vec::new();
        let mut next = 0;
        for (i, &p) in b.params.iter().enumerate() {
            if i == pack_at {
                let tc = self.g.c_ty(&b.local(p).ty);
                let parts: Vec<String> = (next..next + elems).map(|k| format!("p{k}")).collect();
                let parts = if parts.is_empty() { "0".to_owned() } else { parts.join(", ") };
                passed.push(format!("({tc}){{{parts}}}"));
                next += elems;
            } else {
                passed.push(format!("p{next}"));
                next += 1;
            }
        }
        let mut params = params;
        let passes = self.g.passes_result(ret);
        if passes {
            let a = self.g.allocator_ptr();
            params.push(format!("{} {RESULT_PLACEMENT}", self.g.c_ty(&a)));
        }
        if self.g.named_takes_result(f) {
            passed.push(if passes {
                RESULT_PLACEMENT.to_owned()
            } else {
                self.g.heap_placement_text()
            });
        }
        let params = if params.is_empty() { "void".to_owned() } else { params.join(", ") };
        let call = format!("{f}({})", passed.join(", "));
        let body = if ret_c == "void" { format!("{call};") } else { format!("return {call};") };
        let body = if passes && !self.g.named_takes_result(f) {
            format!("(void){RESULT_PLACEMENT};\n    {body}")
        } else {
            body
        };
        let _ = writeln!(self.g.helper_protos, "static {ret_c} {name}({params});");
        let _ =
            write!(self.g.helper_defs, "static {ret_c} {name}({params}) {{\n    {body}\n}}\n\n");
        Expr::raw(name)
    }

    /// `parallel { … }` (spec §22.3, D-0118). Every argument of every call is evaluated
    /// here, in order, into the call's argument struct; then each call is a job, a thunk in
    /// `dz_glue.c` that makes the call from its struct, and the runtime runs the first on
    /// this thread and the others on its workers, returning once all have. What the
    /// arguments made is dropped after that, as the statement ends.
    ///
    /// A call with a result writes it, by value, into the local `results` names, declared
    /// here and dropped with this scope unless the `let` after the block moves it out
    /// (T-0267). A body in an out form is called through its by-value wrapper, so a fallible
    /// call's local holds its whole result, and the `or` that reads it there sees no call.
    fn parallel(&mut self, calls: &[ExprId], results: &[Option<LocalId>]) {
        let mut jobs = Vec::new();
        for (i, &c) in calls.iter().enumerate() {
            if !matches!(self.body.expr(c).kind, ExprKind::Call { .. }) {
                continue;
            }
            // Through a function value, a system of §22.12's list (T-0546).
            if let ExprKind::Call { callee: hir::Callee::Value(f), args } = &self.body.expr(c).kind
            {
                let (f, args) = (*f, args.clone());
                let result = results.get(i).copied().flatten();
                if let Some(job) = self.parallel_value_job(c, f, &args, result) {
                    jobs.push(job);
                }
                continue;
            }
            self.want_arg_tys = true;
            self.call_arg_tys = None;
            let call = self.expr(c);
            self.want_arg_tys = false;
            let tys = self.call_arg_tys.take();
            let (f, vals, mut tys) = match (call, tys) {
                (Expr::Call(f, vals), Some(tys))
                    if tys.len() == vals.len() || tys.len() + 1 == vals.len() =>
                {
                    (f, vals, tys)
                }
                _ => {
                    self.at = self.body.expr(c).span;
                    self.unsupported("a call in a `parallel` block other than of a function");
                    continue;
                }
            };
            // The result placement a function that takes one is passed last: the heap,
            // since what a call in `parallel` makes is built on another thread (§22.6).
            if tys.len() < vals.len() {
                let placement = self.g.allocator_ptr();
                tys.push(self.g.c_ty(&placement));
            }
            let result = results.get(i).copied().flatten().map(|r| self.parallel_result(r));
            // Named after the function it is in, not numbered across the program, so that a
            // module's C does not depend on what was lowered before it (T-0348).
            let job = format!("{}__job{}", self.fn_c_name, self.lifted_count);
            self.lifted_count += 1;
            let mut fields: String =
                tys.iter().enumerate().map(|(i, t)| format!(" {t} a{i};")).collect();
            if let Some((c, _)) = &result {
                let _ = write!(fields, " {c}* out;");
            }
            let fields = if fields.is_empty() { " char unused;".to_owned() } else { fields };
            let passed: Vec<String> = (0..tys.len()).map(|i| format!("c->a{i}")).collect();
            // A type like any other, defined in each file that names it, after the types its
            // fields hold by value; what it points to need not be complete.
            let entry = self.g.types.entry(&job);
            entry.def = format!("typedef struct {job} {{{fields} }} {job};\n");
            entry.holds = tys.iter().map(|t| t.trim_end_matches('*').trim().to_owned()).collect();
            let store = if result.is_some() { "*c->out = " } else { "" };
            let _ = writeln!(self.g.helper_protos, "static void {job}_run(void* context);");
            let _ = write!(
                self.g.helper_defs,
                "static void {job}_run(void* context) {{\n    {job}* c = ({job}*)context;\n    (void)c;\n    {store}{f}({});\n}}\n\n",
                passed.join(", ")
            );
            let ctx = self.fresh("job");
            self.push(Stmt::Decl { ty: job.clone(), name: ctx.clone(), init: None });
            for (i, v) in vals.into_iter().enumerate() {
                let place = Expr::raw(format!("{ctx}.a{i}"));
                self.push(Stmt::Assign { place, op: "=", value: v });
            }
            if let Some((_, name)) = result {
                let place = Expr::raw(format!("{ctx}.out"));
                self.push(Stmt::Assign { place, op: "=", value: Expr::raw(name).addr() });
            }
            jobs.push(format!("{{{job}_run, &{ctx}}}"));
        }
        if jobs.is_empty() {
            return;
        }
        let all = self.fresh("jobs");
        let n = jobs.len();
        let list = Expr::raw(format!("{{{}}}", jobs.join(", ")));
        self.push(Stmt::Decl {
            ty: "dz_parallel_job".into(),
            name: format!("{all}[{n}]"),
            init: Some(list),
        });
        let run =
            Expr::call("dz_native_parallel_run", vec![Expr::raw(all), Expr::raw(n.to_string())]);
        self.push(Stmt::Expr(run));
    }

    /// The local a `parallel` call's result is written to: declared here, and dropped with
    /// this scope unless the `let` after the block moves it out (T-0267). Its C type and name.
    fn parallel_result(&mut self, r: LocalId) -> (String, String) {
        let ty = self.body.local(r).ty.clone();
        let c = self.g.c_ty(&ty);
        let name = self.names[r.index()].clone();
        self.push(Stmt::Decl { ty: c.clone(), name: name.clone(), init: None });
        if let Some(glue) = self.g.drop_glue(&ty) {
            let place = Expr::raw(name.clone()).addr();
            self.scopes.last_mut().unwrap().drops.push((place, glue));
            self.parallel_results.push(r);
        }
        (c, name)
    }

    /// A `parallel` call through a function value (T-0546): the value is evaluated first, as
    /// a call's callee is, and goes into the job beside the arguments (§22.3); the job's
    /// thunk calls through it, and through a `view fn` with its captures, as `call` does.
    fn parallel_value_job(
        &mut self,
        call: ExprId,
        f: ExprId,
        args: &[ExprId],
        result: Option<LocalId>,
    ) -> Option<String> {
        let fty = self.ty(f).peeled().clone();
        let Ty::Fn { params, ret, view, .. } = &fty else {
            self.at = self.body.expr(call).span;
            self.unsupported("a call in a `parallel` block through a value that is not a function");
            return None;
        };
        if params.len() != args.len() {
            self.at = self.body.expr(call).span;
            self.unsupported(
                "a `parallel` call through a function value with a variadic parameter",
            );
            return None;
        }
        let fv = self.expr(f);
        let given = self.args_in_order(args);
        let mut vals = vec![fv];
        let mut tys = vec![self.g.c_ty(&fty)];
        for ((v, a), p) in given.into_iter().zip(args).zip(params.iter()) {
            let at = self.ty(*a).clone();
            vals.push(self.coerce(v, &at, p));
            tys.push(self.g.c_ty(p));
        }
        if self.g.passes_result(ret) {
            vals.push(self.call_placement(call));
            let placement = self.g.allocator_ptr();
            tys.push(self.g.c_ty(&placement));
        }
        let result = result.map(|r| self.parallel_result(r));
        let job = format!("{}__job{}", self.fn_c_name, self.lifted_count);
        self.lifted_count += 1;
        let mut fields: String =
            tys.iter().enumerate().map(|(i, t)| format!(" {t} a{i};")).collect();
        if let Some((c, _)) = &result {
            let _ = write!(fields, " {c}* out;");
        }
        let passed: Vec<Expr> = (1..tys.len()).map(|i| Expr::raw(format!("c->a{i}"))).collect();
        let through = Expr::raw("c->a0");
        let called = if *view {
            self.call_view_fn(through, params, ret, passed)
        } else {
            Expr::CallPtr(Box::new(through), passed)
        };
        let entry = self.g.types.entry(&job);
        entry.def = format!("typedef struct {job} {{{fields} }} {job};\n");
        entry.holds = tys.iter().map(|t| t.trim_end_matches('*').trim().to_owned()).collect();
        let store = if result.is_some() { "*c->out = " } else { "" };
        let _ = writeln!(self.g.helper_protos, "static void {job}_run(void* context);");
        let _ = write!(
            self.g.helper_defs,
            "static void {job}_run(void* context) {{\n    {job}* c = ({job}*)context;\n    {store}{};\n}}\n\n",
            called.text()
        );
        let ctx = self.fresh("job");
        self.push(Stmt::Decl { ty: job.clone(), name: ctx.clone(), init: None });
        for (i, v) in vals.into_iter().enumerate() {
            let place = Expr::raw(format!("{ctx}.a{i}"));
            self.push(Stmt::Assign { place, op: "=", value: v });
        }
        if let Some((_, name)) = result {
            let place = Expr::raw(format!("{ctx}.out"));
            self.push(Stmt::Assign { place, op: "=", value: Expr::raw(name).addr() });
        }
        Some(format!("{{{job}_run, &{ctx}}}"))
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
        for ((v, item), want) in given.into_iter().zip(self.flat_items(args)).zip(&params) {
            let at = self.item_ty(&item);
            vals.push(self.coerce_arg(item_expr(&item), v, &at, want));
        }
        if self.g.passes_result(&ret) {
            let p = self.result_arg();
            vals.push(p);
        }
        let slot = Expr::Cast(format!("const {table}*"), Box::new(p.arrow("dz_vt")))
            .arrow(names::field(name));
        let call = Expr::CallPtr(Box::new(slot), vals);
        // A method that lends `&T` read as the `T` it lends, as `call` does.
        let lends = matches!(ret, Ty::Ref { .. }) && !lends_view(&ret);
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
        // A reference to a trait object, as `for &w in ws` binds one: read through it.
        if let Ty::Ref { inner, .. } = self.ty(recv) {
            if self.g.trait_object(inner).is_some() {
                return Some(recv);
            }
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
        let h = match &hty {
            Ty::Ref { inner, .. } if self.g.trait_object(&hty).is_none() => {
                let inner = (**inner).clone();
                let v = h.deref();
                self.temp_of(&inner, v)
            }
            _ => h,
        };
        // Arguments left out take the trait's defaults (spec §7.6).
        let defaults = self.trait_body(trait_sym, name);
        let wanted = self
            .g
            .trait_slots(trait_sym)
            .into_iter()
            .find(|(m, _)| m == name)
            .map_or(args.len(), |(_, s)| s.params.len());
        let calls = defaults.as_ref().is_some_and(|(b, _)| {
            let left = b.param_defaults.iter().take(wanted).skip(args.len());
            left.flatten().any(|d| default_calls(b, *d))
        });
        let mut vals = vec![h.clone().field("data")];
        let outer =
            self.call_defaults.replace(CallDefaults { callee: None, from_trait: defaults.clone() });
        vals.extend(self.args_before(args, calls));
        self.call_defaults = outer;
        let mut left_out = Vec::new();
        if let Some((b, fname)) = defaults {
            for i in args.len()..wanted {
                match b.param_defaults.get(i).copied().flatten() {
                    Some(d) => {
                        let v = self.default_arg(&b, d, &format!("{fname}__default{i}"));
                        let first = b.params.len().saturating_sub(b.param_defaults.len());
                        let ty = b.params.get(first + i).map(|p| b.local(*p).ty.clone());
                        left_out.push((v, ty.unwrap_or(Ty::Error)));
                    }
                    None => {
                        let what = format!("a call of `{name}` through a trait object missing argument {i} (defaults has {} params, wants {wanted})", b.params.len());
                        let v = self.unsupported(what);
                        left_out.push((v, Ty::Error));
                    }
                }
            }
        }
        vals.extend(self.defaults_in_order(left_out));
        let passes = self
            .g
            .trait_slots(trait_sym)
            .into_iter()
            .find(|(m, _)| m == name)
            .is_some_and(|(_, s)| self.g.passes_result(&s.ret));
        if passes {
            let p = self.result_arg();
            vals.push(p);
        }
        let slot = self.g.handle_table(trait_sym, h).arrow(names::field(name));
        Expr::CallPtr(Box::new(slot), vals)
    }

    /// The trait's body that has the defaults of the method `callee` calls, and their functions'
    /// name before `__default`: a trait method's defaults are the trait's where the
    /// implementation writes none of its own (spec §7.6).
    fn trait_defaults(&mut self, callee: &hir::Callee) -> Option<(crate::BodyRef<'a>, String)> {
        match callee {
            hir::Callee::Method { owner, name, .. }
                if self.g.res.symbol(*owner).kind == SymbolKind::Trait =>
            {
                Some((*owner, name.clone()))
            }
            hir::Callee::TraitFn { trait_sym, name, .. } => Some((*trait_sym, name.clone())),
            _ => None,
        }
        .and_then(|(owner, name)| self.trait_body(owner, &name))
    }

    /// The body that has the defaults of a trait's method, its own where it has one, and their
    /// functions' name before `__default`.
    fn trait_body(&mut self, owner: SymbolId, name: &str) -> Option<(crate::BodyRef<'a>, String)> {
        let hir = self.g.hir;
        let b = hir
            .find(&BodyOwner::TraitDefaults { owner, name: name.to_owned() })
            .or_else(|| hir.find(&BodyOwner::Method { owner, name: name.to_owned() }))
            .map(crate::BodyRef::from)?;
        let tname = self.g.mangle(&Ty::Named { sym: owner, args: Vec::new() });
        Some((b, format!("{tname}__{}", names::method(name))))
    }

    /// Defaults left out, each with its parameter's type, complete one before the next, as the
    /// arguments given are (spec §7.2, T-0948).
    fn defaults_in_order(&mut self, defaults: Vec<(Expr, Ty)>) -> Vec<Expr> {
        let last = defaults.iter().rposition(|(v, _)| v.has_call()).unwrap_or(0);
        let mut out = Vec::with_capacity(defaults.len());
        for (i, (v, ty)) in defaults.into_iter().enumerate() {
            out.push(if i < last && v.has_call() { self.hold(v, &ty) } else { v });
        }
        out
    }

    /// A parameter's default, written at the call (spec §7.2): a literal or `#location` in
    /// place, anything else through a function of its own, named `fn_name`, which computes
    /// it from the callee's body as the callee's instance writes it.
    fn default_arg(&mut self, callee: &Body, d: ExprId, fn_name: &str) -> Expr {
        let v = self.default_value(callee, d, fn_name);
        // Converted where the parameter is of another type, as a written argument is
        // (T-0811). A slice is made in the default's own function already.
        let first = callee.params.len().saturating_sub(callee.param_defaults.len());
        let at = callee.param_defaults.iter().position(|x| *x == Some(d));
        let Some(p) = at.and_then(|i| callee.params.get(first + i)) else { return v };
        let (from, to) = (callee.expr(d).ty.clone(), callee.local(*p).ty.clone());
        if !dz_check::lift::converts(&to, &from) || dz_check::lift::makes_slice(&to, &from) {
            return v;
        }
        self.coerce(v, &from, &to)
    }

    /// The default `d` as a value of its own type.
    fn default_value(&mut self, callee: &Body, d: ExprId, fn_name: &str) -> Expr {
        let ex = callee.expr(d);
        match &ex.kind {
            // An intrinsic names where the call is, not where the default is written
            // (spec §12.7).
            ExprKind::Intrinsic { name, args } if args.is_empty() => {
                let span = self.call_span.unwrap_or(self.body.span);
                match name.as_str() {
                    "location" => self.location(span).addr(),
                    "line" | "column" => {
                        let (line, col) = self.line_column(span);
                        Expr::raw(format!("{}u", if name == "line" { line } else { col }))
                    }
                    "file" => {
                        let f = self.location_file.clone();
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
                    other => self.unsupported(format!("`#{other}` as a default")),
                }
            }
            ExprKind::Int(v) => int_literal(*v, &ex.ty),
            ExprKind::Float(v) => float_literal(*v, &ex.ty),
            ExprKind::Bool(b) => Expr::raw(if *b { "true" } else { "false" }),
            ExprKind::Str(s) => {
                let n = self.g.string_literal(s);
                // A C string is the literal itself, as a written argument is, and so is an
                // optional one, whose `none` is its null (T-0733).
                let c_text = |t: &Ty| matches!(t, Ty::CStr | Ty::ConstCStr | Ty::RawCStr);
                match &ex.ty {
                    t if c_text(t) => Expr::raw(n),
                    Ty::Optional(t) if c_text(t) && self.g.niche(t) => Expr::raw(n),
                    _ => Expr::raw(format!("dz_str_of({n}, {})", s.len())),
                }
            }
            ExprKind::NoneOpt => {
                let c = self.g.c_ty(&ex.ty);
                Expr::call(format!("dz_none__{c}"), vec![])
            }
            // A handle's null is its struct zeroed, as a written `null` is: C's `NULL` is a
            // pointer, which a `Box` or an `Rc` parameter is not (T-0636).
            ExprKind::Null => {
                let ty = ex.ty.clone();
                self.g.null_of(&ty)
            }
            _ => {
                if !self.g.value_fns.contains(fn_name) {
                    self.g.value_fns.insert(fn_name.to_owned());
                    let body = dz_check::lift::default_body(callee, d);
                    let what = Gen::what(&body.owner, &[]);
                    self.g.request(fn_name.to_owned(), what, body);
                }
                // The default's body is its function's, so it takes the result placement
                // that function takes (spec §14.6): nothing placed a default's value, which
                // is an argument, so it is the heap's, as for any call the compiler writes.
                let args = if self.g.takes_result(&callee.owner) {
                    vec![Expr::raw(self.g.heap_placement_text())]
                } else {
                    Vec::new()
                };
                Expr::call(fn_name.to_owned(), args)
            }
        }
    }

    // `out_loop_labels` carries a loop's labels out of the closure that lowered its body.
}

/// The type of a value body's value (a constant's, a static's, a default's): its root
/// block's last expression.
pub fn body_value_ty(body: &Body) -> Ty {
    // One the checker gave the type it is converted to: a slice (T-0436).
    if body.ret != Ty::Void {
        return body.ret.clone();
    }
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

/// Whether `e` is a literal, or an array of them, that `Lower::literal_init` writes as a C
/// constant initializer: the same cases, so the two agree.
fn literal_tree(body: &Body, e: ExprId) -> bool {
    let ex = body.expr(e);
    match &ex.kind {
        ExprKind::Int(_) => matches!(ex.ty, Ty::Int(_) | Ty::Float(_)),
        ExprKind::Float(_) => matches!(ex.ty, Ty::Float(_)),
        ExprKind::Bool(_) => true,
        ExprKind::Char(_) => matches!(ex.ty, Ty::Char),
        ExprKind::Str(_) => matches!(ex.ty, Ty::Str | Ty::ConstStr),
        // An empty one too, of any element type: `[0]T` holds one element C needs and
        // nothing reads, zeroed, so a constant `[]` is an object a slice can view.
        ExprKind::ArrayLit(parts) => {
            matches!(ex.ty, Ty::Array { .. }) && parts.iter().all(|p| literal_tree(body, *p))
        }
        ExprKind::Unary { op: UnaryOp::Neg, operand } => negated_literal(body, e, *operand),
        _ => false,
    }
}

/// The value of `e` when it is integer arithmetic on literals alone, wrapped to its type as
/// Dazzle's integers wrap (spec §5.1). MSVC warns on a narrowing cast of a constant that
/// does not fit (C4310), which `/WX` makes an error, so `300 as i8` and a `u8`'s `255 + 1`
/// are written as the value they make rather than as the cast. Division and remainder are
/// left out: they can panic, and the runtime names where.
/// `pointer_bits` is the target's, the width `usize` and `isize` wrap at (T-0660). With
/// `consts`, the constants it names count as what they are.
fn folded_int(body: &Body, e: ExprId, pointer_bits: u32, consts: Option<&Hir>) -> Option<i128> {
    let ex = body.expr(e);
    let wrapped = |v: i128| match ex.ty {
        Ty::Int(i) => Some(wrap_int(v, i, pointer_bits)),
        _ => None,
    };
    match &ex.kind {
        ExprKind::Int(v) => match ex.ty {
            Ty::Int(_) | Ty::IntLit => Some(*v),
            _ => None,
        },
        ExprKind::Unary { op: UnaryOp::Neg, operand } => {
            wrapped(-folded_int(body, *operand, pointer_bits, consts)?)
        }
        ExprKind::Unary { op: UnaryOp::BitNot, operand } => {
            wrapped(!folded_int(body, *operand, pointer_bits, consts)?)
        }
        // Another constant's, and a character's, only for an object C sets before the program
        // starts ([`initializer`]).
        ExprKind::Const(_) | ExprKind::AssocConst { .. } => {
            let (value, x) = storage::constant_value(consts?, body, e)?;
            (value.ty(x) == &ex.ty).then(|| folded_int(value, x, pointer_bits, consts)).flatten()
        }
        ExprKind::Cast { operand, .. } => match body.expr(*operand).ty {
            Ty::Char => match body.expr(*operand).kind {
                ExprKind::Char(c) if consts.is_some() => wrapped(c as i128),
                _ => None,
            },
            Ty::Int(_) | Ty::IntLit => wrapped(folded_int(body, *operand, pointer_bits, consts)?),
            _ => None,
        },
        ExprKind::Binary { op, lhs, rhs } => {
            let Ty::Int(i) = ex.ty else { return None };
            let (a, b) = (
                folded_int(body, *lhs, pointer_bits, consts)?,
                folded_int(body, *rhs, pointer_bits, consts)?,
            );
            // Wrapping in 128 bits keeps the low 64 exact, which is all `wrap_int` keeps.
            let count = (b & (fold_bits(i, pointer_bits) as i128 - 1)) as u32;
            let v = match op {
                BinaryOp::Add => a.wrapping_add(b),
                BinaryOp::Sub => a.wrapping_sub(b),
                BinaryOp::Mul => a.wrapping_mul(b),
                BinaryOp::BitAnd => a & b,
                BinaryOp::BitOr => a | b,
                BinaryOp::BitXor => a ^ b,
                // The count is taken modulo the width, as `arith` writes it; `>>` is
                // arithmetic on a signed value and logical on an unsigned one, as in C.
                BinaryOp::Shl => ((wrap_int(a, i, pointer_bits) as u128) << count) as i128,
                BinaryOp::Shr => wrap_int(a, i, pointer_bits) >> count,
                _ => return None,
            };
            Some(wrap_int(v, i, pointer_bits))
        }
        _ => None,
    }
}

/// `v` wrapped to `i`'s width, read as `i`'s sign.
fn wrap_int(v: i128, i: IntTy, pointer_bits: u32) -> i128 {
    let bits = fold_bits(i, pointer_bits);
    let u = v & ((1i128 << bits) - 1);
    if i.is_signed() && u >= 1i128 << (bits - 1) {
        u - (1i128 << bits)
    } else {
        u
    }
}

/// Whether `e`, `-operand`, is a negative number written as a literal: of a signed integer
/// type or a float, the operand a literal of the same type.
fn negated_literal(body: &Body, e: ExprId, operand: ExprId) -> bool {
    let ty = &body.expr(e).ty;
    if body.expr(operand).ty != *ty {
        return false;
    }
    match (&body.expr(operand).kind, ty) {
        (ExprKind::Int(_), Ty::Int(i)) => i.is_signed(),
        (ExprKind::Int(_) | ExprKind::Float(_), Ty::Float(_)) => true,
        _ => false,
    }
}

/// `e` as a C constant initializer, when it is a literal or an array of them.
fn literal_text(g: &mut Gen<'_>, body: &Body, e: ExprId) -> Option<String> {
    let ex = body.expr(e);
    let ty = ex.ty.clone();
    Some(match &ex.kind {
        ExprKind::Int(v) if matches!(ty, Ty::Int(_) | Ty::Float(_)) => int_literal(*v, &ty).text(),
        ExprKind::Float(v) if matches!(ty, Ty::Float(_)) => float_literal(*v, &ty).text(),
        ExprKind::Bool(b) => (if *b { "true" } else { "false" }).to_owned(),
        ExprKind::Char(c) if matches!(ty, Ty::Char) => format!("{}u", *c as u32),
        ExprKind::Str(s) if matches!(ty, Ty::Str | Ty::ConstStr) => {
            let n = g.string_literal(s);
            format!("{{ (const uint8_t*){n}, {} }}", s.len())
        }
        ExprKind::Unary { op: UnaryOp::Neg, operand } if negated_literal(body, e, *operand) => {
            match body.expr(*operand).kind {
                ExprKind::Int(v) => int_literal(-v, &ty).text(),
                ExprKind::Float(v) => float_literal(-v, &ty).text(),
                _ => return None,
            }
        }
        // C's zero for anything, `{ 0 }`: gcc's `-Wmissing-braces` warns at `{ { 0 } }`
        // where the element is a struct.
        ExprKind::ArrayLit(parts) if matches!(ty, Ty::Array { .. }) && parts.is_empty() => {
            "{ 0 }".to_owned()
        }
        ExprKind::ArrayLit(parts) if matches!(ty, Ty::Array { .. }) => {
            let mut inner = Vec::with_capacity(parts.len());
            for p in parts {
                inner.push(literal_text(g, body, *p)?);
            }
            format!("{{ {{ {} }} }}", inner.join(", "))
        }
        _ => return None,
    })
}

/// A static's value as a C constant initializer, when it is a number, `bool` or `char`
/// literal, or an array of them: C then sets it before the program starts, as the C++
/// output's plain static is (T-0166), and a read is a read of a global. A string literal's
/// text is a constant of the file that names it, so not one the glue's global can point to.
pub fn constant_static(g: &mut Gen<'_>, body: &Body) -> Option<String> {
    let block = body.block(body.root);
    let [s] = block.stmts.as_slice() else { return None };
    let dz_hir::StmtKind::Expr(e) = body.stmt(*s).kind else { return None };
    // One converted to its declared type is built by its function, which converts it.
    if body.ret != Ty::Void {
        return None;
    }
    fn no_strings(body: &Body, e: ExprId) -> bool {
        match &body.expr(e).kind {
            ExprKind::Str(_) => false,
            ExprKind::ArrayLit(parts) => parts.iter().all(|p| no_strings(body, *p)),
            _ => true,
        }
    }
    if let ExprKind::StructLit { ty: sym, fields } = &body.expr(e).kind {
        return struct_initializer(g, body, e, *sym, fields, &mut |g, body, e, _| {
            scalar_literal(g, body, e)
        });
    }
    if !literal_tree(body, e) || !no_strings(body, e) {
        return None;
    }
    literal_text(g, body, e)
}

/// A union's literal stored to `place` as one store per member it names, `t.tag = 4;
/// t.u.v4.op = c;`, rather than `t = (Token){ .tag = 4, .u.v4.op = c }`: C zeroes the rest
/// of a compound literal, so gcc built it in a temporary, zeroed and written in narrow
/// stores, then copied it 16 bytes at a time, a load no store could forward (gcc's `expr`
/// 13% slower). The rest is never read: a union's drop, copy out and `switch` read the tag
/// and its variant only, and nothing compares or hashes its bytes. Not when a member's
/// value reads `place`, which the stores before it would change.
fn union_stores(place: &Expr, value: &Expr) -> Option<Vec<Stmt>> {
    let Expr::Compound(_, parts) = value else { return None };
    if !place.is_simple() || parts.is_empty() {
        return None;
    }
    let place_text = place.text();
    let root = place_text
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .find(|w| !w.is_empty() && !w.starts_with(|c: char| c.is_ascii_digit()))?;
    let mut stores = Vec::with_capacity(parts.len());
    for (i, p) in parts.iter().enumerate() {
        let Expr::Raw(text) = p else { return None };
        let (member, v) = text.split_once(" = ")?;
        let ok = if i == 0 { member == ".tag" } else { member.starts_with(".u.v") };
        let reads_place =
            v.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).any(|w| w == root);
        if !ok || reads_place {
            return None;
        }
        let target = member.split('.').filter(|f| !f.is_empty()).fold(place.clone(), Expr::field);
        stores.push(Stmt::Assign { place: target, op: "=", value: Expr::raw(v.to_owned()) });
    }
    Some(stores)
}

/// A struct literal of constants as a C initialiser, `{ a, b }`, each field left out at a
/// default that is one too: `RandomState{}`. `field` writes a field's value, given its type. Only a plain struct, with no base,
/// table but an allocator's, type arguments or bit-fields, whose C members are its fields in
/// order.
fn struct_initializer(
    g: &mut Gen<'_>,
    body: &Body,
    e: ExprId,
    sym: SymbolId,
    fields: &[Option<ExprId>],
    field: &mut dyn FnMut(&mut Gen<'_>, &Body, ExprId, &Ty) -> Option<String>,
) -> Option<String> {
    if !matches!(&body.expr(e).ty, Ty::Named { args, .. } if args.is_empty()) || g.is_poly(sym) {
        return None;
    }
    // A C++ class's C struct has padding between its fields, and one C++ makes by running
    // its default constructor is built so at run time (T-0375).
    if g.wrapped(sym).is_some() {
        return None;
    }
    let s = g.table.struct_sig(sym)?.clone();
    if s.base.is_some() || s.fields.len() != fields.len() {
        return None;
    }
    let mut parts = Vec::with_capacity(fields.len() + 1);
    // An allocator's table comes first (D-0103), an address the header declares.
    if let Some(table) = g.thin_table(sym) {
        parts.push(format!("&{table}"));
    }
    for (i, (f, given)) in s.fields.iter().zip(fields).enumerate() {
        if f.bitfield || f.declared_in.is_some_and(|d| d != sym) {
            return None;
        }
        let text = match given {
            Some(x) => field(g, body, *x, &f.ty)?,
            None if f.has_default => {
                let d = g.hir.find(&BodyOwner::FieldDefault { owner: sym, index: i })?;
                field(g, d, storage::single_expr(d)?, &f.ty)?
            }
            None => match f.ty {
                Ty::Int(_) | Ty::Float(_) | Ty::Bool => "0".to_owned(),
                _ => return None,
            },
        };
        parts.push(text);
    }
    // The member a struct with no fields has, `unused`, which clang wants given.
    if s.fields.is_empty() && !parts.is_empty() {
        parts.push("0".to_owned());
    }
    Some(format!("{{ {} }}", parts.join(", ")))
}

/// `e` as C text when it is a number or `bool` written as a literal.
fn scalar_literal(g: &mut Gen<'_>, body: &Body, e: ExprId) -> Option<String> {
    let scalar = matches!(body.expr(e).ty, Ty::Int(_) | Ty::Float(_) | Ty::Bool);
    (scalar && literal_tree(body, e)).then(|| literal_text(g, body, e)).flatten()
}

/// The value of `body`, a constant that is one object for the whole program
/// (`dz_check::storage::constant_object`), as a C constant initializer. `None` for any other
/// body, and for an object C cannot write out, which is built as the program starts
/// ([`Gen::const_fn`]).
pub fn constant_text(g: &mut Gen<'_>, body: &Body) -> Option<String> {
    if !storage::constant_object(g.hir, g.table, body) {
        return None;
    }
    initializer(g, body, storage::single_expr(body)?, 0)
}

/// `e`, built from constants alone, as a C constant initializer, where C can write it:
/// numbers, folded, text, enum variants, and arrays and plain structs of those, naming other
/// constants or not. `None` for the rest, a tuple or an optional say. The type of what is
/// given and of what holds it must be the same, since what turns one into the other, `1` into
/// an `i32?`, is code (T-0769).
fn initializer(g: &mut Gen<'_>, body: &Body, e: ExprId, depth: usize) -> Option<String> {
    if depth > 64 {
        return None;
    }
    let (hir, bits) = (g.hir, g.ws.target.pointer_bits());
    let ex = body.expr(e);
    match &ex.kind {
        ExprKind::ArrayLit(parts) if !parts.is_empty() => {
            let Ty::Array { elem, .. } = &ex.ty else { return None };
            let mut inner = Vec::with_capacity(parts.len());
            for p in parts {
                if body.ty(*p) != &**elem {
                    return None;
                }
                inner.push(initializer(g, body, *p, depth + 1)?);
            }
            Some(format!("{{ {{ {} }} }}", inner.join(", ")))
        }
        ExprKind::StructLit { ty, fields } => {
            struct_initializer(g, body, e, *ty, fields, &mut |g, body, e, want| {
                (body.ty(e) == want).then(|| initializer(g, body, e, depth + 1)).flatten()
            })
        }
        ExprKind::EnumVariant { owner, index } => Some(g.enum_value(*owner, *index).text()),
        ExprKind::Const(_) | ExprKind::AssocConst { .. } => {
            let (value, x) = storage::constant_value(hir, body, e)?;
            (value.ty(x) == &ex.ty).then(|| initializer(g, value, x, depth + 1)).flatten()
        }
        _ if literal_tree(body, e) => literal_text(g, body, e),
        _ => folded_int(body, e, bits, Some(hir)).map(|v| int_literal(v, &ex.ty).text()),
    }
}

/// The name a C parameter declaration declares, its last identifier: `self` in
/// `std_String* self`.
fn last_identifier(decl: &str) -> Option<&str> {
    let end = decl.trim_end();
    let start = end.rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).map_or(0, |i| i + 1);
    let name = &end[start..];
    (!name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit())).then_some(name)
}

/// The name a local's declaration declares: `va_1` of `va_1[3]`.
fn decl_name(name: &str) -> &str {
    name.split('[').next().unwrap_or(name)
}

fn each_decl<'s>(stmts: &'s [Stmt], f: &mut impl FnMut(&'s str)) {
    for s in stmts {
        match s {
            Stmt::Decl { name, .. } => f(decl_name(name)),
            Stmt::If { then, els, .. } => {
                each_decl(then, f);
                each_decl(els, f);
            }
            Stmt::Loop { body, .. } | Stmt::Block(body) => each_decl(body, f),
            Stmt::For { init, body, .. } => {
                each_decl(std::slice::from_ref(&**init), f);
                each_decl(body, f);
            }
            Stmt::Switch { cases, default, .. } => {
                for (_, b) in cases {
                    each_decl(b, f);
                }
                each_decl(default.as_deref().unwrap_or(&[]), f);
            }
            _ => {}
        }
    }
}

/// How often each of the names `params` and `stmts` declare appears in `text`, the printed
/// body: a local's own declaration is one.
fn c_identifiers(text: &str, params: &[String], stmts: &[Stmt]) -> FastMap<String, usize> {
    let mut counts: FastMap<String, usize> = FastMap::default();
    for p in params {
        if let Some(n) = last_identifier(p) {
            counts.insert(n.to_owned(), 0);
        }
    }
    each_decl(stmts, &mut |n| {
        counts.insert(n.to_owned(), 0);
    });
    for w in crate::moved::idents(text) {
        if let Some(c) = counts.get_mut(w) {
            *c += 1;
        }
    }
    counts
}

/// `stmts` printed as a body, each local nothing reads marked `DZ_UNUSED` first (as
/// `mark_unused` says), and how often each name `params` and `stmts` declare appears in it.
fn print_marked(
    stmts: &mut [Stmt],
    params: &[String],
    unread: &HashSet<String>,
) -> (String, FastMap<String, usize>) {
    let mut text = String::new();
    print_block(stmts, 1, &mut text);
    let named = c_identifiers(&text, params, stmts);
    if mark_unused(stmts, &named, unread) {
        text.clear();
        print_block(stmts, 1, &mut text);
    }
    (text, named)
}

/// Marks `DZ_UNUSED` each local of `stmts` that nothing but its declaration names, that
/// Dazzle never reads (`unread`), or that is an empty tuple, which a pack of no elements
/// spreads into nothing (`std`'s `start_thread` of a function taking no arguments); whether
/// it marked any.
fn mark_unused(
    stmts: &mut [Stmt],
    named: &FastMap<String, usize>,
    unread: &HashSet<String>,
) -> bool {
    let mut any = false;
    for s in stmts {
        match s {
            Stmt::Decl { ty, name, .. } => {
                let n = decl_name(name);
                let unused =
                    named.get(n).is_some_and(|&c| c <= 1) || unread.contains(n) || ty == "tup0_";
                if unused && !ty.starts_with("DZ_UNUSED") {
                    *ty = format!("DZ_UNUSED {ty}");
                    any = true;
                }
            }
            Stmt::If { then, els, .. } => {
                any |= mark_unused(then, named, unread);
                any |= mark_unused(els, named, unread);
            }
            Stmt::Loop { body, .. } | Stmt::Block(body) => any |= mark_unused(body, named, unread),
            Stmt::For { init, body, .. } => {
                any |= mark_unused(std::slice::from_mut(&mut **init), named, unread);
                any |= mark_unused(body, named, unread);
            }
            Stmt::Switch { cases, default, .. } => {
                for (_, b) in cases {
                    any |= mark_unused(b, named, unread);
                }
                if let Some(d) = default {
                    any |= mark_unused(d, named, unread);
                }
            }
            _ => {}
        }
    }
    any
}

/// Whether `body` can never return to its caller: no `return` anywhere in it, and its last
/// statement never completes, an expression of type `!` (`panic!`, `unreachable`) or a
/// `loop` no `break` leaves (D-0102). The C++ output's test, `dz_cpp`'s `never_returns`:
/// a `DZ_NORETURN` function that does return is undefined, so anything less certain is no.
fn never_returns(body: &Body) -> bool {
    if body.exprs.iter().any(|e| matches!(e.kind, ExprKind::Return(_))) {
        return false;
    }
    let Some(last) = body.block(body.root).stmts.last() else { return false };
    match &body.stmt(*last).kind {
        dz_hir::StmtKind::Expr(e) => matches!(body.ty(*e), Ty::Never),
        dz_hir::StmtKind::While { forever, .. } => *forever,
        _ => false,
    }
}

/// The C name of a function's hidden result placement: where its caller wants its result
/// built (spec §14.6, T-0117 stage 2).
const RESULT_PLACEMENT: &str = "dz_result";

/// `v` stored in `place`: by `store`, `Gen::base_store_fn`'s, where there is one.
fn stored(store: Option<String>, place: Expr, v: Expr) -> Stmt {
    match store {
        Some(f) => Stmt::Expr(Expr::call(f, vec![place.addr(), v])),
        None => Stmt::Assign { place, op: "=", value: v },
    }
}

/// Whether `e` names a place, which reading leaves where it is: a local, a static, a constant,
/// a field, a tuple part, an element or a dereference. Anything else is a value, owned by what
/// takes it, even when its C is a bare name, as the temporary an `or` or a move fills is: a
/// `switch` on one and an `if let` binding out of one drop it (T-0639, T-0640).
/// Whether a default is worked out by a call, of its own function; the rest are written where
/// they are used ([`Lower::default_value`]).
fn default_calls(body: &Body, d: ExprId) -> bool {
    match &body.expr(d).kind {
        ExprKind::Intrinsic { args, .. } => !args.is_empty(),
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Str(_)
        | ExprKind::NoneOpt
        | ExprKind::Null => false,
        _ => true,
    }
}

/// Whether `body` is a constructor whose first parameter is the `self` it fills.
fn takes_self_ctor(body: &Body) -> bool {
    matches!(body.owner, BodyOwner::Ctor { .. })
        && body.params.first().is_some_and(|p| body.local(*p).name == "self")
}

/// The places reading `e` reads, outermost first: `xs[i].a + n` reads `xs[i].a`, `i` and `n`.
fn read_places(body: &Body, e: ExprId, out: &mut Vec<ExprId>) {
    let kind = &body.expr(e).kind;
    if names_place(body, e) && !matches!(kind, ExprKind::Const(_) | ExprKind::AssocConst { .. }) {
        out.push(e);
    }
    hir::remap_children(kind, &mut |c| {
        read_places(body, c, out);
        c
    });
}

fn names_place(body: &Body, e: ExprId) -> bool {
    matches!(
        body.expr(e).kind,
        ExprKind::Local(_)
            | ExprKind::Static(_)
            | ExprKind::Const(_)
            | ExprKind::AssocConst { .. }
            | ExprKind::Field { .. }
            | ExprKind::TupleIndex { .. }
            | ExprKind::Index { .. }
            | ExprKind::Deref(_)
    )
}

/// Whether running `e` may leave the statement it is in, by a `return`, a `break` or a
/// `continue` anywhere in it. Control flow is taken to, whatever its blocks hold.
fn may_leave(body: &Body, e: ExprId) -> bool {
    let kind = &body.expr(e).kind;
    if matches!(kind, ExprKind::Return(_) | ExprKind::Break(_) | ExprKind::Continue(_)) {
        return true;
    }
    let mut leaves = false;
    let looked = hir::remap_children(kind, &mut |c| {
        leaves = leaves || may_leave(body, c);
        c
    });
    leaves || looked.is_none()
}

/// How many of a container's parts `home_placement` looks through for its home (T-0564).
const HOME_PARTS: usize = 4;

/// The fallible out form's parameters ([`out_kind`]): where its value and its error go.
const OUT_VALUE: &str = "dz_out";
const OUT_ERROR: &str = "dz_err";

/// The C name of block `id`'s region.
fn region_name(id: BlockId) -> String {
    format!("dz_region{}", id.index())
}

/// The C name of block `id`'s shared region (T-0521).
fn shared_name(id: BlockId) -> String {
    format!("dz_shared{}", id.index())
}

/// Whether the optional `o`, holding an `inner`, holds one, and the value it holds: its
/// `has` and `value`, or for a function pointer, which is its own optional, whether it is
/// null and itself (`Gen::niche`, T-0381, T-0573).
fn opt_parts(o: Expr, niche: bool) -> (Expr, Expr) {
    if niche {
        (Expr::binary("!=", o.clone(), Expr::raw("NULL")), o)
    } else {
        (o.clone().field("has"), o.field("value"))
    }
}

/// The local `place` is, or is a part of, with no reference or pointer followed to it.
fn own_local(body: &Body, mut place: ExprId) -> Option<LocalId> {
    loop {
        let e = body.expr(place);
        if matches!(e.ty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Slice { .. }) {
            return None;
        }
        match &e.kind {
            ExprKind::Local(l) => return Some(*l),
            ExprKind::Field { base, .. }
            | ExprKind::TupleIndex { base, .. }
            | ExprKind::Index { base, .. } => place = *base,
            _ => return None,
        }
    }
}

/// The expression an argument is, where it is one of its own.
fn item_expr(item: &ArgItem) -> Option<ExprId> {
    match *item {
        ArgItem::Expr(e) => Some(e),
        _ => None,
    }
}

/// Is `e` something C can take the address of?
fn is_lvalue(e: &Expr) -> bool {
    match e {
        // A local's name, or one named in place, `t_1.value` (`or_in_place`).
        Expr::Raw(s) => {
            s.split('.').all(|p| {
                !p.is_empty()
                    && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    && !p.starts_with(|c: char| c.is_ascii_digit())
            }) && !matches!(s.as_str(), "true" | "false" | "NULL")
                // The macros `int_literal` and `float_literal` write for a value no
                // literal spells, which `folded_int` makes of `-9223372036854775807 - 1`.
                && !matches!(s.as_str(), "INT64_MIN" | "INFINITY" | "NAN")
        }
        Expr::Field(b, _) => is_lvalue(b),
        Expr::Arrow(..) | Expr::Index(..) | Expr::Deref(_) => true,
        _ => false,
    }
}

/// The type arithmetic on `i` is done in so that it wraps rather than overflows: unsigned,
/// and no narrower than `int`, which C promotes a narrower operand to (`u16 * u16` is an
/// `int` multiplication, and 65535 * 65535 overflows it).
fn wrapping_of(i: IntTy) -> &'static str {
    if int_bits(i) < 32 {
        "uint32_t"
    } else {
        unsigned_of(i)
    }
}

/// `i`'s width on a target whose pointers are `pointer_bits` wide.
fn fold_bits(i: IntTy, pointer_bits: u32) -> u32 {
    match i {
        IntTy::Isize | IntTy::Usize => pointer_bits,
        _ => int_bits(i),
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
            } else if v > i64::MAX as i128 || (int_bits(*i) == 64 && !i.is_signed()) {
                // A literal past `i64`'s range has the type of what it is converted from, as
                // `18446744073709551615 as u64`'s operand does: bare, C reads it as a signed
                // type too small for it and warns (T-0391); unsigned, it is the value.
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

/// Whether `e` is a float literal of value zero, `0.0`, `-0.0` or `0.0f`, as
/// `float_literal` writes it.
fn is_zero_literal(e: &Expr) -> bool {
    let t = match e {
        Expr::Raw(t) => t,
        // `0.0 as f64` (T-0964).
        Expr::Cast(_, b) => return is_zero_literal(b),
        Expr::Unary("-", b) => return is_zero_literal(b),
        _ => return false,
    };
    let t = t.trim_start_matches('(').trim_end_matches(')').trim_end_matches(['f', 'F']);
    t.parse::<f64>().is_ok_and(|v| v == 0.0)
}

fn float_literal(v: f64, ty: &Ty) -> Expr {
    // One an `f32` has no number for is the 0 or the infinity C would make of it, with a
    // warning (T-0972).
    let v = match ty {
        Ty::Float(FloatTy::F32) if v as f32 == 0.0 || (v as f32).is_infinite() => {
            f64::from(v as f32)
        }
        _ => v,
    };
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

/// Whether `a` and `b` read one place, a local or a path of fields and dereferences from it,
/// which reading twice gives one value: `x == x`, `p.hp < p.hp` (T-0622). An index is not
/// one, since it may fail.
pub(crate) fn same_place(body: &dz_hir::Body, a: dz_hir::ExprId, b: dz_hir::ExprId) -> bool {
    use dz_hir::ExprKind as K;
    match (&body.expr(a).kind, &body.expr(b).kind) {
        (K::Local(x), K::Local(y)) => x == y,
        (K::Field { base: x, index: i }, K::Field { base: y, index: j })
        | (K::TupleIndex { base: x, index: i }, K::TupleIndex { base: y, index: j }) => {
            i == j && same_place(body, *x, *y)
        }
        (K::Deref(x), K::Deref(y)) => same_place(body, *x, *y),
        _ => false,
    }
}
