//! Checking function bodies: statements, expressions, and the rules of spec §9–§11.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use dz_ast::*;
use dz_diag::{codes, Diagnostic};
use dz_hir::{self as hir, BlockId, BodyOwner, LocalId, LocalKind, StmtId};
use dz_resolve::{SymbolId, SymbolKind};
use dz_span::Span;

use crate::build::{BodyBuilder, Checked, CheckedBlock};
use crate::constants::{int_limit, Const};
use crate::impls::might_overlap;
use crate::ty::{self, assignable, join, FnKills, IntTy, MainThread, Ty};
use crate::{
    decode_raw_string_literal, decode_string_literal, parse_float_literal, parse_int_literal,
    type_name, Ctx, FnSig, ForeignUnsafe, ImplSig, ItemSig, ParamDef, TraitRef,
};

mod access;
mod aggregates;
mod args;
mod array_eq;
mod calls;
mod closures;
mod coerce;
mod collections;
mod conformance;
mod decls;
mod events;
mod exprs;
mod field_for;
mod for_loop;
mod format;
mod function;
mod generics;
mod habits;
mod literals;
mod main_thread;
mod older;
mod operator_traits;
mod operators;
mod or_clause;
mod overloads;
mod packs;
mod parallel;
mod parallel_for;
mod parallel_into;
mod paths;
mod patterns;
mod places;
mod stmts;
mod tagged;
mod trait_calls;

use self::args::{paired_args, renamed_positional};
use self::calls::is_source_location;
use self::coerce::view_pointer;
use self::conformance::{check_impl, check_overrides, report_duplicate_methods};
pub(crate) use self::decls::{function_body, item};
use self::format::format_literal;
use self::function::{
    default_ctor, has_default_built, refuse_read_before_given, warn_saved_references,
};
pub(crate) use self::generics::instantiate_self;
use self::generics::{pointee, spread, unify, value_params};
use self::literals::{default_literal, report_literals_past_type, report_nothing_as_a_value};
use self::or_clause::fallible_result;
use self::places::{read_only_view, unnamed_in_c};
use self::stmts::{needs_context, ArmEnd};

#[derive(Clone)]
struct Local {
    ty: Ty,
    mutable: bool,
    slot: Slot,
}

/// What an in-scope name denotes once it is resolved.
///
/// A method body sees its own fields unqualified (spec §7.3), so not every name in scope
/// is a variable. Recording which is which here is what stops the HIR from turning a field
/// into a local that codegen would then emit as an undeclared identifier.
#[derive(Clone, Copy)]
enum Slot {
    Local(LocalId),
    /// A field of `self`, by index into the type's declaration order.
    SelfField {
        index: usize,
    },
    /// Inside a closure, a name of the body around it: entry `k` of the innermost
    /// closure's [`ClosureFrame::sources`], captured by reference where it is used (spec
    /// §7.8).
    Capture(usize),
    /// A `#for`'s field, entry `i` of [`Body::field_vars`]: no value, and so in no closure's
    /// environment either (spec §13.6).
    Field(usize),
}

/// What is done with a C union's member, which decides whether reading it is `unsafe` (spec
/// §15.2, T-0380).
///
/// It is said of an expression by whoever checks it, never found by comparing spans: a
/// `switch` on `o.v` gave the member it read `o.v`'s span, so `o.v` itself was taken for the
/// one its tag vouched for (T-1181), and every token a macro writes has the same span.
#[derive(Clone, Copy, Default)]
enum MemberUse {
    /// Its value is taken, whole.
    #[default]
    Read,
    /// It is assigned: writing one is safe whatever its type.
    Written,
    /// Only a part of it is named, `u.key` in `u.key.code`, and that part is asked instead.
    Into,
    /// A `switch` on a type with a tag reads it, as the tag says: this member and those it is
    /// in, this many in all, are vouched for, and what holds them is read as any place is.
    Vouched(usize),
}

/// An `or { … }` clause being checked: whether it says `ignore`, and the first `return` in
/// it, which is how it drops an `Error` it neither binds nor ignores (spec §9.5, D-0019).
#[derive(Default)]
struct OrBlock {
    ignored: bool,
    returns: Option<Span>,
}

/// A closure being checked (spec §7.8): what each name around it is, and the body it is
/// written in, whose arena is set aside until the closure's own is finished.
struct ClosureFrame {
    sources: Vec<CaptureSource>,
    parent: BodyBuilder,
    /// The number of the body around it ([`Body::at`]).
    at: u32,
}

/// A local, with the number of the body it is of: a closure's are numbered from 0, as those of
/// the body around it are, and what is remembered of either is kept side by side (T-1367).
type OwnLocal = (u32, LocalId);

/// A name the closure may capture, as the body around it has it.
struct CaptureSource {
    name: String,
    slot: Slot,
    ty: Ty,
    /// Where the name is bound, which the capture's parameter takes as its own, so that
    /// going to its definition from inside the closure reaches the binding. A field of
    /// `self` has none in the body; its capture is where it is first used.
    span: Option<Span>,
}

struct Body<'a, 'c> {
    cx: &'c mut Ctx<'a>,
    /// How many diagnostics there were before this body's.
    diags_from: usize,
    /// The variables a write to was refused, each with where the first was.
    read_only_said: Vec<(OwnLocal, Span)>,
    /// The variables a `let mut at = self` made, each the value and no reference to it.
    made_of_self: Vec<OwnLocal>,
    /// How a `let` that holds a `&` would hold a `&mut`, for the help of a write through it.
    lent: HashMap<OwnLocal, String>,
    /// The number of the body being checked, the function's or a closure's in it, and the last one
    /// given out.
    at: u32,
    last_at: u32,
    scopes: Vec<HashMap<String, Local>>,
    /// Which set of names is in scope, a number no other set has: another after each binding,
    /// and the one before again once a scope closes.
    env: u32,
    /// The numbers of the scopes around, and the last one given out.
    envs: Vec<u32>,
    last_env: u32,
    /// The type each expression with others in it was found to have, checked quietly
    /// (`expr_quiet`), by the names it was checked among, where it is in memory and its span.
    quiet_types: HashMap<(u32, *const Expr, u32, u32), Ty>,
    /// The enclosing function's return type, for `return` and `try`.
    ret: Ty,
    self_ty: Option<SymbolId>,
    /// Whether the enclosing signature is `!->`, which is what decides where a failure
    /// can be propagated to (spec §9.5).
    fallible: bool,
    /// Whether the expression being checked is a whole statement. `or ignore` produces
    /// nothing, so it is legal only here — and an expected type is not the signal, since
    /// `let v = f()` and a bare `f()` both arrive with no expectation.
    stmt_position: bool,
    /// For each `if` or `switch` being checked for its value with no type to go by, the
    /// `none` arms still waiting for one: `if alive { 100 } else { none }` learns that the
    /// `none` is an `i32?` only from its sibling (spec §9.1, 18.53).
    pending_nones: Vec<Vec<(hir::ExprId, Span)>>,
    /// Whether the expression about to be checked is the value of an arm in `pending_nones`,
    /// so its `none`s may wait with that arm's. Taken on entry to [`Self::expr_inner`]: anything
    /// else, an operand or a `let`'s value, is typed on its own (T-1115).
    arm_value: bool,
    /// Whether the expression about to be checked gives something its own type, so a `const &str`
    /// is told of as one. Taken on entry to [`Self::expr`]; see [`Self::own_expr`].
    keeps_static: bool,
    /// Whether it is a place that a `&mut` is made to, which is told of as what it is: what is
    /// written there is read back as that. Taken on entry to [`Self::expr`] too.
    lends_place: bool,
    /// The locals `if let` bound, so a write to one is explained as an `if let`'s, not a
    /// loop's (spec §9.4).
    if_let_bindings: Vec<OwnLocal>,
    /// The locals whose type is §2.5's default for an untyped literal, `let k = 7` and
    /// `for t in 1..20`, so a use that wants another number can say where to write it
    /// (T-0475).
    literal_typed: HashMap<OwnLocal, LiteralTyped>,
    /// What an earlier check of this body found for its literal-typed bindings, by the
    /// literal's span: the type the first use that wants one wants, and that use (§2.5,
    /// T-0475). The literal is checked as that type, as if it were written there.
    literal_types: HashMap<(u32, u32), (Ty, Span)>,
    /// Each `let x = r` with no type written, where `r` is a local `&mut` to plain data:
    /// `x`, `r`, and the `let`'s span, for [`warn_saved_references`] (T-0760).
    ref_copies: Vec<(OwnLocal, hir::LocalId, Span)>,
    /// Uses of a literal-typed binding that want a number type: where, and which.
    literal_wants: Vec<(OwnLocal, Span, Ty)>,
    /// `t + 1`, arithmetic of literal-typed bindings and literals alone, by its span, with
    /// the bindings it reads: a type wanted of it is wanted of them.
    operand_reads: HashMap<(u32, u32), Vec<OwnLocal>>,
    /// Inside a constructor's `: Base(…)`, which runs before the constructor has begun,
    /// so there is nothing yet to `return` from (spec §7.3).
    in_base_init: bool,
    /// Inside a parameter's default, which each caller fills in, so `#placement` there
    /// would be the caller's (spec §12.7, §14.6).
    in_param_default: bool,
    self_mutable: bool,
    /// The `self` parameter's local, for expanding unqualified field access.
    self_local: Option<LocalId>,
    /// How many `unsafe` blocks enclose the expression being checked. An `unsafe fn`'s body
    /// starts at zero, like any other (spec §5.2, T-0613).
    unsafe_depth: u32,
    /// Whether the body checked is an `unsafe fn`'s, for the note on what that `unsafe`
    /// means.
    in_unsafe_fn: bool,
    /// Set while checking what is indexed, iterated, or asked for its `.len`/`.ptr` — the
    /// places that reach *into* a sequence rather than take it as a value. An imported C
    /// array member may only be used there, since C++ cannot copy one (spec §15.2).
    reaching_into: bool,
    /// The span of a call's callee while it is checked, when that callee is `x.name`: a name
    /// no field or method has is then a method the type lacks, and is said as one (T-0454).
    method_callee: Option<Span>,
    /// The span of a `for`'s head while it is checked, when that head may be a range with no
    /// end: the one place one counts, until the body leaves (spec §10.4, T-0051).
    endless_head: Option<Span>,
    /// What is done with the member the next expression checked is, where it is one. Set just
    /// before that expression is checked, and taken on entry to [`Self::expr_inner`], so it is
    /// never of anything inside.
    member_use: MemberUse,
    /// Spans `require_unsafe` has reported. One missing `unsafe` around
    /// `construct(m_data[i], v)` is one mistake, not one per operation inside it.
    unsafe_reported: Vec<Span>,
    /// What `Self` and `self` are in an implementation's method: the type implemented for,
    /// which need not be a struct (`impl Inspect for f32`) — spec §7.6. `self_ty` is then
    /// the struct only when the implementation may see its private members.
    self_full: Option<Ty>,
    /// The type `self` was bound with, for an unqualified field's base.
    self_local_ty: Option<Ty>,
    /// The loops enclosing the expression being checked, innermost last, for `break` and
    /// `continue` and the labels they name (spec §10.2).
    loops: Vec<LoopFrame>,
    next_loop: u32,
    /// In a view struct's constructor, the reference fields its opening statements have yet
    /// to bind, by index and name (spec §6.7). Empty everywhere else.
    unbound: Vec<(usize, String)>,
    /// Set by a generic call's inference for the closure argument it probes next: its result,
    /// where none is written, is the type its body returns (spec §7.8, §8.1). Taken by that
    /// closure, so a closure inside it is not affected.
    closure_ret_from_body: bool,
    /// In a closure whose result comes from its body, the types its `return`s give.
    body_returns: Option<Vec<Ty>>,
    /// Set in a closure with no result type written and none wanted of it, which so returns nothing;
    /// `true` once a `return` with a value in it was reported (T-1399).
    ret_unsaid: Option<bool>,
    /// What this body does outside `unsafe` that needs the main thread, and why, in
    /// order: held to the function's `#[main_thread]` when it ends (spec §22.5).
    main_thread_needs: Vec<(Span, String)>,
    /// The call of a `parallel` block being checked, by its span: what it needs of the main
    /// thread itself, as opposed to what its arguments need, is the block's error, since it
    /// runs on another thread (spec §22.3). Inside `unsafe` too, which vouches for statics,
    /// never for which thread a function runs on.
    parallel_call: Option<Span>,
    /// What that call needs of the main thread, and why.
    parallel_needs: Vec<(Span, String)>,
    /// The `let`s of the `parallel` block just checked, which the block around it places
    /// after the block's statement (spec §22.3, T-0267).
    parallel_after: Vec<hir::StmtId>,
    /// The `let` of a `parallel(n)`'s number, which the block around it puts before the statement.
    parallel_before: Option<hir::StmtId>,
    /// Set while the statement a `defer` runs at scope exit is checked: a `parallel` block
    /// there binds nothing, since nothing after it could read a result (spec §22.3).
    ///
    /// It is the number of loops open where that `defer` is, so a `break` out of one of them,
    /// or any `return`, is known to leave it (spec §10.5, D-0184).
    deferred: Option<usize>,
    /// The first node built for each spread of a tuple holding a pack, by the body it is in and
    /// the spread's span:
    /// the rest of its elements are `SpreadRest`s of it, so the tuple is taken once (§8.7).
    spread_leads: HashMap<(u32, u32, u32), hir::ExprId>,
    /// The `parallel for` loops enclosing what is being checked, innermost last: what a
    /// pass may touch outside its loop (spec §22.3).
    parallel_loops: Vec<parallel_for::ParallelLoop>,
    /// Each local bound once to a closure: whether that
    /// closure writes what it captures, which a pass of a `parallel for` using the local
    /// would do on every pass at once (spec §22.7, T-0470).
    closure_locals: HashMap<OwnLocal, bool>,
    /// Each closure built, by the body it is in and its node: whether it writes
    /// what it captures.
    closure_writes: HashMap<(u32, hir::ExprId), bool>,
    /// Whether the statement about to be checked is still among the constructor's opening
    /// ones, where `m_map = map` binds a reference field rather than writing through it.
    binding_prefix: bool,
    /// The fields of `self`, under `&self`, whose `&mut` or `[]mut` type reads as `&` or
    /// `[]`: nothing reachable through a `&` is written (spec §5.2, D-0096).
    read_only_fields: Vec<String>,
    /// Field accesses typed `&` where the field is a `&mut`, because they were reached
    /// through a `&`: what the help for writing through one points at.
    read_only_views: HashSet<Span>,
    /// The closures being checked, innermost last (spec §7.8).
    closure_frames: Vec<ClosureFrame>,
    /// The `or { … }` clauses being checked, innermost last: what an `ignore` statement
    /// belongs to, and what a `return` inside one leaves by (spec §9.4, D-0019).
    or_blocks: Vec<OrBlock>,
    or_settled: or_clause::OrSettled,
    /// Set while a place's mutability is asked rather than needed: choosing between a
    /// method's `&self` and `&mut self` overloads writes nothing a closure captured.
    asking_mutability: bool,
    /// Whether an element of an array or a part of a tuple is what is being assigned: one that
    /// is a `&T` is then replaced, so it is as writable as what holds it (§5.2, T-0916).
    writing_part: bool,
    /// The `String` the `format!` checked next writes into, that of `out += format!(…)`, where it
    /// can (`append_format`, T-1539).
    format_into: Option<hir::ExprId>,
    /// The `#for` loops checked in this body so far, by the number their field's type has.
    field_vars: Vec<field_for::FieldVar>,
    hir: BodyBuilder,
}

/// One enclosing loop, while its body is checked.
struct LoopFrame {
    id: u32,
    label: Option<String>,
    /// A `break` or `continue` inside a nested loop names this one, so C++ needs a label.
    breaks: bool,
    continues: bool,
    /// Some `break` leaves this loop, from anywhere in it: a `loop` none leaves never ends
    /// but by `return` (spec §10.2, D-0102).
    left: bool,
    /// A `parallel for`, whose passes nothing may leave but by `continue` (spec §22.3).
    parallel: bool,
    /// A `#for`, which is no loop once it is written out: no jump leaves or restarts it
    /// (spec §13.6).
    fields: bool,
}

/// A local bound to a bare number, `let k = 7` or `for t in 1..20` (§2.5, T-0475): where the
/// number is, and the reads of the local, so a use that wants a number type can type it.
struct LiteralTyped {
    name: String,
    /// `7` or `1..20`, what had nothing beside it to type it.
    origin: Span,
    /// A range's, which takes an integer type only.
    suffix: bool,
    /// Every read of the local, by span: a probe checks an expression twice, so a set.
    reads: HashSet<(u32, u32)>,
    /// A read was reported wanting another type.
    mismatched: bool,
    /// The binding's type: §2.5's default, or what its first use wanted.
    ty: Ty,
    /// The first use that wants a type, where an earlier check found one: the binding has
    /// the type it wanted.
    from_use: Option<Span>,
}

impl<'a, 'c> Body<'a, 'c> {
    fn new(
        cx: &'c mut Ctx<'a>,
        self_ty: Option<SymbolId>,
        ret: Ty,
        owner: BodyOwner,
        span: Span,
    ) -> Body<'a, 'c> {
        let file = cx.file;
        let hir = BodyBuilder::new(owner, file, span, ret.clone());
        let diags_from = cx.diags.len();
        Body {
            cx,
            diags_from,
            read_only_said: Vec::new(),
            at: 0,
            last_at: 0,
            made_of_self: Vec::new(),
            lent: HashMap::new(),
            scopes: Vec::new(),
            env: 0,
            envs: Vec::new(),
            last_env: 0,
            quiet_types: HashMap::new(),
            ret,
            self_ty,
            fallible: false,
            stmt_position: false,
            pending_nones: Vec::new(),
            arm_value: false,
            keeps_static: false,
            lends_place: false,
            if_let_bindings: Vec::new(),
            literal_typed: HashMap::new(),
            literal_types: HashMap::new(),
            ref_copies: Vec::new(),
            literal_wants: Vec::new(),
            operand_reads: HashMap::new(),
            in_base_init: false,
            in_param_default: false,
            self_mutable: false,
            self_local: None,
            unsafe_depth: 0,
            in_unsafe_fn: false,
            reaching_into: false,
            method_callee: None,
            endless_head: None,
            member_use: MemberUse::Read,
            unsafe_reported: Vec::new(),
            self_full: None,
            self_local_ty: None,
            loops: Vec::new(),
            next_loop: 0,
            unbound: Vec::new(),
            closure_ret_from_body: false,
            body_returns: None,
            ret_unsaid: None,
            main_thread_needs: Vec::new(),
            parallel_call: None,
            spread_leads: HashMap::new(),
            parallel_needs: Vec::new(),
            parallel_after: Vec::new(),
            parallel_before: None,
            deferred: None,
            parallel_loops: Vec::new(),
            closure_locals: HashMap::new(),
            closure_writes: HashMap::new(),
            binding_prefix: false,
            read_only_fields: Vec::new(),
            read_only_views: HashSet::new(),
            closure_frames: Vec::new(),
            or_blocks: Vec::new(),
            or_settled: Default::default(),
            asking_mutability: false,
            writing_part: false,
            format_into: None,
            field_vars: Vec::new(),
            hir,
        }
    }

    /// Whether the place `base`, of type `base_ty`, is reached through a `&`, so a view's
    /// `&mut` field in it reads as `&` (spec §5.2). A reference or a slice says so in its
    /// type, which this rule has already made read-only wherever it applied; a value is as
    /// shared as whatever holds it, down to a local, or a field of a `&self`.
    fn reached_through_shared(&mut self, base: &Expr, base_ty: &Ty) -> bool {
        match base_ty {
            Ty::Ref { mutable, .. } | Ty::Slice { mutable, .. } => !mutable,
            // A raw pointer is written through only inside `unsafe`, which vouches for it.
            Ty::Ptr { .. } | Ty::OwnPtr { .. } => false,
            _ => match &base.kind {
                ExprKind::Path(p) if p.segments.len() == 1 => {
                    match self.local(&p.segments[0].name.name) {
                        Some(Local { slot: Slot::SelfField { .. }, mutable, .. }) => !mutable,
                        _ => false,
                    }
                }
                // A field or an element of a value is as shared as the value.
                ExprKind::Field { base: inner, .. } | ExprKind::Index { base: inner, .. } => {
                    let inner_ty = self.expr_quiet(inner);
                    self.reached_through_shared(inner, &inner_ty)
                }
                _ => false,
            },
        }
    }

    /// Spec §5.2: a raw-memory operation is allowed only inside `unsafe`. The compiler
    /// cannot see whether a pointer still points at something, so the programmer says so,
    /// in a place a reader — or `grep` — can find.
    fn require_unsafe(&mut self, span: Span, what: &str) {
        self.require_unsafe_because(
            span,
            what,
            "wrap it in `unsafe { … }` — nothing checks that the memory is still there. \
             To use a pointer safely, turn it into a reference once with `p or …` (spec §5.2)"
                .to_owned(),
        );
    }

    /// A call to an `unsafe fn`. An imported one says why it is unsafe and where to vouch
    /// for it, since the fix is usually one line in a recipe (spec §15.2).
    fn require_unsafe_call(&mut self, span: Span, sig: &FnSig, name: &str) {
        if !sig.is_unsafe {
            return;
        }
        match &sig.foreign_unsafe {
            None => self.require_unsafe(span, &format!("calling `unsafe fn {name}`")),
            Some(ForeignUnsafe::Unvouched { recipe }) => self.require_unsafe_because(
                span,
                &format!("calling `{name}`"),
                format!(
                    "`{name}` takes a pointer, and `[cpp.libs.{recipe}]` does not say which of \
                     the library's functions keep one past the call. Once you know, write \
                     `keeps = […]` in that recipe naming the ones that do, `keeps = []` if \
                     none do; or wrap this call in `unsafe {{ … }}` (spec §15.2)"
                ),
            ),
            Some(ForeignUnsafe::Keeps { recipe }) => self.require_unsafe_because(
                span,
                &format!("calling `{name}`"),
                format!(
                    "`[cpp.libs.{recipe}]` lists `{name}` in `keeps`: it holds a pointer past \
                     the call, and nothing checks that what it points at lives that long. \
                     Wrap the call in `unsafe {{ … }}` (spec §15.2)"
                ),
            ),
        }
    }

    fn require_unsafe_because(&mut self, span: Span, what: &str, help: String) {
        if self.unsafe_depth > 0 {
            return;
        }
        let nested = |a: &Span, b: &Span| a.start <= b.start && b.end <= a.end;
        if self.unsafe_reported.iter().any(|s| nested(s, &span) || nested(&span, s)) {
            return;
        }
        self.unsafe_reported.push(span);
        let mut d =
            dz_diag::Diagnostic::error(codes::UNSAFE_OPERATION, format!("{what} is unsafe"))
                .at(self.cx.file, span, "outside an `unsafe` block")
                .with_help(help);
        // Rust before edition 2024, and Dazzle before T-0613, made the whole body unsafe.
        if self.in_unsafe_fn {
            d = d.with_note(
                "this is inside an `unsafe fn`, whose body is checked like any other: the \
                 `unsafe` on its signature says what callers must uphold, and each unsafe \
                 operation in it is written in an `unsafe { … }` of its own (spec §5.2)",
            );
        }
        self.cx.diags.push(d);
    }

    /// `#placement`: where the value the function makes is placed — a constructor's own, or
    /// a function's result — or the heap where there is no placement (spec §12.7, §14.6). A
    /// `^mut Allocator`, read only in `unsafe`: what is allocated from it must be freed into
    /// it, and nothing checks that. Not a parameter's default, where it would be the
    /// caller's placement, handed to everything the function builds.
    fn placement(&mut self, span: Span) -> Ty {
        if self.in_param_default {
            self.cx.error_help(
                codes::PLACEMENT_DEFAULT,
                span,
                "`#placement` cannot be a parameter's default",
                "each caller would fill in its own placement here",
                "read `#placement` in the body, where it is where this function's own value \
                 goes (spec §14.6)",
            );
            return Ty::Error;
        } else if !self.cx.ws.module(self.cx.module).embedded {
            // The allocators are `std`'s own, so a program's container cannot take one
            // (T-0159).
            self.cx.error_help(
                codes::PLACEMENT_OUTSIDE_STD,
                span,
                "`#placement` is the standard library's",
                "an allocator, which only `std`'s containers take",
                "the compiler places a program's values, `std`'s containers among them, so a \
                 container of a program's own holds them, a `List<T>` or a `Box<T>`; one that \
                 wants raw memory takes it from C, importing `malloc` and `free` from \
                 `stdlib.h` with a recipe (spec §14.6, §15.1)",
            );
            return Ty::Error;
        } else {
            self.require_unsafe(span, "`#placement`");
        }
        match self.cx.prelude_decl("Allocator", SymbolKind::Trait) {
            Some(a) => Ty::ptr(true, Ty::plain(a)),
            None => Ty::Error,
        }
    }

    /// Register a body that is one expression: a `const` initialiser or a field default.
    fn finish_value(mut self, span: Span, value: Checked) {
        self.settle_main_thread_value();
        let stmt = self.hir.stmt(span, hir::StmtKind::Expr(value.id));
        let root = self.hir.block(span, vec![stmt]);
        self.finish(root);
    }

    /// `t` built at its default, when `t` has constructors: a call of the one that takes no
    /// arguments, as `t()` would be, so it runs, and is placed, as that call is (spec §6.2,
    /// D-0115). `let xs: List<u8>` is `List<u8>()`, and so is a field `items: List<u8>`
    /// left at its default. `None` for a type built from its fields' defaults.
    fn default_built(&mut self, t: &Ty, span: Span) -> Option<Checked> {
        // A type parameter's is built in each instance as its type's is, and placed: what
        // `take` leaves behind stays in the home of what it empties (T-0566).
        if let Ty::Param(_) = t {
            return Some(self.hir.expr(span, t.clone(), hir::ExprKind::Defaults));
        }
        // A tuple's parts are each built as a `let` of their type is (T-0798), and one that
        // is plain is its zero.
        if let Ty::Tuple(parts) = t {
            if !has_default_built(self.cx, t, self.self_ty) {
                return None;
            }
            let mut vals = Vec::with_capacity(parts.len());
            for p in parts {
                vals.push(match self.default_built(p, span) {
                    Some(c) => c.id,
                    None => self.hir.expr(span, p.clone(), hir::ExprKind::Defaults).id,
                });
            }
            return Some(self.hir.expr(span, t.clone(), hir::ExprKind::Tuple(vals)));
        }
        let Ty::Named { sym, args } = t else { return None };
        let Some(index) = default_ctor(self.cx, t, self.self_ty) else {
            // One with no constructors, and a field of a struct's type, is `T{}`: each field
            // at its default, built where the literal is placed (T-0398).
            if !default_literal(self.cx, t) {
                return None;
            }
            let n = self.cx.table.struct_sig(*sym)?.fields.len();
            let kind = hir::ExprKind::StructLit { ty: *sym, fields: vec![None; n] };
            return Some(self.hir.expr(span, t.clone(), kind));
        };
        let sig = self.cx.table.struct_sig(*sym)?.ctors[index].clone();
        let sig = self.cx.instantiate_sig(*sym, args, &sig);
        let name = self.cx.res.symbol(*sym).name.clone();
        let args = self.check_args(&sig, &[], span, &name);
        let callee = hir::Callee::Ctor { owner: *sym, index };
        Some(self.hir.expr(span, t.clone(), hir::ExprKind::Call { callee, args }))
    }

    /// Register the finished body. Called once per body, at the end of checking it. Gives
    /// back the types literal-typed bindings take from their uses, for a check again.
    fn finish(self, root: BlockId) -> Vec<((u32, u32), (Ty, Span))> {
        let retypes = self.literal_retypes();
        let fallible = self.fallible;
        let copies = self.copies_here();
        report_literals_past_type(self.cx, &self.hir);
        report_nothing_as_a_value(self.cx, &self.hir);
        let mut body = self.hir.finish(root, fallible);
        warn_saved_references(self.cx, &body, &copies);
        refuse_read_before_given(self.cx, &body);
        places::refuse_addresses(self.cx, &body);
        // Values move by default: the moves the source no longer spells are written into
        // the tree here, before flow, placement or codegen read it (D-0106).
        crate::moves::insert(&mut body, &self.cx.table);
        crate::lift::lift(&mut body, &self.cx.table);
        self.cx.hir.push(body);
        retypes
    }

    fn push(&mut self) {
        self.scopes.push(HashMap::new());
        self.envs.push(self.env);
        self.new_env();
    }

    fn pop(&mut self) {
        self.scopes.pop();
        self.env = self.envs.pop().unwrap_or(0);
    }

    /// The names in scope are not what they were.
    fn new_env(&mut self) {
        self.last_env += 1;
        self.env = self.last_env;
    }

    fn bind(&mut self, name: &str, ty: Ty, mutable: bool, kind: LocalKind, span: Span) -> LocalId {
        let id = self.hir.local(name, ty.clone(), mutable, span, kind);
        self.new_env();
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_owned(), Local { ty, mutable, slot: Slot::Local(id) });
        }
        id
    }

    /// Bring a field of `self` into scope unqualified (spec §7.3).
    fn bind_self_field(&mut self, name: &str, ty: Ty, mutable: bool, index: usize) {
        self.new_env();
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_owned(), Local { ty, mutable, slot: Slot::SelfField { index } });
        }
    }

    fn local(&self, name: &str) -> Option<&Local> {
        self.scopes.iter().rev().find_map(|s| s.get(name))
    }

    /// [`Ctx::const_of`] inside a body, where a local is not the constant whose name it
    /// takes: `5 / N` of a parameter `N` was refused beside a `const N = 0` (T-0949).
    fn constant(&mut self, e: &Expr, want: Option<&Ty>) -> Option<Const> {
        fn names_a_local(cx: &Body<'_, '_>, e: &Expr) -> bool {
            let in_block = |b: &Block| {
                b.stmts.iter().any(|s| match &s.kind {
                    StmtKind::Expr(x) => names_a_local(cx, x),
                    _ => false,
                })
            };
            match &e.kind {
                ExprKind::Unary { operand, .. } => names_a_local(cx, operand),
                ExprKind::Binary { lhs, rhs, .. } => {
                    names_a_local(cx, lhs) || names_a_local(cx, rhs)
                }
                ExprKind::Cast { expr, .. } => names_a_local(cx, expr),
                ExprKind::Field { base, .. } => names_a_local(cx, base),
                // `N.wrapping_add(1)`, whose callee is a field of `N`.
                ExprKind::Call { callee, args } => {
                    names_a_local(cx, callee) || args.iter().any(|a| names_a_local(cx, a))
                }
                ExprKind::If(i) => {
                    names_a_local(cx, &i.cond)
                        || in_block(&i.then)
                        || i.else_branch.as_ref().is_some_and(|x| names_a_local(cx, x))
                }
                ExprKind::Block(b) => in_block(b),
                ExprKind::Path(p) => {
                    matches!(&p.segments[..], [one] if cx.local(&one.name.name).is_some())
                }
                _ => false,
            }
        }
        if names_a_local(self, e) {
            return None;
        }
        let want = want.map(|t| self.subst(t));
        self.cx.const_of(e, want.as_ref())
    }

    /// The integer `e` is where it is a constant, wanted as a `want`.
    fn const_int(&mut self, e: &Expr, want: Option<&Ty>) -> Option<i128> {
        match self.constant(e, want)? {
            Const::Int(v, _) => Some(v),
            _ => None,
        }
    }

    /// The field of `self` an assignment's target names, `m_map` or `self.m_map`.
    fn self_field_target(&self, target: &Expr) -> Option<usize> {
        let single = |p: &Path| match &p.segments[..] {
            [seg] if seg.generics.is_empty() => Some(seg.name.name.clone()),
            _ => None,
        };
        match &target.kind {
            ExprKind::Path(p) => match self.local(&single(p)?)?.slot {
                Slot::SelfField { index } => Some(index),
                _ => None,
            },
            ExprKind::Field { base, name, .. } => {
                let ExprKind::Path(p) = &base.kind else { return None };
                let local = self.local(&single(p)?)?;
                match (local.slot, self.self_local) {
                    (Slot::Local(id), Some(me)) if id == me => {
                        self.unbound.iter().find(|(_, n)| *n == name.name).map(|(i, _)| *i)
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// `m_map = map` among a view struct's constructor's opening statements binds the
    /// reference field, where any later assignment writes through it (spec §5.2, §6.7).
    /// `None` when `target` is not a reference field still to be bound, which ends the
    /// opening statements.
    fn bind_ref_field(&mut self, target: &Expr, value: &Expr) -> Option<hir::StmtKind> {
        let index = self.self_field_target(target)?;
        let at = self.unbound.iter().position(|(i, _)| *i == index)?;
        let (_, name) = self.unbound.remove(at);
        let t = self.expr_inner(target, None);
        let v = self.expr(value, Some(&t.ty));
        self.expect(&t.ty, &v.ty, value.span);
        // `m_first = &m_items[0]` would refer into the struct itself, which a copy or a
        // move leaves behind.
        if let ExprKind::Ref { expr, .. } = &value.kind {
            let mut root = &**expr;
            while let ExprKind::Field { base, .. } | ExprKind::Index { base, .. } = &root.kind {
                root = base;
            }
            let own = match &root.kind {
                ExprKind::Path(p) if p.segments.len() == 1 => {
                    let n = &p.segments[0].name.name;
                    match self.local(n).map(|l| l.slot) {
                        Some(Slot::SelfField { .. }) => true,
                        Some(Slot::Local(id)) => Some(id) == self.self_local,
                        _ => false,
                    }
                }
                _ => false,
            };
            if own {
                self.cx.error_help(
                    codes::REF_FIELD_UNBOUND,
                    value.span,
                    format!("`{name}` cannot refer into the struct that holds it"),
                    "refers into `self`",
                    "a copy or a move of the struct would leave it referring to the old one; \
                     bind it to something the struct views (spec §6.7)",
                );
            }
        }
        Some(hir::StmtKind::Assign { target: t.id, op: AssignOp::Assign, value: v.id, bind: true })
    }

    /// `Self` means the enclosing type.
    /// Replace `Self` with the type whose body this is.
    ///
    /// Total over the type tree, so `Self` is replaced wherever it sits — `[]Self`,
    /// `Buffer<Self>`, `(Self, i32)`. A generic parameter is *not* substituted here: inside
    /// the body that declares it, `T` is a type in its own right (spec §8.1), and replacing
    /// it is monomorphization's job.
    fn subst(&self, t: &Ty) -> Ty {
        let rc = |x: &Arc<Ty>| Arc::new(self.subst(x));
        match t {
            Ty::SelfTy => match (&self.self_full, self.self_ty) {
                (Some(t), _) => t.clone(),
                (None, Some(s)) => self.cx.self_type_of(s),
                (None, None) => Ty::Error,
            },
            Ty::Ptr { mutable, inner } => Ty::Ptr { mutable: *mutable, inner: rc(inner) },
            Ty::OwnPtr { mutable, inner } => Ty::OwnPtr { mutable: *mutable, inner: rc(inner) },
            Ty::Ref { mutable, inner } => Ty::Ref { mutable: *mutable, inner: rc(inner) },
            Ty::Optional(i) => Ty::Optional(rc(i)),
            Ty::Fallible(i) => Ty::Fallible(rc(i)),
            Ty::Range(i) => Ty::Range(rc(i)),
            Ty::Array { len, elem } => Ty::Array { len: *len, elem: rc(elem) },
            Ty::Slice { mutable, elem } => Ty::Slice { mutable: *mutable, elem: rc(elem) },
            Ty::Tuple(parts) => Ty::Tuple(parts.iter().map(|p| self.subst(p)).collect()),
            Ty::Named { sym, args } => {
                Ty::Named { sym: *sym, args: args.iter().map(|a| self.subst(a)).collect() }
            }
            Ty::Fn { params, ret, kills, main_thread, is_unsafe, view } => Ty::Fn {
                params: params.iter().map(|p| self.subst(p)).collect(),
                ret: rc(ret),
                kills: kills.clone(),
                main_thread: *main_thread,
                is_unsafe: *is_unsafe,
                view: *view,
            },
            Ty::Assoc(p) => self.cx.table.normalize(&Ty::Assoc(Arc::new(ty::Proj {
                on: self.subst(&p.on),
                trait_sym: p.trait_sym,
                trait_args: p.trait_args.iter().map(|a| self.subst(a)).collect(),
                name: p.name.clone(),
            }))),
            other => other.clone(),
        }
    }
}

pub(crate) fn plural(n: usize, word: &str) -> String {
    if n == 1 {
        word.to_owned()
    } else {
        format!("{word}s")
    }
}
