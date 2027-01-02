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

mod args;
mod assign;
mod builtins;
mod calls;
mod coerce;
mod defaults;
mod dyn_calls;
mod exprs;
mod into;
mod literals;
mod loops;
pub(crate) mod operators;
mod or_clause;
mod parallel;
mod places;
mod regions;
mod returns;
mod rewritten;
mod scopes;
mod stmts;
mod switch;

use rewritten::{kept_in, Runs};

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
    /// How many of `stmt_drops` were there when it opened: the temporaries of the statements
    /// around it, which outlive what it drops (`Lower::drop_on_exit`).
    temps: usize,
    /// How many statement lists were open in it as it opened, the last of them its own.
    at: usize,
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
    /// The arrays of captures of the closures made in an inner block, declared where the
    /// function starts ([`Lower::closure`], T-1214).
    envs: Vec<Stmt>,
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
    /// The locals with two regions used in turn, each with the block that declares it (T-0398).
    turns: Vec<(BlockId, LocalId)>,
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

/// The guards of each of `bodies` that its C leaves out ([`dz_flow::ties::unguarded`]), found on
/// several threads: it is a walk of the body for itself (T-1505).
pub fn unguarded(g: &Gen<'_>, bodies: &[&Body]) -> Vec<HashSet<ExprId>> {
    let (table, res, writes) = (g.table, g.res, &g.handle_writes);
    let size = |b: &&Body| match dz_flow::rc_writes::guards_an_rc(b, res) {
        true => b.exprs.len(),
        false => 0,
    };
    dz_span::share::on_each(bodies, size, |body| {
        // The C of `std`'s is one for every program, so what a program's functions do is not asked.
        let of_std = res.module_of_file(body.file) == Some(res.prelude);
        dz_flow::ties::unguarded(body, table, res, (!of_std).then(|| writes.clone()))
    })
}

pub fn lower(g: &mut Gen<'_>, body: &Body, name: &str, unguarded: HashSet<ExprId>) -> Lowered {
    let library = library_names(g, body);
    let names = local_names(body, &library);
    let hidden = library.iter().map(|n| (*n).to_owned());
    let local_set = names.iter().cloned().chain(hidden).collect();
    let file_name = g
        .map
        .try_get(body.file)
        .map(|f| f.path().display().to_string().replace('\\', "/"))
        .unwrap_or_default();
    let location_file = g.location_path(body.file);
    // Placed as it was checked, before its `#for` loops were written out (spec §13.6).
    let placement = g.placements.and_then(|p| p.body_for_code(body.checked_as()));
    let placement = placement.map(|p| match body.copies.is_empty() {
        true => Cow::Borrowed(p),
        false => Cow::Owned(p.with_copies(&body.copies)),
    });
    let (regions, shared, turns) = placement
        .as_ref()
        .map(|p| (p.region_blocks(), p.shared_blocks(), p.turns()))
        .unwrap_or_default();
    let mut l = Lower {
        g,
        body,
        names,
        local_set,
        out: vec![Vec::new()],
        envs: Vec::new(),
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
        turns,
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
        fn_c_name: name.to_owned(),
        lifted: String::new(),
        lifted_count: 0,
    };
    l.function(name)
}

/// Times a function's body for the profiler (T-0510, spec §16.7): `dz_prof_enter` first, and
/// `dz_prof_exit` before every way out, each `return` and the end of the body.
fn time_body(stmts: &mut Vec<Stmt>, site: &str, ret: Option<&str>) {
    let enter = vec![Stmt::Expr(Expr::call("dz_prof_enter", vec![Expr::raw(site).addr()]))];
    wrap_exits(stmts, enter, &Expr::call("dz_prof_exit", vec![]), "dz_prof_r", ret);
}

/// `enter` first, and `exit` before every way out, each `return` and the end of the body, as
/// the profiler's timing (T-0510) and a debug build's frame (T-0577) are kept. A returned value
/// is computed first, into a temporary `temp` of the function's return type `ret`, so a call
/// it makes is still inside: in the function's time, and on its stack if it panics. A body
/// that ends in a `return`, or in one never returning, gets no `exit` at its end, which C
/// compilers would call unreachable.
fn wrap_exits(stmts: &mut Vec<Stmt>, enter: Vec<Stmt>, exit: &Expr, temp: &str, ret: Option<&str>) {
    fn exits(stmts: &mut [Stmt], exit: &Expr, temp: &str, ret: Option<&str>) {
        for s in stmts {
            match s {
                Stmt::Return(value) => {
                    let leave = Stmt::Expr(exit.clone());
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
        stmts.push(Stmt::Expr(exit.clone()));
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
        (sym.module == self.g.ws.root && sym.name.starts_with(dz_ast::EVENT))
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
    let path = |s: SymbolId| g.path_of(s);
    Some(match owner {
        BodyOwner::Fn(s) => path(*s),
        BodyOwner::Method { owner, name } => format!("{}::{name}", path(*owner)),
        BodyOwner::Ctor { owner, .. } => format!("{}::constructor", path(*owner)),
        BodyOwner::Copy(s) => format!("{}::copy", path(*s)),
        BodyOwner::Drop(s) => format!("{}::drop", path(*s)),
        BodyOwner::ImplMethod { imp, name } => {
            let imp = g.table.impls().get(*imp as usize)?;
            match (&imp.self_ty, name.strip_prefix(dz_ast::EVENT)) {
                // The handler of a library's event, `game::on sdl::frame` (spec §3.1).
                (_, Some(event)) => {
                    let module = |m| &g.ws.module(m).name;
                    let of = module(g.res.symbol(imp.trait_ref.trait_sym).module);
                    format!("{}::{}{of}::{event}", module(imp.module), dz_ast::EVENT)
                }
                (Ty::Named { sym, .. }, None) => format!("{}::{name}", path(*sym)),
                // A built-in type's, `str::text`, by the type as it is written.
                (ty, None) => format!("{}::{name}", dz_check::type_name(g.res, ty)),
            }
        }
        BodyOwner::Closure { parent, index } => {
            format!("{}::{{closure {index}}}", profile_name(g, parent)?)
        }
        _ => return None,
    })
}

/// One C name per local: its own name, or for one that shadows another, the first of `v__1`,
/// `v__2`, … that no local of the body is written as: given a program's own of that name, a second
/// `v` hid it, and its reads read the wrong variable (T-0789). One the program calls `t_1`, as a
/// temporary is called, is `t_1__0`. So what a debugger is told of is `v` and `t_1` again, and of a
/// temporary nothing (`dz_clif`'s `debug.rs`, T-1063).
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
            if *n == 0 && !names::is_temporary(base) {
                *n = 1;
                return base.clone();
            }
            loop {
                let name = format!("{base}__{n}");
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
/// call (T-0819). One that is a macro is written too, and with it every name that a macro says: a
/// parameter called `state_add` was what `#define stateAdd state_add` called (T-1651).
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
    let mut macros: Vec<&'a str> = Vec::new();
    for e in &body.exprs {
        match &e.kind {
            ExprKind::Call { callee: hir::Callee::Fn { sym, .. }, .. }
            | ExprKind::FnItem { sym, .. }
            | ExprKind::Static(sym) => add(*sym),
            ExprKind::Const(sym) => {
                if let Some(f) = &ws.module(res.symbol(*sym).module).foreign {
                    macros.extend(f.header.macro_names.iter().map(String::as_str));
                }
            }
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
    out.extend(macros);
    out
}

impl<'g, 'a> Lower<'g, 'a> {
    // --- output --------------------------------------------------------------------------

    /// Stores `value`, of type `ty`, in `place`, whole.
    fn put_in(&mut self, ty: &Ty, place: Expr, value: Expr) {
        let c = self.g.c_ty(ty);
        let s = self.g.put(&c, place, value);
        self.push(s);
    }

    /// `put_in`, by `store`, `Gen::base_store_fn`'s, where there is one.
    fn stored(&mut self, store: Option<String>, ty: &Ty, place: Expr, v: Expr) {
        match store {
            Some(f) => self.push(Stmt::Expr(Expr::call(f, vec![place.addr(), v]))),
            None => self.put_in(ty, place, v),
        }
    }

    fn push(&mut self, s: Stmt) {
        // One that C assigns no value of is stored whole, by its bytes (`Gen::put`).
        let whole = match &s {
            Stmt::Assign { value: Expr::Compound(c, _), op: "=", .. } => self.g.const_store(c),
            _ => None,
        };
        let s = match (s, whole) {
            (Stmt::Assign { place, value, .. }, Some(f)) => {
                Stmt::Expr(Expr::call(f, vec![place.addr(), value]))
            }
            (s, _) => s,
        };
        let list = self.out.last_mut().expect("an open statement list");
        // Only that the end of the body is not reached is still said, to C.
        let said = matches!(&s, Stmt::Expr(e) if e.is_unreachable());
        if matches!(list.last(), Some(Stmt::Unreached)) && !said {
            return;
        }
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
            Stmt::Decl { ty, name, init: Some(v) }
                if !ty.starts_with("const ") && !self.g.const_stores.contains_key(&ty) =>
            {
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

    /// A temporary's name, never a local's: a program may call a variable `t_1`, the name the first
    /// temporary would take, and a local declared in a block would hide a temporary of the block around it, or meet it in the same block. `cl.exe` warned of the
    /// hiding (C4456), the one compiler that looks (T-0345).
    fn fresh(&mut self, prefix: &str) -> String {
        debug_assert!(
            names::TEMPORARIES.contains(&prefix) || prefix.starts_with("dz_"),
            "{prefix}"
        );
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

    /// `T name = value;`, returning the name.
    fn temp_of(&mut self, ty: &Ty, value: Expr) -> Expr {
        let c = self.g.c_ty(ty);
        let name = self.fresh("t");
        self.push(Stmt::Decl { ty: c, name: name.clone(), init: Some(value) });
        Expr::raw(name)
    }

    /// `def`, a C function written here for a part of this one, goes before it. The first is at the
    /// declaration's line with what else was lifted out; one after it says so itself, or it takes the
    /// last line of the one before.
    fn lift_text(&mut self, def: &str) {
        if !self.lifted.is_empty() {
            let line = self.decl_line().unwrap_or_default();
            self.lifted.push_str(&line);
        }
        self.lifted.push_str(def);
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
        self.open_scope(None);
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
                let name = self.names[p.index()].clone();
                // A local that is a text or a slice, `&str`, whose `&` C holds as the view it is:
                // the array has the address of the local, read through at each use, since it
                // may be given another view after the closure is made (T-1280).
                let c = if lends_view(&local.ty) {
                    self.names[p.index()] = format!("(*{name})");
                    format!("{c}*")
                } else {
                    c
                };
                let init = Expr::raw(format!("({c})((void**){CLOSURE_ENV})[{i}]"));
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
        let promised = dz_flow::placement::owner_sig(self.g.table, &body.owner);
        let never = never_returns(body) || promised.is_some_and(|s| s.no_return);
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
            // The base's fields are its constructor's to build, when one is called: their
            // defaults ran twice, here and there (spec §7.3, T-1225). The inherited fields
            // come first.
            let inherited = match (&value_ty, body.base_init) {
                (Ty::Named { sym, .. }, Some(_)) => {
                    self.g.table.struct_sig(*sym).map_or(0, |s| s.inherited)
                }
                _ => 0,
            };
            // So is one whose type has no default: nothing was there (T-1484).
            let first = self.ctor_first(&value_ty, inherited, &opening);
            let built = opening.iter().chain(&first);
            let mut skip: Vec<usize> = (0..inherited).chain(built.clone().map(|b| b.0)).collect();
            skip.sort_unstable();
            // A constructor that takes a placement builds its fields' defaults there too,
            // where its struct is placed (T-0398).
            let placed = self.g.takes_result(&body.owner)
                && matches!(&value_ty, Ty::Named { sym, .. }
                    if self.g.defaults_take_placement(*sym, &skip));
            let built_targets = built.map(|b| b.1).collect();
            let init = match (&value_ty, skip.is_empty()) {
                (Ty::Named { sym, args }, _) if placed => Expr::call(
                    self.g.default_except_in(*sym, args, &skip, true),
                    vec![Expr::raw(RESULT_PLACEMENT)],
                ),
                (Ty::Named { sym, args }, false) => {
                    Expr::call(self.g.default_except(*sym, args, &skip), vec![])
                }
                _ => self.g.default_value(&value_ty),
            };
            self.ctor_init_targets = built_targets;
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

        // A `clone` begins with a value at its defaults, and there is none in a field whose type has
        // no default: what is assigned to it first drops nothing (spec §6.2, T-1485).
        if let BodyOwner::Copy(_) = &body.owner {
            let me = body.params.iter().find(|p| body.local(**p).name == "self");
            if let Some(me) = me {
                let first = self.ctor_first(&body.local(*me).ty.peeled().clone(), 0, &[]);
                self.ctor_init_targets = first.into_iter().map(|f| f.1).collect();
            }
        }

        // `: Base(args)` runs before the body: the base's constructor builds a value whose
        // fields become the inherited ones, which were left at zero (spec §7.3).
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
                    let tys = table.field_types(bsym, &bargs, &bsig.fields);
                    for (f, ft) in bsig.fields.iter().zip(&tys) {
                        let place = target.clone().field(field_name(f));
                        let value = t.clone().field(field_name(f));
                        self.put_in(ft, place, value);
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
            if !self.ends_in_jump() {
                self.finish_return();
            }
        } else if matches!(body.ret, Ty::Void) && !body.fallible && !value_body {
            self.block_stmts(root, Dest::None);
            self.drop_on_exit(0, 0);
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
        stmts.splice(0..0, std::mem::take(&mut self.envs));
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
                    wrap_exits(
                        &mut stmts,
                        enter,
                        &Expr::raw("dz_prof_at = dz_pa"),
                        "dz_pa_r",
                        ret.as_deref(),
                    );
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
            // Where the runtime is a library of its own (`hot.rs`) the thread's top is asked for
            // once: each ask is a call into that library.
            let top = if self.g.ws.hot { "(*dz_tt)" } else { "dz_trace_top" };
            let mut enter = Vec::new();
            if self.g.ws.hot {
                enter.push(Stmt::Decl {
                    ty: "dz_trace_frame** const".to_owned(),
                    name: "dz_tt".to_owned(),
                    init: Some(Expr::call("dz_trace_here", vec![])),
                });
            }
            enter.push(Stmt::Decl {
                ty: "dz_trace_frame".to_owned(),
                name: "dz_tf".to_owned(),
                init: Some(Expr::raw(format!("{{&{site}, {top}, {line}}}"))),
            });
            enter.push(Stmt::Expr(Expr::raw(format!("{top} = &dz_tf"))));
            wrap_exits(
                &mut stmts,
                enter,
                &Expr::raw(format!("{top} = dz_tf.prev")),
                "dz_tr_r",
                ret.as_deref(),
            );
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

    /// The C names of the body's locals that Dazzle never reads, a pass's own among them.
    fn unread(&self) -> HashSet<String> {
        hir::local_uses(self.body)
            .iter()
            .enumerate()
            .filter(|(_, u)| !u.read)
            .map(|(i, _)| self.names[i].clone())
            .collect()
    }

    // --- values into destinations ------------------------------------------------------------

    // --- expressions -----------------------------------------------------------------------

    // --- calls -------------------------------------------------------------------------------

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
        Expr::Init(_, b) => is_constant(b),
        Expr::Compound(_, parts) | Expr::Braces(parts) => parts.iter().all(is_constant),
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
/// `consts`, the constants it names count as what they are. A sum that does not fit is left to
/// the program where `stops` says that it stops there: one of a generic's `T`, which the checker
/// could not refuse (`DZ0942`).
fn folded_int(
    body: &Body,
    e: ExprId,
    pointer_bits: u32,
    consts: Option<&Hir>,
    stops: bool,
) -> Option<i128> {
    let ex = body.expr(e);
    let summed = |v: i128| match ex.ty {
        Ty::Int(i) => Some(wrap_int(v, i, pointer_bits)).filter(|w| !stops || *w == v),
        _ => None,
    };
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
            summed(-folded_int(body, *operand, pointer_bits, consts, stops)?)
        }
        ExprKind::Unary { op: UnaryOp::BitNot, operand } => {
            wrapped(!folded_int(body, *operand, pointer_bits, consts, stops)?)
        }
        // Another constant's, and a character's, only for an object C sets before the program
        // starts ([`initializer`]).
        ExprKind::Const(_) | ExprKind::AssocConst { .. } => {
            let (value, x) = storage::constant_value(consts?, body, e)?;
            (value.ty(x) == &ex.ty)
                .then(|| folded_int(value, x, pointer_bits, consts, stops))
                .flatten()
        }
        ExprKind::Cast { operand, .. } => match body.expr(*operand).ty {
            Ty::Char => match body.expr(*operand).kind {
                ExprKind::Char(c) if consts.is_some() => wrapped(c as i128),
                _ => None,
            },
            Ty::Int(_) | Ty::IntLit => {
                wrapped(folded_int(body, *operand, pointer_bits, consts, stops)?)
            }
            _ => None,
        },
        ExprKind::Binary { op, lhs, rhs } => {
            let Ty::Int(i) = ex.ty else { return None };
            let (a, b) = (
                folded_int(body, *lhs, pointer_bits, consts, stops)?,
                folded_int(body, *rhs, pointer_bits, consts, stops)?,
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
            match op {
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul => summed(v),
                _ => wrapped(v),
            }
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
        let Expr::Init(member, value) = p else { return None };
        let ok = if i == 0 { member == ".tag" } else { member.starts_with(".u.v") };
        let reads_place = value
            .text()
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .any(|w| w == root);
        if !ok || reads_place {
            return None;
        }
        let target = member.split('.').filter(|f| !f.is_empty()).fold(place.clone(), Expr::field);
        stores.push(Stmt::Assign { place: target, op: "=", value: (**value).clone() });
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
        _ => folded_int(body, e, bits, Some(hir), false).map(|v| int_literal(v, &ex.ty).text()),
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
    body.block(body.root).stmts.last().is_some_and(|last| never_ends(body, *last))
}

/// Whether nothing after `s` runs: an expression of type `!`, or a `loop` no `break` leaves.
fn never_ends(body: &Body, s: StmtId) -> bool {
    match &body.stmt(s).kind {
        dz_hir::StmtKind::Expr(e) => matches!(body.ty(*e), Ty::Never),
        dz_hir::StmtKind::While { forever, .. } => *forever,
        _ => false,
    }
}

/// The C name of a function's hidden result placement: where its caller wants its result
/// built (spec §14.6, T-0117 stage 2).
const RESULT_PLACEMENT: &str = "dz_result";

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

/// The C name of the two regions the local `l` uses in turn (T-0398).
fn turn_name(l: LocalId) -> String {
    format!("dz_turn{}", l.index())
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
