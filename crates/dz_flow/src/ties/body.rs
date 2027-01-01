//! Structured, per-function tie analysis (spec §6.7).
//!
//! A reference remembers both its logical target and the tie keeping its address valid.
//! For `&xs[i]` these differ: the target is `xs[*]`, but its address is in `xs@items`.
//! A later view of the element's owned allocation follows the target, not that address.

mod behind;
mod calls;
mod elements;
mod exprs;
mod guards;
mod handles;
mod homes;
mod kills;
mod lent;
mod loops;
mod moves;
mod parallel;
mod places;
mod regions;
mod replaced;
mod stmts;
mod stored;
mod views;

pub use replaced::unguarded;
use replaced::{GuardWatch, Guarding};

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use dz_ast::TiePath;
use dz_check::{FnSig, ItemSig, TypeTable};
use dz_hir::ty::{self, Ty};
use dz_hir::{self as hir, BlockId, Body, BodyOwner, Callee, ExprId, LocalId, StmtId};
use dz_project::ModuleId;
use dz_resolve::{Resolution, SymbolId};
use dz_span::{FileId, Span};

use crate::drop_points::DropPoints;
use crate::placement::Staying;
use crate::thread_reads::{At, InFile, Target};

pub(super) use behind::{as_a_clause_says, is_behind_a_field, says_what_is_behind};
use lent::Lent;

use super::{static_of, Bindings, Index, Mismatch, ParameterTie, Place, ReturnTie, Step};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KillKind {
    Call,
    Assign,
    Move,
    Drop,
    /// A pointer given to a C function that frees it, by the recipe's `frees` (T-1145).
    Free,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BodyKill {
    pub place: Place,
    /// The operation in this body, never the callee's declaration.
    pub span: Span,
    pub kind: KillKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvalidUse {
    pub span: Span,
    pub tie: Place,
    pub killed: BodyKill,
    /// A loop's next pass over its container, rather than a use the program writes: the
    /// iterator `for` keeps reads the memory a call in the body killed (spec §6.7).
    pub next_pass: bool,
    /// The implicit `drop` of a value that holds views, at the end of its scope or when it
    /// is assigned over: its `drop` may read them (spec §6.7, T-0127).
    pub by_drop: bool,
    /// The call the view came from, when its signature says no `in` and so tied it to
    /// everything under `tie`: an `in` there may be all this use needs (T-0308).
    pub unsaid: Option<Called>,
    /// What is used is still where it was, and may be used no more: it was got from the view
    /// struct at `tie`, whose `drop` gives that right back (spec §6.7, D-0226).
    pub guard: bool,
}

/// The function a call names, not the body it runs. A help names one where another clause
/// on it would mend a use: a function whose result is a view and whose signature says no
/// `in`, so the result is in its one view input whole (spec §6.7, T-0308), or one whose
/// `kills` clause says more than its body kills (D-0142).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Called {
    /// The function's symbol, or for a method the type it is written in.
    pub home: SymbolId,
    pub name: String,
    /// Which of the functions of that type and name: a constructor, or a trait
    /// implementation's method, beside an inherent one of the same name (T-0330, row 2).
    pub which: Which,
}

/// Which body a call of a type's function reaches, where its type and name do not say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Which {
    /// A free function, or a method or associated function written in the type.
    #[default]
    Plain,
    /// The type's constructor at this position (spec §7.2).
    Ctor(usize),
    /// The method of the `impl` at this position in the checker's table (spec §7.6).
    Impl(u32),
}

/// A call that may kill memory through one argument while another reaches it (spec §6.7,
/// D-0094 point 1): the callee was checked with its parameters taken as separate, so inside
/// it the other one dangles. `append_copy(&mut ys, &ys)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AliasedKill {
    /// The call.
    pub span: Span,
    /// What the call kills, in this body.
    pub killed: Place,
    /// The parameter the clause names it by: `self` for the receiver.
    pub through: String,
    /// The other parameter, which reaches it too.
    pub other: String,
    /// The other argument in this body; the receiver has none of its own.
    pub other_span: Option<Span>,
    /// It is killed through an `Rc` the function reaches, by its body, and not by a clause of
    /// its (D-0185): `through` is empty.
    pub by_handle: bool,
}

/// What [`AliasedKill::other`] says for a parameter of a function value, which has no name.
pub(crate) const NO_NAME: &str = "an argument";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvalidReturn {
    pub span: Span,
    /// Every place the signature's `in` names; one when elided.
    pub expected: Vec<Place>,
    /// For each of `expected`, whether the signature wrote it `@*`, anywhere under it.
    pub expected_anywhere: Vec<bool>,
    pub actual: Place,
    /// The view may be anywhere under `actual`, into what it owns, as a call's result of
    /// another type than its place is: `in actual` names only its own bytes, and `@*` says
    /// anywhere under it (D-0155, T-0635).
    pub anywhere: bool,
}

/// A view a view struct's constructor keeps in one of its fields, from one of its parameters
/// (spec §6.7, D-0155): kept rightly only where the parameter says `into @t` and `@t` names
/// that field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub span: Span,
    /// The parameter's index, not counting `self`.
    pub param: usize,
    pub field: String,
    /// Kept from memory the parameter owns, not its own bytes: an element of its list, its
    /// string's text. A caller ties the struct to the argument's own bytes, which a change
    /// to what it owns leaves alone, so no `into` keeps it.
    pub owned: bool,
}

/// Two calls of one `parallel` block reaching the same place, at least one of them writing
/// it: lent as `&mut`, or moved (spec §22.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParallelConflict {
    /// What both reach, `None` where the writer's argument points somewhere the analysis
    /// cannot follow, which may be anything the other call reaches.
    pub place: Option<Place>,
    /// Where what both reach is the value of an `Rc` of this type, which is every such
    /// value at once: any two may be one (spec §14.5, §22.4). `place` is then `None`.
    pub shared: Option<Ty>,
    /// The call that writes it, the argument it writes through, and whether that argument
    /// moves the place rather than lending it.
    pub writer: ExprId,
    pub writer_at: Span,
    pub writer_moves: bool,
    /// The other call, the argument that reaches the place, and whether it writes it too.
    pub other: ExprId,
    pub other_at: Span,
    pub other_writes: bool,
}

/// A call to a function that `lends` a parameter, given an argument there that another of
/// its arguments reaches: the function has another thread write the first while it may read
/// the second (spec §22.12, T-0268).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LentAlias {
    pub span: Span,
    /// The function called.
    pub callee: String,
    /// The parameter lent, and its argument; the receiver has no span of its own.
    pub lent: String,
    pub lent_at: Option<Span>,
    /// The other parameter, and its argument.
    pub other: String,
    pub other_at: Option<Span>,
    /// Where both reach the value of an `Rc` of this type, which may be any such value.
    pub shared: Option<Ty>,
}

/// What one argument of a call in a `parallel` block reaches, and whether it writes it.
#[derive(Clone, Debug)]
struct Access {
    place: Option<Place>,
    /// The value of every `Rc` of this type, which the argument reaches through one: `place`
    /// is then `None`, and the access meets every other that reaches an `Rc` of a type whose
    /// value may be the same (spec §22.4).
    shared: Option<Ty>,
    /// The birthplaces of the handles `shared` is reached through, when known: the access
    /// meets one of another birthplace in none (T-0543).
    births: Option<crate::births::BirthSet>,
    write: bool,
    /// The write is a move: the call is given the value, not lent it.
    moves: bool,
    /// What is reached may own memory from an allocator, which the call could grow.
    grows: bool,
    at: Span,
}

/// One input of a call, for [`Analysis::lent_apart`]: the parameter's position (`None` for
/// the receiver) and name, its argument, the places it reaches, and the `Rc`s it holds.
struct Input<'h> {
    index: Option<usize>,
    name: String,
    at: Option<Span>,
    places: Vec<Place>,
    held: &'h [Ty],
}

/// The `Rc` types a call's receiver and each of its arguments reach, through fields and type
/// arguments: what each may reach of a value an `Rc` holds (spec §14.5).
#[derive(Default)]
struct Handles {
    receiver: Vec<Ty>,
    params: Vec<Vec<Ty>>,
}

/// [`TypeTable::handles_reached`], kept with the table for each struct or union instance: it
/// is asked of every argument of every call each walk makes, and walks the type's fields
/// each time (T-0291). Any other type is a reference to one, or answered as it comes.
/// The fields a place goes through before its first step of another kind: what placement
/// can compare with where a value is stored (T-0529).
fn leading_fields(steps: &[Step]) -> Vec<String> {
    steps
        .iter()
        .map_while(|s| match s {
            Step::Field(f) => Some(f.clone()),
            _ => None,
        })
        .collect()
}

/// [`leading_fields`] of a path as a signature writes it, `w.names@items`.
fn check_fields(steps: &[dz_check::ties::Step]) -> Vec<String> {
    steps
        .iter()
        .map_while(|s| match s {
            dz_check::ties::Step::Field(f) => Some(f.clone()),
            _ => None,
        })
        .collect()
}

fn handles_reached(table: &TypeTable, ty: &Ty) -> Vec<Ty> {
    let named = match ty {
        Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => &**inner,
        other => other,
    };
    let Ty::Named { sym, args } = named else { return table.handles_reached(ty) };
    let Some(known) = table.kept::<KnownHandles>() else { return table.handles_reached(ty) };
    if let Some((_, found)) =
        known.0.borrow().get(sym).and_then(|l| l.iter().find(|(a, _)| a == args))
    {
        return found.clone();
    }
    // Not borrowed while finding.
    let found = table.handles_reached(named);
    known.0.borrow_mut().entry(*sym).or_default().push((args.clone(), found.clone()));
    found
}

/// [`handles_reached`]'s answers, by symbol and type arguments. `Ty` has no hash, so a
/// symbol's instances are a short list.
#[derive(Default)]
struct KnownHandles(std::cell::RefCell<HashMap<SymbolId, Vec<HandlesOf>>>);

/// One instance's type arguments, and the `Rc` types it reaches.
type HandlesOf = (Vec<Ty>, Vec<Ty>);

/// What an argument of `ty` reaches through the `Rc`s and `Weak`s in it, one access for each
/// type of value: the place every `Rc` of that type stands for (spec §14.5, §22.4).
fn handles(table: &TypeTable, ty: &Ty, write: bool, at: Span) -> Vec<Access> {
    table
        .handles_reached(ty)
        .into_iter()
        .map(|rc| Access {
            place: None,
            shared: Some(rc),
            births: None,
            write,
            moves: false,
            grows: false,
            at,
        })
        .collect()
}

/// Whether what a value of `ty` reaches may own memory from an allocator, so a call given it
/// could grow it: a `List`, a struct holding one, a type parameter; not an `i32` (spec
/// §22.12). A view taken by value is counted, since what it views is not followed here.
fn may_grow(table: &TypeTable, ty: &Ty) -> bool {
    match ty {
        Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } => may_grow(table, inner),
        Ty::Slice { elem, .. } => may_grow(table, elem),
        t if super::given_views(t, table) => true,
        t => dz_check::ties::owns_memory(table, t),
    }
}

/// The reason a call is not followed when a raw pointer it kills through points at memory
/// the check cannot see; [`super::report`] gives it a help of its own (T-0678).
pub(crate) const RAW_POINTER_KILLED: &str =
    "a raw pointer is passed to a function that kills through it";

/// What is said of a view struct with a `drop` given by value to what lends from it, last (D-0226).
pub(crate) const GUARD_HANDED: &str = "by value and gives back what it got from it";

/// The reason where a result is `in` the homes of several parameters, which names no one place;
/// it has a help of its own too, since `in (a, b)` is what such a function means (T-1356).
pub(crate) const SEVERAL_HOMES: &str = "the result is in the `@home` of more than one parameter";

/// A boundary this implementation cannot yet model. In particular, an incomplete body
/// must never produce a fix claiming its clause can be removed or narrowed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Incomplete {
    pub span: Span,
    pub reason: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct BodyAnalysis {
    pub kills: Vec<BodyKill>,
    /// Views the body hands a list of views it was lent, by the parameter they view, or the
    /// static (T-1366), and the parameter holding the list, which its `sends` must say (T-0313).
    pub view_sends: Vec<(LocalId, LocalId, Span)>,
    /// Views of the body's own locals handed to a container of views it was lent, by the
    /// local, the parameter and where: each would dangle once the call returns (T-0313).
    pub view_escapes: Vec<(LocalId, LocalId, Span)>,
    /// What a constant or a default views and hands back that is gone by then: a value it
    /// computed (spec §5.3, T-0771).
    pub dying_views: Vec<Span>,
    /// The statics that own memory a constant or a default hands back a view of, and where: who
    /// leaves the field or the argument out is not told, and may clear it after (T-1366).
    pub default_views: Vec<(SymbolId, Span)>,
    /// The body is a default, or a closure in one: nothing names it where it runs, so it may
    /// kill no static (D-0270). Set by who asks for the report.
    pub in_default: bool,
    pub invalid_uses: Vec<InvalidUse>,
    /// A view struct with a `drop` given by value to a function whose result is `in` it, by where
    /// and its type (D-0226).
    pub guards_handed: Vec<(Span, Ty)>,
    pub aliased_kills: Vec<AliasedKill>,
    pub invalid_returns: Vec<InvalidReturn>,
    /// Each view a view struct's constructor keeps in a field, with the parameter it is of.
    pub kept: Vec<Kept>,
    /// Each view of a static such a constructor keeps, by the static and the field: no clause
    /// says it, so a caller would not know what may end it (T-1366).
    pub kept_statics: Vec<(SymbolId, String, Span)>,
    /// Where each view the body returns points, spelt as the ties that name it: what an
    /// `in` on its signature could say, when every return was followed (T-0308).
    pub returned: Vec<Place>,
    /// Those of [`Self::returned`] the view is anywhere under, not at: a result of a call
    /// that says `@*` or no `in`, which an `in` can only say as `@*` (T-0463).
    pub returned_anywhere: Vec<Place>,
    /// The functions with no `in` whose results the body returns: a clause read off them now
    /// is `@*`, and is the narrow one once they say theirs, so `dz fix` waits for them.
    pub returned_unsaid: Vec<Called>,
    /// What the body frees in the values of the `Rc`s it opens, by the `Rc`'s type and the
    /// path in its value; asked for by [`frees_through_rcs`] alone.
    pub shared_kills: Vec<(Ty, Vec<Step>)>,
    /// Only effects visible to callers, reduced to the narrowest set of paths.
    pub actual: Vec<Place>,
    /// In source-clause order, in the same coordinates as `actual`.
    pub declared: Vec<Place>,
    pub mismatches: Vec<Mismatch>,
    /// Where a kill may have been missed or widened, so the summary is not exact and the
    /// clause is not compared with it.
    pub incomplete: Vec<Incomplete>,
    /// Where a view could not be followed, so a use or a return went unchecked. This never
    /// hides a kill: every way a kill reaches unknown memory is `incomplete` instead.
    pub unchecked: Vec<Incomplete>,
    /// `p or …` or `if let … = p` outside `unsafe` on a pointer with no tie (T-0114, T-0126):
    /// the pointer, then what `unsafe { … }` would wrap — the whole `or`, or the `if let`'s
    /// operand alone, so its branches stay checked.
    pub untied_conversions: Vec<(Span, Span)>,
    /// A pointer of unknown provenance returned under a tie, outside `unsafe` (T-0114): the
    /// `return`, then the value.
    pub untied_returns: Vec<(Span, Span)>,
    /// A local a `return` handed to the caller whose memory a `defer` moves, frees or grows
    /// after it (spec §6.4, T-0945): the local, the `return`, and what the `defer` does.
    pub given_away: Vec<(LocalId, Span, Span)>,
    /// A call outside `unsafe` of a C or C++ function returning a reference into nothing but
    /// the raw pointers it was given (spec §15.2, T-0378).
    pub untied_references: Vec<Span>,
    /// Calls of one `parallel` block that reach one place, a write among them (§22.3).
    pub parallel_conflicts: Vec<ParallelConflict>,
    /// The locals whose memory this body lets another thread change: written by a call in a
    /// `parallel` block, or given to a function that `lends` that parameter, each with the
    /// argument (spec §22.12). A parameter among them is what the body's `lends` says; any
    /// other local, placement puts on the heap.
    pub lent: Vec<(LocalId, Span)>,
    /// What of each local in [`Self::lent`] another thread may grow, by the fields that lead
    /// to it from the local: `w.names` where the lending call's `kills` names `w.names@items`
    /// (spec §22.12, T-0529). Empty fields for the whole local. Placement sends to the heap
    /// only what is stored under one of these.
    pub lent_places: Vec<(LocalId, Vec<String>, Span)>,
    /// The parameters another thread writes through while this body runs, though it may not
    /// grow what they reach: in the body's `lends` too, so its callers keep them apart from
    /// their other arguments (spec §22.12, T-0268). Placement does not read these: nothing
    /// is grown, so nothing needs the heap.
    pub written_on_threads: Vec<(LocalId, Span)>,
    /// Calls that lend an argument to another thread while another argument reaches what it
    /// reaches (spec §22.12, T-0268).
    pub lent_aliases: Vec<LentAlias>,
    /// `parallel for` loops that write a container in an `Rc`'s value and read an `Rc`
    /// that may hold it (spec §22.4).
    pub pass_handle_reads: Vec<PassReadsHandle>,
    /// `parallel for` loops whose body reads, through another name, the container the passes
    /// write: a reference to it, a `Box` holding it, a view struct viewing it (spec §22.3,
    /// T-0276).
    pub pass_alias_reads: Vec<PassReadsAlias>,
    /// References to a `#[thread_local]` static, or into one, given to code on another thread,
    /// where they would reach this thread's copy (spec §22.3, D-0187): the static, where, and,
    /// given to a function that gives it on, where that one does (T-0897).
    pub thread_locals_lent: Vec<(SymbolId, Span, Option<InFile>)>,
    /// The parameters code on another thread reaches through, and what of each parameter each
    /// call and closure is given; asked for by [`given_to_threads`] alone.
    pub read_on_threads: Vec<(LocalId, Span)>,
    pub params_given: Vec<(LocalId, Target, At, Span)>,
    /// `parallel for` loops whose passes write the value of an `Rc`, through a handle of
    /// their own or in a call: every pass may write that one value (spec §22.4, T-0544).
    pub pass_handle_writes: Vec<PassWritesHandle>,
    /// The `Guarded` nodes on an `Rc` whose guard can be left out: nothing in the block
    /// it lives in kills the handle's place, so the handle's own count keeps the value alive
    /// for as long as the reference is used (spec §14.5, T-0002).
    pub unguarded: Vec<ExprId>,
    /// What the walk could not follow in safe code, outside `unsafe` and C calls: refused,
    /// since nothing else checks it (spec §6.7, T-0275).
    pub unfollowed: Vec<Incomplete>,
}

/// Inside the union or optional at `whole`, whose payload has no place of its own: it is
/// filed under `whole`, so how many payloads in a view is tells `a = none` from `o = none` in
/// `if let &mut a = o { if let &mut b = a { … } }` (T-0837).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Inside {
    whole: Place,
    /// 1 for the payload of `whole`, 2 for the payload of that. `None` where it is not known,
    /// as for what a call returned.
    layers: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Origin {
    target: Place,
    tie: Place,
    /// An `in value` or elided result may point into any tie under `value`.
    broad: bool,
    /// The union or optional whose payload this points into. Any kill of that place ends
    /// it, since the variant may change, though a payload is inline (spec §6.7), but a write
    /// of that payload itself, which leaves the variant ([`Inside`]).
    payload: Option<Inside>,
    dead: Option<BodyKill>,
    /// The function whose call made it, when its signature says no `in`: an index into
    /// [`Analysis::unsaid`] (T-0308).
    unsaid: Option<u32>,
    /// Not somewhere the value points: the view struct with a `drop` it was got from, whose end
    /// ends it, wherever it points ([`guards`], D-0226). Only ever among a value's `views`.
    lender: bool,
    /// A slice of what is at the target that need not start at its first element, `xs[1..]`, so
    /// that an index into it says nothing of which element of the target it is (T-1138).
    shifted: bool,
    /// Two parts of one value refer to the same place, one of them by a `&mut`: `W{ all: &xs, to: &mut xs }`,
    /// whose `views` would otherwise say so once. A method of it takes its fields as separate, so it may
    /// not kill what that place owns (T-1345).
    twice: bool,
}

/// How far a kill reaches. Dropping or moving a place ends every view into it. Writing it,
/// or a call's clause, moves only what the old value owned and changes payloads: a view of
/// a plain inline field still points at valid memory, as after `p.x += 1` (spec §6.7).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach {
    All,
    Owned,
}

impl KillKind {
    fn reach(self) -> Reach {
        match self {
            KillKind::Drop | KillKind::Move | KillKind::Free => Reach::All,
            KillKind::Assign | KillKind::Call => Reach::Owned,
        }
    }
}

impl Origin {
    fn at(place: Place) -> Self {
        Self {
            target: place.clone(),
            tie: place,
            broad: false,
            payload: None,
            dead: None,
            unsaid: None,
            lender: false,
            shifted: false,
            twice: false,
        }
    }

    fn ended_by(&self, kill: &Place, reach: Reach) -> bool {
        self.ended_within(kill, 0, reach)
    }

    /// [`Self::ended_by`] for a write of what is `layers` payloads into `kill`, which leaves
    /// the variants of those as they are: only a view further in may lose its payload.
    fn ended_within(&self, kill: &Place, layers: u32, reach: Reach) -> bool {
        if self.lender {
            // Written over, a view struct is dropped, as it is when it goes.
            return kill.covers(&self.tie) || self.broad && self.tie.covers(kill);
        }
        let changed = |p: &Inside| {
            kill.covers(&p.whole)
                && !(p.whole.covers(kill) && p.layers.is_some_and(|mine| mine <= layers))
        };
        if self.payload.as_ref().is_some_and(changed) {
            return true;
        }
        // Anywhere under its target too, where the tie is only what holds that: a filter of
        // `clubs[0].squad`, tied to the memory of `clubs`, is in what the squad owns (T-1370).
        let under = |place: &Place| place.covers(kill);
        if self.broad && (under(&self.tie) || under(&self.target) || kill.covers(&self.target)) {
            return true;
        }
        if !kill.covers(&self.tie) {
            return false;
        }
        // A broad view under the kill may point into what it owns.
        reach == Reach::All
            || self.broad
            || kill.steps.last() == Some(&Step::Storage)
            || self.tie.past(kill).contains(&Step::Storage)
    }

    /// A view that may be anywhere under `target`, and not at it: a call's result with no
    /// `in`, which is in its one view input whole, or one `in` a value rather than a tie
    /// (spec §6.7). Its own place is not known, so neither is any place under it: a field,
    /// an element, or what a call reaches through it is anywhere under `target` too, and a
    /// kill made through it is a kill of `target` whole (T-0324). Every other broad view
    /// names where it is, `xs[*]` tied to `xs`, so its target and tie differ.
    ///
    /// Not one `in` a type's part, `get_mut<T>() -> (&mut T)? in self@[T]`: a part is a value
    /// of its type, a path goes on into it (`self@[List<T>]@items`), and a body that names
    /// one is held to returning that part's own memory (spec §22.8, D-0124).
    fn anywhere(&self) -> bool {
        !self.lender && self.broad && self.target == self.tie && !self.tie.names_a_part()
    }

    fn field(&self, step: Step) -> Self {
        // `hero.pack`, where `hero` may be any actor in the world: still anywhere in it. A part of
        // what a guard lent is lent by it too.
        if self.lender || self.anywhere() {
            return self.clone();
        }
        let target = self.target.followed_by(std::slice::from_ref(&step));
        // A field inside an array element still lives in the array's storage. For an
        // inline value, a sibling field must remain independent.
        let tie =
            if self.tie == self.target { self.tie.followed_by(&[step]) } else { self.tie.clone() };
        Self { target, tie, ..self.clone() }
    }

    /// What a call's result `in` this input is: anywhere under where the input points, so
    /// a kill of any tie in it ends the result (T-0448).
    fn broadened(&self) -> Self {
        Self { broad: self.broad || !self.lender, ..self.clone() }
    }

    /// [`Self::broadened`], and anywhere under where the input is in what holds it: a result in
    /// `clubs[0].squad`, an element that dies with the memory of `clubs`, is in what the squad owns
    /// too, and so is whatever is got from it (T-1370).
    fn anywhere_in(&self) -> Vec<Self> {
        let mut all = vec![self.broadened()];
        if !self.lender && self.tie != self.target && !self.target.names_a_part() {
            all.push(Self { tie: self.target.clone(), ..self.broadened() });
        }
        all
    }

    /// Whether this is a place further on from where `from` is, or that place's payload, so that
    /// `from`'s tie, under which all of it is, can stand for it ([`widen`]).
    fn goes_on_from(&self, from: &Origin) -> bool {
        let under = |place: &Place, at: &Place| {
            place.local == at.local && place.steps.starts_with(&at.steps)
        };
        let whole = self.payload.as_ref().map(|p| &p.whole);
        under(&from.target, &from.tie)
            && under(&self.target, &from.target)
            && under(&self.tie, &from.tie)
            && whole.is_none_or(|w| under(w, &from.tie) || under(&from.tie, w))
            && !from.tie.names_a_part()
            && (self.target.steps.len() > from.target.steps.len() || from.anywhere())
    }

    /// A reference to the payload of the union or optional at this place.
    fn payload(&self) -> Self {
        if self.lender {
            return self.clone();
        }
        let layers = match &self.payload {
            // Bounded, so that a loop which goes further in on each pass converges.
            Some(p) if p.whole == self.target => p.layers.map(|n| n + 1).filter(|n| *n < 16),
            _ => Some(1),
        };
        let payload = Some(Inside { whole: self.target.clone(), layers });
        Self { payload, ..self.clone() }
    }

    /// How many payloads into its place this is known to be: what a write through it leaves
    /// alone ([`Self::ended_within`]).
    fn layers(&self) -> u32 {
        let inside = self.payload.as_ref().filter(|p| p.whole == self.target);
        inside.and_then(|p| p.layers).unwrap_or(0)
    }
}

/// The place an expression denotes and the provenance of any view it produces are
/// separate. Reading a raw pointer field has a known place, but an unknown pointee.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Value {
    places: Vec<Origin>,
    views: Vec<Origin>,
    unknown: bool,
    /// A tuple's parts, each with the views it holds, kept apart so that reading `t.1`
    /// does not read the view in `t.0`. Empty where the parts are not known, as for a
    /// tuple a call returns, whose views are then unknown if it has any.
    parts: Vec<Value>,
    /// What a safe call returned under a tie its signature declares: trusted as tied, since
    /// the callee's own body is held to that tie (`DZ0419`), whatever its inputs were
    /// (spec §6.7, T-0114).
    vouched: bool,
    /// The proposed placements whose region this value's own memory is in, by index into
    /// [`Regions::sites`] (spec §14.6). Always empty outside [`analyse_regions`], so the
    /// tie analysis proper never sees one; a region is a tie no type declares, which is
    /// why it is followed for a `List<i32>` as much as for a view.
    owned: Vec<usize>,
    /// The value holds no view beyond those it lists, though its type may hold some: a
    /// literal, `none`, a `const`, or an aggregate built of such parts. An empty value
    /// without it, of a type that holds views, is one the walk lost track of (T-0275).
    exact: bool,
    /// For a view struct made whole here, by a literal or by a constructor's `into`s: what each
    /// field that views something was given (T-1354). They are all among `views`, which is what is
    /// ended and read; this only says which of them a field's are. Empty where it is not known.
    given: Vec<(String, Vec<Origin>)>,
}

impl Value {
    /// Part `index` of a tuple; an unknown tuple leaves each part unknown too.
    fn part(&self, index: usize) -> Value {
        let mut part = self.parts.get(index).cloned().unwrap_or_default();
        part.unknown |= self.unknown;
        part
    }

    fn origins(&self) -> Vec<&Origin> {
        let mut all: Vec<_> = self.views.iter().chain(&self.places).collect();
        for part in &self.parts {
            all.extend(part.origins());
        }
        all
    }

    fn origins_mut(&mut self) -> Vec<&mut Origin> {
        let Value { places, views, parts, .. } = self;
        let mut all: Vec<_> = views.iter_mut().chain(places.iter_mut()).collect();
        for part in parts {
            all.extend(part.origins_mut());
        }
        all
    }

    /// Every view the value holds, its parts' included: what returning it hands out.
    fn held_views(&self) -> Vec<Origin> {
        let mut all = self.views.clone();
        for part in &self.parts {
            all.extend(part.held_views());
        }
        all
    }

    /// A value kept in a local or held while others are evaluated: only its views
    /// matter, not the place it was read from.
    fn held(self) -> Value {
        let parts = self.parts.into_iter().map(Value::held).collect();
        Value { places: Vec::new(), parts, ..self }
    }

    /// Every region the value's memory is in, its parts' included.
    fn all_owned(&self) -> Vec<usize> {
        let mut all = self.owned.clone();
        for part in &self.parts {
            for site in part.all_owned() {
                if !all.contains(&site) {
                    all.push(site);
                }
            }
        }
        all
    }

    /// Each region named first in `now` is the one named second from here on, in its parts too.
    fn rename_owned(&mut self, now: &[(usize, usize)]) {
        for site in &mut self.owned {
            if let Some((_, to)) = now.iter().find(|(from, _)| from == site) {
                *site = *to;
            }
        }
        for part in &mut self.parts {
            part.rename_owned(now);
        }
    }

    /// The value with no region in it, parts included: a copy (see [`Analysis::passed`]).
    fn without_owned(mut self) -> Value {
        self.owned.clear();
        self.parts = self.parts.into_iter().map(Value::without_owned).collect();
        self
    }
}

/// Why the region check sends a proposed placement to the heap (spec §14.6). The words
/// are `placement`'s, which can name what the program wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The value is returned, so it outlives every region of the body.
    Returned,
    /// Assigned into this place, which is not rooted at a local of the region's block.
    Stored(ExprId),
    /// Passed by value to this call, builtin or formatting macro, which may keep it.
    Passed(ExprId),
    /// Something still holds the value when the region of this block is released.
    Outlives(BlockId),
    /// Made on every pass of a loop the region outlives.
    EveryPass,
    /// Something but this local holds a value of its two regions used in turn as the local is
    /// assigned, which empties one of them (T-0398).
    Replaced(LocalId),
    /// Used where the walk does not follow it.
    Unfollowed(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RegionRefusal {
    pub why: Refusal,
    pub at: Span,
}

/// The facts [`analyse_regions`] adds to the walk.
#[derive(Default)]
struct Regions {
    /// Each proposed site's call, and the block whose region it is in.
    sites: Vec<(ExprId, BlockId)>,
    /// Which sites are in the body's result placement (T-0117 stage 2): a region of the
    /// outermost block that its end does not release, since the caller keeps it, and that
    /// a `return` may take.
    results: Vec<bool>,
    by_call: HashMap<ExprId, usize>,
    /// The region blocks being walked, each with its frame in `scopes`.
    active: HashMap<BlockId, usize>,
    /// How many values were held (`Analysis::held`) as each of those blocks began. A jump
    /// out of the block abandons what was held after that, an unfinished call's operands.
    active_held: HashMap<BlockId, usize>,
    /// The frame each local was declared in. A parameter has none: it outlives them all.
    frames: HashMap<LocalId, usize>,
    /// The first refusal of each site.
    refused: Vec<Option<RegionRefusal>>,
    /// Which sites are a by-value parameter's value, in a region of the caller's: like a
    /// result placement, the body's end does not release it, but a `return` may not take it.
    params: Vec<bool>,
    /// Each such parameter, and its site.
    param_sites: Vec<(LocalId, usize)>,
    /// The body's module: `Staying` answers for a callee in it or in one it depends on.
    module: Option<ModuleId>,
    /// Which sites' values were stored into which local's container (T-0145): an element
    /// taken back out of that container, or the container lent as `&mut`, carries them.
    /// By container, so lending the value itself before it is stored — `format!`'s text to
    /// its `Formatter` on a loop's next pass — is not lending a container (T-0149).
    stored: HashSet<(LocalId, usize)>,
    /// The sites the walk reached. A copy is a site only where it is taken by value, which
    /// is where the walk adds its region (`passed`, `sink`); one never reached there is
    /// refused rather than trusted (T-0140).
    seen: HashSet<usize>,
    /// For a site placed in the home of a container the body was lent (D-0097), the input
    /// the container is under: the one place the value may go.
    home_input: Vec<Option<LocalId>>,
    /// For a site placed in the owner arena of a container in a local of the body (T-0120),
    /// that local: the one container the value may be stored into. No block releases it, so
    /// it may be made on every pass of a loop, but it may not be assigned anywhere: the
    /// arena is reset when the container is cleared.
    arena_of: Vec<Option<LocalId>>,
    /// The sites in two regions a local uses in turn (T-0398), each as it is twice here: a value
    /// made since the local was last assigned is in the first, `fresh`, and what the local holds
    /// is in the second, `held`, which the next assignment to it empties.
    turns: Vec<InTurn>,
    /// The local containers lent to a call whose `sends` hands something to them: the
    /// callee may build into the container's own region (D-0097), so what is taken back out
    /// of it may be in that region too.
    built_into: HashSet<LocalId>,
    /// The regions the result of the call being walked is in, by its callee's `in x@home`,
    /// from [`Analysis::region_clauses`] to [`Analysis::call`].
    result: Vec<usize>,
    /// The `&mut` arguments whose lending keeps what the container holds ([`lend_keeps`]).
    lend_kept: HashSet<ExprId>,
    /// The sites that are a container of `std`'s made empty here, `List<String>()`: what is in
    /// the region is the container's own array. An element is there only once it is stored
    /// ([`Regions::stored`]), where any other value's parts are where it is: a function that
    /// returned a list built its elements in the list's region too (T-0784).
    empty: HashSet<usize>,
}

/// One site in the two regions of `local` ([`Regions::turns`]), by its two places in
/// [`Regions::sites`].
struct InTurn {
    local: LocalId,
    fresh: usize,
    held: usize,
}

/// The facts [`analyse_homes`] adds to the walk (D-0097, T-0200): which input's home each
/// value's memory is in. In this walk [`Value::owned`] holds indices into `sources`.
#[derive(Default)]
struct Homes {
    /// The inputs whose homes a value may be in: a by-value parameter that owns memory, and
    /// a `&mut` parameter or `&mut self` a value is taken out of. A static is the heap's,
    /// which outlives every home, so taking out of one needs no clause.
    sources: Vec<LocalId>,
    /// The inputs a value may be sent to: a `&mut` parameter, `&mut self` (but not a
    /// constructor's, `copy`'s or `drop`'s, whose `self` is the value being made or ended),
    /// and a static.
    dests: HashSet<LocalId>,
    /// The body's module: `Staying` answers for a callee in it or in one it depends on.
    module: Option<ModuleId>,
    /// Each value handed from a source to an input: the source, the input, and where.
    sent: Vec<(usize, LocalId, Span)>,
    /// Each source a returned value's memory is in, and where.
    returned: Vec<(usize, Span)>,
    /// In [`analyse_leaving`]: each source whose memory goes somewhere no clause names, where
    /// it may outlive every region, and where.
    left: Option<Vec<(usize, Span)>>,
    /// In the same walk: what the reference each call returned is into, where it is known.
    returned_into: HashMap<ExprId, Vec<LocalId>>,
}

impl Homes {
    fn source(&mut self, local: LocalId) -> usize {
        match self.sources.iter().position(|l| *l == local) {
            Some(i) => i,
            None => {
                self.sources.push(local);
                self.sources.len() - 1
            }
        }
    }
}

/// What [`analyse_homes`] found a body does with what its inputs own (D-0097).
#[derive(Clone, Debug, Default)]
pub struct HomesFound {
    /// Each input whose memory the body hands to another input: from, to, and the first
    /// place it does so.
    pub sent: Vec<(LocalId, LocalId, Span)>,
    /// Each input whose memory the body puts in the same input, which may be behind a `&mut` it
    /// keeps: `sends self.kept to self.out` (T-1321).
    pub within: Vec<LocalId>,
    /// Each input whose memory a returned value may be in, and the first `return` of it.
    pub returned: Vec<(LocalId, Span)>,
    /// Where a value from an input went somewhere the walk does not follow, so what it
    /// found may not be all, and the clauses are not compared with it.
    pub incomplete: Vec<Incomplete>,
}

/// Record that the walk reached `site`.
fn regions_seen(regions: &mut Option<Regions>, site: usize) {
    if let Some(r) = regions {
        r.seen.insert(site);
    }
}

type State = HashMap<LocalId, Value>;

#[derive(Default)]
struct Loop {
    label: Option<u32>,
    scope_depth: usize,
    breaks: Vec<(State, Vec<Value>)>,
    continues: Vec<(State, Vec<Value>)>,
    /// The names whose items own nothing the walk goes on over ([`Analysis::walks_one_thing`]).
    owned: Vec<LocalId>,
    /// The name of an outer loop that what this one runs over is in: `g` of `for &mut l in g.values_mut()`.
    within: Option<LocalId>,
}

/// What a scope does when it ends, kept in the order it was declared and run in reverse:
/// a `defer` runs among the drops, so every local declared before it is still alive
/// (spec §6.5, T-0130). This is the order the C++ scope guard gives.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Exit {
    Drop(LocalId),
    /// The strong `Rc` an `if let` or an `or` took, which holds the value until its block ends.
    Guard(LocalId),
    Defer(StmtId),
}

struct Analysis<'a> {
    /// The body's type parameters that no view struct with a `drop` stands for: its signature
    /// hands on what it got from one, which every call is held to ([`guards::handed_on`]).
    plain: Vec<u32>,
    body: &'a Body,
    table: &'a TypeTable,
    res: &'a Resolution,
    state: State,
    /// Values being evaluated are live even when they have no local binding.
    held: Vec<Value>,
    live: bool,
    loops: Vec<Loop>,
    /// The locals and deferred statements of each active lexical scope, in declaration order.
    scopes: Vec<Vec<Exit>>,
    /// While the scopes a `return` leaves end: the local it returned as it is, which is the
    /// caller's from there on, and the `return`.
    returning: Option<(LocalId, Span)>,
    /// Which of `scopes` a temporary `&` holds dies with (T-0767): the one its statement is
    /// in, as `dz_c` keeps it (`held`), so `let s = if k { &[1, 2] } else { &a }` holds the
    /// array as long as `s` may be read.
    held_scope: usize,
    /// The temporaries the statement being walked has made ([`hir::Body::made`]), which die as
    /// it ends, after those of the statements around it, each with how many scopes were open.
    made: Vec<(LocalId, usize)>,
    /// Whether what is being walked is a C block of its own inside its statement, where a
    /// temporary with no drop ends too ([`Self::on_its_own`]).
    own_block: bool,
    /// The arrays taken as slices with no `&` written, each a view of its own place
    /// (`storage::arrays_viewed`, T-0769).
    arrays_viewed: HashSet<ExprId>,
    /// The locals a block is given from outside it, an `if let`'s, a `for`'s, a `case`'s and an
    /// `or`'s, which end with it as its own do (T-1215).
    bound_in: HashMap<BlockId, Vec<LocalId>>,
    /// The blocks whose last expression is a value something takes. It is part of the
    /// statement the block is in, and what it holds dies with that one; in any other block it
    /// is a statement of its own.
    value_blocks: HashSet<BlockId>,
    /// The expression about to be walked, when it is a statement whose value nothing takes.
    discarded: Option<ExprId>,
    result: BodyAnalysis,
    expected_return: ReturnTie,
    /// Whether the signature's `in` names the `@home` of more than one input.
    several_homes: bool,
    /// For each place of `expected_return`, whether the result is held to that place's own
    /// bytes: an `in` path, but not `@*`, and not a view struct whole (T-0460).
    expected_exact: Vec<bool>,
    /// For each place of `expected_return`, whether its type owns nothing, so that anywhere
    /// in it is in its own bytes: a short string's `[2]usize` (T-0460).
    expected_plain: Vec<bool>,
    /// For each place of `expected_return`, whether the signature wrote it `@*`: a message
    /// quotes the `in` as written (T-0728).
    expected_anywhere: Vec<bool>,
    reported: HashSet<Span>,
    /// How many `unsafe` blocks enclose what is walked; an `unsafe fn`'s body starts at one.
    /// Inside, an untied pointer may become a reference (spec §5.2, T-0114).
    unsafe_depth: u32,
    /// Elements `move_out` took from a slot in the `unsafe` block being walked, with the
    /// block's depth: what each owns dies when the block ends, unless `construct` put one
    /// back first ([`Self::move_element_out`], T-0456).
    moved_out: Vec<(Place, Span, u32)>,
    /// Set only by [`analyse_regions`].
    regions: Option<Regions>,
    /// Set only by [`analyse_homes`].
    homes: Option<Homes>,
    /// The homes the result of the call being walked is in, from [`Self::homes_call`] to
    /// [`Self::call`]. Empty between calls.
    homes_result: Vec<usize>,
    /// The by-value parameters that stay in the call; set only by [`analyse_regions`].
    staying: Option<&'a Staying>,
    /// Clauses the functions this body calls are taken to say, though they say otherwise:
    /// see [`analyse_body_assuming`] and [`analyse_body_killing`].
    assumed: Assumed,
    /// The functions this body calls whose results say no `in`, each once, so a view
    /// remembers its own by a number ([`Origin::unsaid`]).
    unsaid: Vec<Called>,
    /// The regions a `Box` call's contents hold, from `call` to the `Call` node that adds
    /// them to the box's own value. Empty between calls.
    contents: Vec<usize>,
    /// The first guard local of each `Rc<T>` type in this body, which stands for every value
    /// an `Rc<T>` or `Weak<T>` shares: any two may hold one (D-0094 point 2, T-0124).
    shared: Vec<(Ty, LocalId)>,
    /// The birthplaces this body's guards have put under each root of [`Self::shared`]
    /// (T-0543): only views of those can be ended by a call that writes through an `Rc`.
    shared_births: HashMap<LocalId, crate::births::BirthSet>,
    /// The references that what is being written, or lent to the call being followed, is
    /// reached through ([`Self::written_through`]), each with the input it is lent as: 0 for
    /// the receiver and what is assigned to, then the arguments.
    through: Vec<(usize, LocalId)>,
    /// The call of a `parallel` block being walked, and what its arguments reach, filled in
    /// by [`Self::call_inner`] for that call alone, not for calls inside its arguments.
    parallel: Option<(ExprId, Vec<Access>)>,
    /// Expressions being evaluated inside another, and what each came to: the `Box` whose
    /// guard is being made ([`Self::box_handle`]), a base's arguments ([`Self::base_init`]).
    seen: Vec<(ExprId, Option<Value>)>,
    /// Where each `move` walked inside such a call took its value from, by the `Move` node.
    moved_from: HashMap<ExprId, Vec<Origin>>,
    /// Each closure walked, by its node: its captures, each a `&` or a `&mut` of a place,
    /// and what each reaches, which a call of a `parallel` block given the closure is given
    /// one by one (spec §22.7, T-0470).
    closure_envs: HashMap<ExprId, Vec<(ExprId, Value)>>,
    /// The closure each local that is not `mut` was bound to, so that it is given to such a
    /// call as the closure itself would be.
    closure_locals: HashMap<LocalId, ExprId>,
    /// The names of a loop over an array of views that refer to its elements: each stands for what
    /// the elements view, as they are followed there and not in the array.
    stands_for_views: HashSet<LocalId>,
    /// What each reference field of the view struct a constructor makes was bound to, by the
    /// field's name: `r = to` makes it refer to `to`, and `r = v` after it writes there
    /// (T-1136).
    bound: HashMap<String, Vec<Origin>>,
    /// The targets of assignments, and what each is a part of: named to be written, which reads
    /// no view kept there ([`Self::only_written`]).
    written_only: HashSet<ExprId>,
    /// The locals an assignment names to replace all the views they hold, `t.a = v` where `a` is
    /// all of `t` that holds any.
    replaced: HashSet<ExprId>,
    /// A drop's reads are being walked ([`Self::drop_reads`]).
    dropping: bool,
    /// What the place a `&` refers to views, by the `Ref` node, where that place is itself a
    /// view: a slice, `&xs[0..1]`, or a local holding one, `&s`. The checker writes an
    /// argument of `&T` given where a `T` is wanted as `*&x` (`coerce`), and a `Deref`
    /// alone would keep only where `x` is, losing what it views (T-0276).
    pointees: HashMap<ExprId, Vec<Origin>>,
    /// The element a pattern repeated over a pack's tuple is bound to, with the places of
    /// the tuple it is read from: monomorphization reads it in place, `pools.0`, so it is
    /// that memory and no local of its own (spec §8.7).
    elements: HashMap<LocalId, Vec<Origin>>,
    /// The guards on an `Rc` whose block is being walked, each with the handle's places
    /// and the depth of [`Self::scopes`] its block is at (T-0002).
    guard_watch: Vec<GuardWatch>,
    /// Every `Guarded` node walked, and those whose guard must stay: their block kills the
    /// handle's place, or the walk lost track of what it does.
    guards_seen: HashSet<ExprId>,
    guards_kept: HashSet<ExprId>,
    /// What only the walk for the guards asks ([`unguarded`]).
    guarding: Option<Guarding>,
    /// Where this body drops values, when some type's `drop` writes through an `Rc` or a `Weak`
    /// (T-0795).
    drops: Option<std::rc::Rc<DropPoints>>,
    /// The `Rc` types whose values this walk has seen written by a call or a drop.
    written: Vec<Ty>,
    /// The guards taken in the blocks being walked: the block's depth, and how much of
    /// [`Self::written`] there was.
    guards_open: Vec<(LocalId, usize, usize)>,
    /// The `parallel for` loops being walked, innermost last: what each one's body reads of
    /// the `Rc`s from outside it (see [`PassFrame`]).
    passes: Vec<PassFrame>,
    /// The `Guarded` nodes through which this body may write an `Rc`'s value, with the
    /// `Rc` type (T-0544): read only where a `parallel for`'s pass is walked.
    rc_guard_writes: HashMap<ExprId, Option<Ty>>,
    /// What [`Self::signature`] found for each call.
    signatures: RefCell<HashMap<ExprId, Option<Rc<Signature>>>>,
    /// Inside a call to a C or C++ function, whose header says nothing of what it keeps or
    /// kills: what the walk cannot follow there is the recipe's to vouch for (spec §1.1, §15.1).
    foreign: bool,
}

/// One `parallel for` being walked: its first binding, before which every local is from
/// outside it, and each `Rc` type a local from outside reaches, with where it is read. A
/// pass reading an `Rc` whose value may hold the container the passes write would read
/// another pass's element (spec §22.3, §22.4).
struct PassFrame {
    first_local: usize,
    handles: Vec<(Ty, Span)>,
    /// The local the loop's subject is a place in, `self` of `self.items`, whose reads
    /// `dz_check` compares field by field (DZ0433), so they are left to it.
    subject_root: Option<LocalId>,
    /// The loop's subject, which a finding about the whole loop points at.
    subject: Span,
    /// Every other local from outside read in the body, as what reading it may reach: a
    /// plain local's own place, and what a reference or a view in one points at.
    reads: Vec<(LocalId, Vec<Origin>, Span)>,
}

/// A `parallel for` whose passes write the elements of a container that the body reads
/// through another local: `r` of `let r = &mut xs` looped over while the body reads `xs`, a
/// `Box`'s value beside the `Box`, a view struct beside what it views (spec §22.3, T-0276).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassReadsAlias {
    /// The local read, and where.
    pub local: String,
    pub read: Span,
    /// The loop's subject.
    pub subject: Span,
}

/// A `parallel for` whose passes write the elements of a container in an `Rc`'s value,
/// while its body reads an `Rc` of a type whose value may be that one (spec §22.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassReadsHandle {
    /// The `Rc` type read, and where.
    pub rc: Ty,
    pub read: Span,
    /// The loop's subject.
    pub subject: Span,
}

/// A `parallel for` whose passes write the value of an `Rc`: through a handle in the body,
/// `if let &mut c = handle`, or in a call that does (spec §22.4, T-0544). Any two `Rc`s of a
/// type may hold one value, so two passes may write the same one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassWritesHandle {
    /// The `Rc` type written through, `None` where it cannot be named (a type parameter's).
    pub rc: Option<Ty>,
    /// The write, or the call that makes it.
    pub at: Span,
    /// Whether `at` is a call, whose callee writes.
    pub call: bool,
    /// The loop's subject.
    pub subject: Span,
}

/// Analyse one checked function, using only other functions' signatures. Findings are
/// available independently of enforcement so std and editor support can land together.
pub fn analyse_body(body: &Body, table: &TypeTable, res: &Resolution) -> BodyAnalysis {
    analyse(body, table, res, None, None, None).0
}

/// [`analyse_body`], knowing which `Rc` values each function writes (T-0544): a call writes
/// the value of every `Rc` its callee writes through, however it reached the handle, and a
/// `parallel` block's calls and a `parallel for`'s passes are held to that.
pub fn analyse_body_writing(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    writes: std::sync::Arc<crate::rc_writes::RcWrites>,
) -> BodyAnalysis {
    let assumed = Assumed { writes: Some(writes), ..Assumed::default() };
    analyse_assuming(body, table, res, None, None, None, assumed).0
}

/// [`analyse_body`] as it would be had `who`, whose signature says no `in`, said `in`
/// `paths`. Nothing is checked this way: it is how a help finds out whether writing that
/// clause would mend the use it is about, rather than guessing (T-0308).
pub(super) fn analyse_body_assuming(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    who: &Called,
    paths: &[TiePath],
) -> BodyAnalysis {
    let assumed = Assumed { ins: Some((who.clone(), paths.to_vec())), ..Assumed::default() };
    analyse_assuming(body, table, res, None, None, None, assumed).0
}

/// [`analyse_body`] as it would be had each function in `kills` said that `kills` clause in
/// place of its own. Nothing is checked this way: it is how a help finds what a body kills
/// when the functions it calls say more than they kill, and whether narrower clauses would
/// mend the use it is about (D-0142).
pub(super) fn analyse_body_killing(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    kills: &[(Called, Vec<TiePath>)],
) -> BodyAnalysis {
    let assumed = Assumed { kills: kills.to_vec(), ..Assumed::default() };
    analyse_assuming(body, table, res, None, None, None, assumed).0
}

/// What a help tries out on the functions a body calls, to learn whether writing it would
/// mend a use rather than guess.
#[derive(Clone, Default)]
struct Assumed {
    /// A function taken to say `in` these paths, though it says none (T-0308).
    ins: Option<(Called, Vec<TiePath>)>,
    /// Functions taken to say these `kills` clauses, in place of their own (D-0142).
    kills: Vec<(Called, Vec<TiePath>)>,
    /// Which `Rc` values each function writes, worked out over the whole program (T-0544).
    /// `None` where only signatures are read: a help's trial, or placement.
    writes: Option<std::sync::Arc<crate::rc_writes::RcWrites>>,
    /// Only what the body itself frees through its `Rc`s is asked ([`frees_through_rcs`]): what
    /// the functions it calls do is theirs.
    freeing: bool,
    /// What the body gives of its parameters to threads and to calls is asked
    /// ([`given_to_threads`]).
    giving: bool,
    /// Which guards the C may leave out is asked ([`unguarded`]).
    guarding: Option<Guarding>,
}

/// `body`'s walk for [`crate::thread_reads`]: which of its parameters it gives to another
/// thread, and which to each call it makes.
pub fn given_to_threads(body: &Body, table: &TypeTable, res: &Resolution) -> BodyAnalysis {
    let assumed = Assumed { giving: true, ..Assumed::default() };
    analyse_assuming(body, table, res, None, None, None, assumed).0
}

/// What `body` frees or moves in the values of the `Rc`s it opens, each by its path there, not
/// counting what the functions it calls write through handles of their own (D-0185). Where the
/// walk could not follow something, all of each.
pub fn frees_through_rcs(body: &Body, table: &TypeTable, res: &Resolution) -> Vec<(Ty, Vec<Step>)> {
    let assumed = Assumed { freeing: true, ..Assumed::default() };
    analyse_assuming(body, table, res, None, None, None, assumed).0.shared_kills
}

/// The homes walk (D-0097, T-0200 stage 2): what the body does with the memory its inputs
/// own. A home is followed as a region is ([`analyse_regions`]): a by-value parameter's
/// value is in its own, an element taken out of a `&mut` input is in that input's, and every
/// value either is moved into carries it. Where a region would be refused, the home is
/// recorded instead: stored under another input, given to a call that sends it there, or
/// returned. A call is read by its callee's clauses alone, `std`'s included.
pub fn analyse_homes(body: &Body, table: &TypeTable, res: &Resolution) -> HomesFound {
    let homes = homes_of(body, table, res);
    // With no input a home is followed for, nothing is sent and nothing returned, and that can
    // only be wrong of a signature that says something is: most bodies need no second walk.
    let says_one = |s: Signature| !s.sig.sends.is_empty() || !s.sig.ret_home.is_empty();
    if homes.sources.is_empty() && !body_signature(body, table, res).is_some_and(says_one) {
        return HomesFound::default();
    }
    let (analysis, _, homes) = analyse(body, table, res, None, Some(homes), None);
    let Some(homes) = homes else { return HomesFound::default() };
    let mut found = HomesFound::default();
    for (source, to, span) in homes.sent {
        let from = homes.sources[source];
        if from == to && !found.within.contains(&from) {
            found.within.push(from);
        }
        if from != to && !found.sent.iter().any(|(f, t, _)| *f == from && *t == to) {
            found.sent.push((from, to, span));
        }
    }
    for (source, span) in homes.returned {
        let from = homes.sources[source];
        if !found.returned.iter().any(|(f, _)| *f == from) {
            found.returned.push((from, span));
        }
    }
    // Where the views walk gives up is not where homes are lost: a body over a pointer's
    // elements is trusted for its views (T-0116), and destroying through a pointer moves
    // nothing, but this walk follows what `construct` and `move_out` move there. A type with
    // no `tie [*]` is the same to it: its elements are still in the pointer's memory, and a
    // value stored there still goes where that memory is (T-0567).
    found.incomplete = analysis
        .incomplete
        .into_iter()
        .filter(|i| {
            !matches!(
                i.reason,
                "a body over a tied pointer's elements is trusted"
                    | "the type declares no `tie [*]` for this pointer"
                    | "destruction through unknown storage"
            )
        })
        .collect();
    found
}

/// The inputs of `body` whose memory may leave for somewhere its signature does not name, and
/// the first place each does (T-0997): given to a function that keeps it out of sight, in a
/// static behind a lock, a channel, a thread or an `Rc`, or put under a reference that cannot
/// change it. Every home may die before such a place, so a caller builds what it hands in on
/// the heap. The homes walk again, which a clause is no answer to: `in p@home` says where the
/// result is, not that `p` goes nowhere else.
///
/// `staying` holds the summaries of what the body calls ([`Staying`]).
pub(crate) fn analyse_leaving(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    staying: &Staying,
) -> Vec<(LocalId, Span)> {
    let mut homes = Homes { left: Some(Vec::new()), ..homes_of(body, table, res) };
    if let BodyOwner::Drop(_) = body.owner {
        for local in body.params.iter().filter(|l| body.local(**l).name == "self") {
            homes.source(*local);
            homes.dests.insert(*local);
        }
    }
    // What a view struct taken by value owns, or was lent, goes where a `&mut` in it leads as
    // well as what a `&mut` to one does, and no clause can say so (T-1321).
    for local in &body.params {
        let ty = &body.local(*local).ty;
        if body.local(*local).name != "self"
            && matches!(ty, Ty::Named { .. } | Ty::Tuple(_) | Ty::Optional(_))
            && table.placed_as_view(ty)
        {
            homes.source(*local);
        }
    }
    if homes.sources.is_empty() {
        return Vec::new();
    }
    let Some(homes) = analyse(body, table, res, None, Some(homes), Some(staying)).2 else {
        return Vec::new();
    };
    let mut found: Vec<(LocalId, Span)> = Vec::new();
    for (source, span) in homes.left.unwrap_or_default() {
        let from = homes.sources[source];
        if !found.iter().any(|(f, _)| *f == from) {
            found.push((from, span));
        }
    }
    found
}

/// The inputs of `body` a home is followed for, and those a value may be sent to.
fn homes_of(body: &Body, table: &TypeTable, res: &Resolution) -> Homes {
    let mut homes = Homes {
        module: Some(crate::placement::owner_module(table, res, &body.owner)),
        ..Homes::default()
    };
    let makes_self =
        matches!(body.owner, BodyOwner::Ctor { .. } | BodyOwner::Copy(_) | BodyOwner::Drop(_));
    // A method's `self` local has the receiver's type; whether it is `&mut self` is the
    // signature's to say.
    let mut_self = body_signature(body, table, res).is_some_and(|s| s.sig.takes_self == Some(true));
    for local in &body.params {
        let l = body.local(*local);
        let mutable = matches!(
            l.ty,
            Ty::Ref { mutable: true, .. }
                | Ty::Ptr { mutable: true, .. }
                | Ty::Slice { mutable: true, .. }
        );
        if l.name == "self" {
            // `self` is a reference to the receiver; `&mut self` is the one a value may be
            // handed to, or taken out of.
            if (mutable || mut_self) && !makes_self {
                homes.dests.insert(*local);
                homes.source(*local);
            }
        } else if mutable {
            homes.dests.insert(*local);
            homes.source(*local);
        } else if !super::points(&l.ty)
            // A `view T` may be given a view, and as much a `String`: its home is followed
            // for the instance that owns memory, so `List<view T>::push` is still held to
            // `sends v to self` (T-0322).
            && (!table.placed_as_view(&l.ty) || matches!(l.ty, Ty::Param(_)))
            && dz_check::ties::owns_memory(table, &l.ty)
        {
            homes.source(*local);
        }
    }
    homes
}

/// The region check (spec §14.6): the walk again, with each of `sites` (a call, and the
/// block whose region it is proposed for) as a fact, and which of them it refuses, in the
/// order given. Its other findings are dropped: they are [`analyse_body`]'s, and this run
/// must not change what the analysis reports.
///
/// A region is modelled as a tie no type declares. The value a placed call makes holds it,
/// and so does every value that value is moved into: a local, a struct or tuple, an
/// optional, an `or`, a block's value. It dies when its block ends, after the block's own
/// locals drop. Whatever still holds it then, or takes it anywhere a block's end cannot
/// follow — a return, a place not rooted at a local of the block, a call's by-value
/// argument — is refused.
///
/// A copy carries no region: copying a value out of a region builds the copy on the heap
/// (T-0117 step 3, in `List::copy` and `HashMap::copy`), a rule this check trusts as it
/// trusts std's hand-written clauses (§6.7).
///
/// A site marked `true` is in the body's result placement (stage 2), given as the body's
/// outermost block: the same checks, but the block's end does not release it and a
/// `return` may take it, since that is where the caller keeps the result. Anywhere else
/// it would go — a field of `self` or of a parameter, a by-value argument, a value made
/// on every pass of a loop — it is refused as a region would be.
///
/// Each of `homes` is a site in the home of a container the body was lent, and each of
/// `arenas` one in the owner arena of a local's container (T-0120): outside every region of
/// the body, so its end does not release them, and each may go only into its own
/// container; an arena's value may not be assigned anywhere either. Their refusals follow
/// the sites', homes first.
///
/// Each of `params` is a by-value parameter claimed to stay in the call
/// ([`crate::placement::Staying`]): its value is taken to be in a region of the caller's,
/// which outlives the body but which the body may not return, store or pass on. Their
/// refusals follow the sites'. A by-value argument to a parameter of another function
/// that `staying` says stays in the call is not refused: it is gone when the call returns.
///
/// Each of `in_turn` is a site in the two regions a local uses in turn (T-0398), with the local and
/// the block that declares both: a region of that block, and the local's alone by the time the
/// local is assigned ([`Analysis::turned`]). Their refusals come last.
#[allow(clippy::too_many_arguments)]
pub(crate) fn analyse_regions(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    sites: &[(ExprId, BlockId, bool)],
    homes: &[(ExprId, LocalId)],
    arenas: &[(ExprId, LocalId)],
    params: &[LocalId],
    in_turn: &[(ExprId, LocalId, BlockId)],
    staying: &Staying,
) -> Vec<Option<RegionRefusal>> {
    let mut regions = Regions {
        sites: sites.iter().map(|(call, block, _)| (*call, *block)).collect(),
        results: sites.iter().map(|(_, _, result)| *result).collect(),
        by_call: sites.iter().enumerate().map(|(i, (call, _, _))| (*call, i)).collect(),
        refused: vec![
            None;
            sites.len() + homes.len() + arenas.len() + params.len() + 2 * in_turn.len()
        ],
        params: vec![false; sites.len()],
        home_input: vec![None; sites.len()],
        arena_of: vec![None; sites.len()],
        stored: HashSet::new(),
        module: Some(crate::placement::owner_module(table, res, &body.owner)),
        ..Regions::default()
    };
    for i in 0..body.exprs.len() as u32 {
        let call = ExprId(i);
        let hir::ExprKind::Call { args, .. } = &body.expr(call).kind else { continue };
        for (index, a) in args.iter().enumerate() {
            let lent = matches!(body.expr(*a).kind, hir::ExprKind::Ref { mutable: true, .. });
            if lent && lend_keeps(body, table, res, call, index) {
                regions.lend_kept.insert(*a);
            }
        }
    }
    regions.empty = sites
        .iter()
        .enumerate()
        .filter(|(_, (call, _, _))| made_empty(body, res, *call))
        .map(|(i, _)| i)
        .collect();
    // A site in a lent container's home: outside every region of the body, as a by-value
    // parameter's value is, so the body's end does not release it and a `return` may not
    // take it; it may go only into the container's input (D-0097).
    for (call, input) in homes {
        regions.by_call.insert(*call, regions.sites.len());
        regions.sites.push((*call, body.root));
        regions.results.push(false);
        regions.params.push(true);
        regions.home_input.push(Some(*input));
        regions.arena_of.push(None);
    }
    // A site in the owner arena of a local's container (T-0120): outside every region of
    // the body too, since the arena belongs to the container's owner. It may go only into
    // that container; the proposer has seen that nothing uses the container in between.
    for (call, container) in arenas {
        regions.by_call.insert(*call, regions.sites.len());
        regions.sites.push((*call, body.root));
        regions.results.push(false);
        regions.params.push(true);
        regions.home_input.push(None);
        regions.arena_of.push(Some(*container));
    }
    for local in params {
        regions.param_sites.push((*local, regions.sites.len()));
        // No call makes it: the value is the parameter's from the start.
        regions.sites.push((ExprId(u32::MAX), body.root));
        regions.results.push(false);
        regions.params.push(true);
        regions.home_input.push(None);
        regions.arena_of.push(None);
    }
    let first_turn = regions.sites.len();
    for held in [false, true] {
        for (i, (call, local, block)) in in_turn.iter().enumerate() {
            let site = regions.sites.len();
            if held {
                regions.turns.push(InTurn { local: *local, fresh: first_turn + i, held: site });
            } else {
                regions.by_call.insert(*call, site);
            }
            if made_empty(body, res, *call) {
                regions.empty.insert(site);
            }
            regions.sites.push((*call, *block));
            regions.results.push(false);
            regions.params.push(false);
            regions.home_input.push(None);
            regions.arena_of.push(None);
        }
    }
    let Some(mut regions) = analyse(body, table, res, Some(regions), None, Some(staying)).1 else {
        return Vec::new();
    };
    // A `drop` or an operator of a value here may take what these are in, with no call to see.
    if regions.refused.iter().any(Option::is_none) && staying.taken_unseen(body, table) {
        let up = crate::placement::value_parents(body);
        for (i, slot) in regions.refused.iter_mut().enumerate() {
            let site = regions.sites[i].0;
            // An error's message is out of reach of both: it goes from `error(…)` straight to
            // the caller, which keeps it where it placed the call and frees it there, never
            // on the heap (T-1094).
            if regions.results[i] && crate::placement::is_error_message(body, res, &up, site) {
                continue;
            }
            let at = body.exprs.get(site.0 as usize).map_or(body.span, |e| e.span);
            let why = Refusal::Unfollowed("near a value whose `drop` takes what it holds");
            slot.get_or_insert(RegionRefusal { why, at });
        }
    }
    // What is said of a value the local holds is said of the site.
    for turn in &regions.turns {
        if regions.refused[turn.fresh].is_none() {
            regions.refused[turn.fresh] = regions.refused[turn.held].take();
        }
    }
    regions.refused.truncate(first_turn + in_turn.len());
    let placed = sites.iter().enumerate().map(|(i, (site, _, _))| (i, site));
    let turned = in_turn.iter().enumerate().map(|(i, (site, _, _))| (first_turn + i, site));
    for (i, site) in placed.chain(turned) {
        let copy = !matches!(
            body.expr(*site).kind,
            hir::ExprKind::Call { .. } | hir::ExprKind::StructLit { .. } | hir::ExprKind::Defaults
        );
        if copy && !regions.seen.contains(&i) && regions.refused[i].is_none() {
            regions.refused[i] = Some(RegionRefusal {
                why: Refusal::Unfollowed("a copy the check does not follow"),
                at: body.expr(*site).span,
            });
        }
    }
    regions.refused
}

fn analyse(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    regions: Option<Regions>,
    homes: Option<Homes>,
    staying: Option<&Staying>,
) -> (BodyAnalysis, Option<Regions>, Option<Homes>) {
    analyse_assuming(body, table, res, regions, homes, staying, Assumed::default())
}

fn analyse_assuming(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    regions: Option<Regions>,
    homes: Option<Homes>,
    staying: Option<&Staying>,
    assumed: Assumed,
) -> (BodyAnalysis, Option<Regions>, Option<Homes>) {
    let mut cx = Analysis {
        staying,
        assumed,
        unsaid: Vec::new(),
        plain: guards::handed_on_by(body, table),
        body,
        table,
        res,
        state: State::new(),
        held: Vec::new(),
        live: true,
        loops: Vec::new(),
        scopes: Vec::new(),
        returning: None,
        result: BodyAnalysis::default(),
        expected_return: ReturnTie::None,
        several_homes: false,
        expected_exact: Vec::new(),
        expected_plain: Vec::new(),
        expected_anywhere: Vec::new(),
        reported: HashSet::new(),
        unsafe_depth: 0,
        moved_out: Vec::new(),
        contents: Vec::new(),
        shared: Vec::new(),
        shared_births: HashMap::new(),
        through: Vec::new(),
        regions,
        seen: Vec::new(),
        homes,
        homes_result: Vec::new(),
        parallel: None,
        moved_from: HashMap::new(),
        closure_envs: HashMap::new(),
        closure_locals: HashMap::new(),
        stands_for_views: HashSet::new(),
        bound: HashMap::new(),
        written_only: HashSet::new(),
        replaced: HashSet::new(),
        dropping: false,
        pointees: HashMap::new(),
        elements: HashMap::new(),
        held_scope: 0,
        made: Vec::new(),
        own_block: false,
        arrays_viewed: dz_check::storage::arrays_viewed(body, table),
        bound_in: HashMap::new(),
        value_blocks: HashSet::new(),
        discarded: None,
        guard_watch: Vec::new(),
        guards_seen: HashSet::new(),
        guards_kept: HashSet::new(),
        guarding: None,
        drops: None,
        written: Vec::new(),
        guards_open: Vec::new(),
        passes: Vec::new(),
        rc_guard_writes: HashMap::new(),
        signatures: RefCell::default(),
        foreign: false,
    };
    cx.guarding = cx.assumed.guarding.take();
    if let Some(writes) = &cx.assumed.writes {
        if writes.drops_write() {
            cx.drops = Some(std::rc::Rc::new(DropPoints::of(body, table)));
        }
        let rc = res.lookup(res.prelude, "Rc");
        cx.rc_guard_writes = crate::rc_writes::guard_writes(body, table, rc).into_iter().collect();
    }
    // An `unsafe fn`'s body starts outside `unsafe`, like any other: what it vouches for is
    // written in `unsafe { … }` blocks of its own (spec §5.2, T-0613).
    let signature = body_signature(body, table, res);
    let mut external = HashSet::new();
    // Views taken by value: of what is ended through one, only what it views is the
    // caller's; its own fields, and the view itself, are this body's.
    let mut taken = HashSet::new();
    for local in &body.params {
        let l = body.local(*local);
        // A view taken by value is a view input too: what it views is the caller's
        // (spec §6.7, D-0093).
        // So is a tuple, an array or an optional holding one, `(Key<T>, &T)`, which a keyed container's `filter` and
        // `map` hand a closure: each part views what the whole does (T-0446).
        // A plain `T` in one is never given a view (T-0212), so a pack's tuple is a value, whose
        // return under `in xs@home` is a move (T-0963).
        if l.name == "self" || super::given_views(&l.ty, table) {
            let origin = Origin::at(Place::local(*local));
            cx.state.insert(*local, Value { views: vec![origin], ..Value::default() });
        }
    }
    // A by-value parameter claimed to stay in the call holds its caller's region.
    let claimed = cx.regions.as_ref().map(|r| r.param_sites.clone()).unwrap_or_default();
    for (local, site) in claimed {
        cx.state.entry(local).or_default().owned.push(site);
    }
    // A by-value parameter that owns memory is in its own home, the caller's (D-0097).
    let by_value: Vec<(LocalId, usize)> = match &cx.homes {
        Some(h) => h
            .sources
            .iter()
            .enumerate()
            .filter(|(_, l)| !h.dests.contains(l) && body.local(**l).name != "self")
            .map(|(i, l)| (*l, i))
            .collect(),
        None => Vec::new(),
    };
    for (local, source) in by_value {
        cx.state.entry(local).or_default().owned.push(source);
    }
    if let Some(signature) = &signature {
        let bindings = body_bindings(body);
        if signature.sig.takes_self == Some(true)
            && !matches!(
                body.owner,
                BodyOwner::Ctor { .. } | BodyOwner::Copy(_) | BodyOwner::Drop(_)
            )
        {
            external.extend(bindings.receiver.iter().map(|p| p.local));
        }
        for (i, param) in signature.sig.params.iter().enumerate() {
            if super::mutable_input(&param.ty) {
                external.extend(bindings.params.get(i).into_iter().flatten().map(|p| p.local));
            } else if !super::points(&param.ty) && super::given_views(&param.ty, table)
                || lends_mutable(&param.ty, table)
            {
                // A view taken by value too: what it views is the caller's, and what is
                // ended through it is ended for the caller. And a `&` of an array or a list of
                // `&mut`, whose own memory it cannot end (T-1306).
                taken.extend(bindings.params.get(i).into_iter().flatten().map(|p| p.local));
            }
        }
        let scope = signature.scope(table, res);
        match signature.effects(&scope, &bindings) {
            Ok(effects) => {
                // Which `in` places hold the body to their own bytes (T-0460): not `@*`, and
                // not a view struct whole, which is in what it views, anywhere (D-0093).
                cx.expected_exact = match &effects.result {
                    ReturnTie::Explicit(places) => places
                        .iter()
                        .zip(&effects.result_paths)
                        .map(|(place, index)| {
                            // Held to its own bytes even where a caller, not knowing where in
                            // them a result of another type is, takes it as anywhere under
                            // the place (`invoke`): a body is checked against what its clause
                            // says, and a caller may assume less.
                            let anywhere = signature
                                .sig
                                .ret_ties
                                .get(*index)
                                .is_some_and(dz_check::ties::ends_anywhere);
                            let view_whole = place.steps.is_empty()
                                && table.placed_as_view(
                                    super::local_ty(body, table, place.local).peeled(),
                                );
                            !anywhere && !view_whole
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                cx.expected_plain = effects
                    .result_paths
                    .iter()
                    .map(|index| {
                        signature
                            .sig
                            .ret_ties
                            .get(*index)
                            .and_then(|p| super::path_ty(&scope, p))
                            // A place reached through a view is what the view points at, as
                            // a parameter `s: &str` is the text: `tie @text = m_text` is.
                            .is_some_and(|t| {
                                fn plain(table: &TypeTable, t: &Ty) -> bool {
                                    match t.peeled() {
                                        Ty::Str | Ty::CStr => true,
                                        Ty::Slice { elem, .. } => plain(table, elem),
                                        t => !table.needs_drop(t) && !crate::ties::points(t),
                                    }
                                }
                                plain(table, &t)
                            })
                    })
                    .collect();
                cx.expected_anywhere = effects
                    .result_paths
                    .iter()
                    .map(|index| {
                        signature
                            .sig
                            .ret_ties
                            .get(*index)
                            .is_some_and(dz_check::ties::ends_anywhere)
                    })
                    .collect();
                cx.expected_return = effects.result;
                cx.several_homes = signature.sig.ret_home.len() > 1;
                cx.result.declared = effects.kills.into_iter().map(|k| k.place).collect();
                let offset = usize::from(signature.sig.takes_self.is_some());
                for (i, tie) in effects.parameter_ties.into_iter().enumerate() {
                    if let (ParameterTie::Known(place), Some(local)) =
                        (tie, body.params.get(i + offset))
                    {
                        // The input's exact address is unknown, but its annotation says
                        // which owner's kills can end it inside the body.
                        if let Some(value) = cx.state.get_mut(local) {
                            for origin in &mut value.views {
                                origin.tie = place.clone();
                                origin.broad = true;
                            }
                        }
                    }
                }
            }
            Err(_) => cx.incomplete(body.span, "the body's tie paths do not resolve"),
        }
    } else if !matches!(
        body.owner,
        BodyOwner::Const(_)
            | BodyOwner::Static(_)
            | BodyOwner::AssocConst { .. }
            | BodyOwner::FieldDefault { .. }
            | BodyOwner::PayloadDefault { .. }
    ) {
        // An initialiser has no parameters and no clause, so nothing a caller sees can
        // die in it and there is no summary to be incomplete; its uses are still walked.
        cx.incomplete(body.span, "this body has no callable signature");
    }
    if let Some(init) = body.base_init {
        cx.base_init(init);
    }
    // Not where memory is placed, which reads the block the value is in.
    let handed_back =
        dz_check::lift::is_value(&body.owner) && cx.regions.is_none() && cx.homes.is_none();
    match dz_check::storage::single_expr(body).filter(|_| handed_back) {
        // What a constant or a default hands back outlives the function that computes it, so
        // it may view nothing of that function's (spec §5.3, T-0771).
        Some(e) => {
            cx.scopes.push(Vec::new());
            let value = cx.expr(e);
            cx.default_views(&value, body.expr(e).span);
            for o in value.held_views() {
                let local = o.target.local;
                if super::static_of(local).is_none() {
                    let l = body.local(local);
                    // `[]` has nothing to read.
                    if !matches!(l.ty, Ty::Array { len: 0, .. }) {
                        cx.result.dying_views.push(l.span);
                    }
                }
            }
            cx.scopes.pop();
        }
        None => {
            cx.block(body.root);
        }
    }
    // An `unsafe` block left by a `return` or a jump did not end its moves out.
    cx.end_moves_out(0);
    // By-value parameters are owned by this body and drop after its local scopes. A view
    // taken by value stands for what it views, which is the caller's and outlives the call;
    // a view of its own storage cannot be returned (`own_storage`).
    for local in body.params.iter().rev() {
        let l = body.local(*local);
        if l.name != "self" && !super::given_views(&l.ty, table) {
            cx.kill(Place::local(*local), body.span, KillKind::Drop);
        }
    }
    // What a static loses, a caller sees, unless nothing called this body (D-0094 point 7).
    let entry = entry_point(body, table);
    // Moving or dropping a `&mut` kept in a field ends nothing it refers to.
    let ends = |k: &BodyKill| {
        matches!(k.kind, KillKind::Assign | KillKind::Call | KillKind::Free)
            || k.place.steps.is_empty()
            || !matches!(cx.place_ty(&k.place), Some(Ty::Ref { .. }))
    };
    // Whoever drops a view struct gives its `drop` nothing: what is behind a reference in one of
    // its fields is still the caller's, who is told nothing of its end (spec §6.7, T-1320).
    let dropped = matches!(body.owner, BodyOwner::Drop(_)).then(|| cx.self_local()).flatten();
    let of = |p: &Place| super::root_ty(body, table, p.local);
    let actual: Vec<&BodyKill> = (cx.result.kills.iter())
        .filter(|k| {
            // An event's is lent the program's state, which nothing else has a view of (§3.1).
            !entry && external.contains(&k.place.local)
                || Some(k.place.local) == dropped && ends_lent(body, table, k)
                || taken.contains(&k.place.local) && ends_viewed(body, table, k)
                || !entry && super::static_of(k.place.local).is_some()
        })
        .filter(|k| ends(k))
        .collect();
    let behind = actual.iter().filter(|k| {
        is_behind_a_field(table, &of(&k.place), &k.place.steps, k.kind == KillKind::Call)
    });
    let behind = super::minimal(&behind.map(|k| k.place.clone()).collect::<Vec<_>>());
    cx.result.actual = super::minimal(&actual.iter().map(|k| k.place.clone()).collect::<Vec<_>>());
    // A body the walk did not follow throughout may make kills it did not find, but a kill it
    // did find is one the body makes: what it found is a lower bound, so one the clause
    // leaves out is one the clause must say (T-0456). So every body is held to its clause
    // as far as the walk went; only a clause that did not resolve has nothing to compare.
    // This was `std`'s alone until T-0567 (issue 44): a function that indexed its own array
    // once, in `unsafe`, was not compared at all, and a kill in its safe code went unsaid.
    let clause_known =
        cx.result.incomplete.iter().all(|i| i.reason != "the body's tie paths do not resolve");
    if let Some(signature) = signature.as_ref().filter(|s| s.sig.has_body && clause_known) {
        // Compared over the ties each path names, so `s@text` and `s@text@items` agree
        // where the text owns nothing else (§6.7).
        let scope = signature.scope(table, res);
        let ties = |places: &[Place]| {
            places
                .iter()
                .map(|p| super::ties(&scope, p, &super::local_ty(body, table, p.local)))
                .collect::<Vec<_>>()
        };
        let declared = ties(&cx.result.declared);
        cx.result.mismatches = super::compare_ties(&declared, &ties(&cx.result.actual));
        // What is behind a `&mut` that the caller's value holds is ended by a clause the caller takes to
        // end it, however wide, `kills w.lists`, and what is behind one in a view struct's field by no
        // other: `kills w` is for `w` written over (T-1308). Asked of each such kill, which one of
        // the place whole, `w.p = none`, says as much as otherwise.
        let through = |p: &&Place| says_what_is_behind(table, &of(p), &p.steps);
        let through: Vec<Place> = cx.result.declared.iter().filter(through).cloned().collect();
        let said = |k: &Place| through.iter().any(|d| d.contains(k));
        let actual = &cx.result.actual;
        cx.result.mismatches.retain(|Mismatch::Missing { actual: i }| !said(&actual[*i]));
        if !behind.is_empty() {
            for Mismatch::Missing { actual: i } in
                super::compare_ties(&ties(&through), &ties(&behind))
            {
                if said(&behind[i]) {
                    continue;
                }
                let missing = cx.result.mismatches.iter();
                let mut missing =
                    missing.map(|Mismatch::Missing { actual }| &cx.result.actual[*actual]);
                if missing.any(|p| p.covers(&behind[i])) {
                    continue;
                }
                let at = cx.result.actual.iter().position(|p| *p == behind[i]);
                let at = at.unwrap_or_else(|| {
                    cx.result.actual.push(behind[i].clone());
                    cx.result.actual.len() - 1
                });
                cx.result.mismatches.push(Mismatch::Missing { actual: at });
            }
        }
    }
    if cx.assumed.freeing {
        cx.result.shared_kills = cx.shared_kills();
    }
    cx.guards_left();
    if cx.regions.is_none() && cx.homes.is_none() {
        for e in body.param_defaults.iter().flatten() {
            cx.param_default(*e);
        }
    }
    // A body the walk could not follow keeps every guard: a kill may be where it did not look.
    if cx.result.incomplete.is_empty() && cx.result.unfollowed.is_empty() {
        let mut unguarded: Vec<ExprId> =
            cx.guards_seen.difference(&cx.guards_kept).copied().collect();
        unguarded.sort_by_key(|e| e.0);
        cx.result.unguarded = unguarded;
    }
    (cx.result, cx.regions, cx.homes)
}

impl Analysis<'_> {
    /// Note the statics that own memory of what `value`, which a default at `span` hands back,
    /// views.
    fn default_views(&mut self, value: &Value, span: Span) {
        for o in value.held_views() {
            let Some(sym) = super::static_of(o.target.local) else { continue };
            let owns = dz_check::ties::owns_memory(self.table, &super::static_ty(self.table, sym));
            if owns && !self.result.default_views.contains(&(sym, span)) {
                self.result.default_views.push((sym, span));
            }
        }
    }

    /// The default `e` of a parameter, which the caller that leaves the argument out runs: its
    /// value alone is asked of, once the body is done with.
    fn param_default(&mut self, e: ExprId) {
        let found = self.result.clone();
        let live = std::mem::replace(&mut self.live, true);
        self.scopes.push(Vec::new());
        let value = self.expr(e);
        self.scopes.pop();
        self.live = live;
        self.result = found;
        self.default_views(&value, self.body.expr(e).span);
    }

    // --- regions (spec §14.6) ---------------------------------------------------------

    /// The place standing for every value an `Rc<T>` shares, when `guard` holds an `Rc<T>`:
    /// the first such guard in this body (D-0094 point 2). Guards are never dropped by the
    /// walk, so the place lives as long as the body.
    fn shared_root(&mut self, guard: LocalId) -> Option<LocalId> {
        let ty = self.body.local(guard).ty.clone();
        let rc = self.res.lookup(self.res.prelude, "Rc");
        if !matches!(&ty, Ty::Named { sym, .. } if Some(*sym) == rc) {
            return None;
        }
        if let Some((_, root)) = self.shared.iter().find(|(t, _)| *t == ty) {
            return Some(*root);
        }
        self.shared.push((ty, guard));
        Some(guard)
    }
}

/// Whether a value of `outer` may have a part that is a value of `inner`, itself included:
/// through fields, bases, payloads, elements, type arguments and what it owns behind a
/// pointer. A type this body does not know yet, `T`, may be anything, and so may a type
/// past the depth followed (T-0469).
fn may_hold(table: &TypeTable, outer: &Ty, inner: &Ty) -> bool {
    fn mentions_param(ty: &Ty) -> bool {
        match ty {
            Ty::Param(_) | Ty::Assoc(_) | Ty::Each(_) => true,
            Ty::Named { args, .. } => args.iter().any(mentions_param),
            Ty::Tuple(parts) => parts.iter().any(mentions_param),
            Ty::Ref { inner, .. }
            | Ty::Ptr { inner, .. }
            | Ty::OwnPtr { inner, .. }
            | Ty::Optional(inner)
            | Ty::Fallible(inner)
            | Ty::ConstSlice(inner)
            | Ty::Slice { elem: inner, .. }
            | Ty::Array { elem: inner, .. } => mentions_param(inner),
            _ => false,
        }
    }
    // `stack` holds the types being walked, arguments and all: `List<List<W>>` walks into
    // `List<W>`, which is another type, and a type met again inside itself adds nothing.
    fn go(table: &TypeTable, outer: &Ty, inner: &Ty, stack: &mut Vec<Ty>) -> bool {
        if outer == inner || stack.len() > 16 {
            return true;
        }
        match outer {
            Ty::Param(_) | Ty::Assoc(_) | Ty::Each(_) => true,
            Ty::OwnPtr { inner: o, .. }
            | Ty::Optional(o)
            | Ty::Fallible(o)
            | Ty::Array { elem: o, .. } => go(table, o, inner, stack),
            Ty::Tuple(parts) => parts.iter().any(|p| go(table, p, inner, stack)),
            Ty::Named { sym, args } => {
                // A value of a derived struct is a value of its base too. `with_bases` lists
                // the struct itself first, which is no base: `List<i32>` holds no
                // `List<String>`.
                if let Ty::Named { sym: want, .. } = inner {
                    if want != sym && table.with_bases(*sym).contains(want) {
                        return true;
                    }
                }
                if stack.contains(outer) {
                    return false;
                }
                stack.push(outer.clone());
                let found = args.iter().any(|a| go(table, a, inner, stack))
                    || match table.get(*sym) {
                        Some(ItemSig::Struct(_)) => {
                            table.with_bases(*sym).into_iter().any(|owner| {
                                let Some(s) = table.struct_sig(owner) else { return false };
                                let own = table.args_as(*sym, args, owner);
                                table
                                    .field_types(owner, &own, &s.fields)
                                    .iter()
                                    .any(|t| go(table, t, inner, stack))
                            })
                        }
                        Some(ItemSig::Union { variants, .. }) => variants.iter().any(|v| {
                            table
                                .payload_types(*sym, args, v)
                                .iter()
                                .any(|t| go(table, t, inner, stack))
                        }),
                        _ => false,
                    };
                stack.pop();
                found
            }
            _ => false,
        }
    }
    mentions_param(inner) || go(table, outer, inner, &mut Vec::new())
}

/// Whether writing over a value of `ty` can end a view: the old value owns memory (it has
/// a `drop`, or a tied pointer), or it holds a union's or an optional's payload, whose
/// variant may change, as the tag of a C type a recipe gives one may (D-0237). A plain value is overwritten in place (spec §6.7). An untied
/// pointer is unchecked, so it counts only through its owner's `drop`.
pub(super) fn moves_memory(ty: &Ty, table: &TypeTable) -> bool {
    fn go(ty: &Ty, table: &TypeTable, depth: usize) -> bool {
        if depth > 8 {
            return true;
        }
        match ty {
            Ty::Optional(_) | Ty::Param(_) | Ty::Assoc(_) => true,
            Ty::Array { elem, .. } => go(elem, table, depth + 1),
            Ty::Tuple(parts) => parts.iter().any(|p| go(p, table, depth + 1)),
            Ty::Named { sym, args } => match table.get(*sym) {
                Some(ItemSig::Struct(_)) if table.tag_guards(*sym) => true,
                Some(ItemSig::Struct(s)) => {
                    // What a C++ object owns, no field of it shows (T-1147).
                    s.drop.is_some()
                        || s.cpp_owned
                        || table.base_has_drop(*sym)
                        || s.fields.iter().zip(table.field_types(*sym, args, &s.fields)).any(
                            |(f, t)| {
                                (f.tie.is_some() && matches!(t, Ty::Ptr { .. } | Ty::OwnPtr { .. }))
                                    || go(&t, table, depth + 1)
                            },
                        )
                }
                Some(ItemSig::Union { variants, .. }) => {
                    variants.iter().any(|v| !table.payload_types(*sym, args, v).is_empty())
                }
                _ => false,
            },
            _ => false,
        }
    }
    go(ty, table, 0)
}

/// Whether a value of `ty` is known to own no memory: numbers, and structs and unions of them.
fn owns_nothing(ty: &Ty, table: &TypeTable) -> bool {
    match ty {
        Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char => true,
        Ty::Array { elem, .. } => owns_nothing(elem, table),
        Ty::Named { sym, .. } => {
            let value = matches!(table.get(*sym), Some(ItemSig::Struct(_) | ItemSig::Union { .. }));
            value && !moves_memory(ty, table)
        }
        _ => false,
    }
}

fn pointee(ty: &Ty) -> Option<&Ty> {
    const BYTE: Ty = Ty::Int(ty::IntTy::U8);
    match ty {
        Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => Some(inner),
        Ty::Slice { elem, .. } => Some(elem),
        Ty::Str | Ty::CStr => Some(&BYTE),
        _ => None,
    }
}

fn merge_value(to: &mut Value, from: &Value) {
    for (to, from) in [(&mut to.places, &from.places), (&mut to.views, &from.views)] {
        for origin in from {
            if !to.contains(origin) {
                to.push(origin.clone());
            }
        }
    }
    for site in &from.owned {
        if !to.owned.contains(site) {
            to.owned.push(*site);
        }
    }
    to.unknown |= from.unknown;
    // It holds nothing beyond what it lists only where that is so on every way here.
    to.exact &= from.exact;
    to.vouched &= from.vouched;
    if to.parts.is_empty() {
        to.parts = from.parts.clone();
    } else {
        merge_held(&mut to.parts, &from.parts);
    }
    // One made in two ways has fields given two things: which, each `views` no longer says.
    if to.given != from.given {
        to.given.clear();
    }
}

/// A walk down a list or a tree, `cur = c.next`, makes a longer path at each pass, `a.next.next`,
/// and none of them is the last. What `next` has that `before` had not, and that goes on from one
/// that it had, becomes anywhere under that one's tie, as a result `in a@*` is (spec §6.7,
/// T-1305). It is ended by all that ended what it was: a kill that covers a place under the tie
/// covers the tie, or is under it. The places it stands for are dropped, since a loop inside this
/// one would go on from each of them.
fn widen(next: &mut Value, before: &Value) {
    let grown = [(&mut next.places, &before.places), (&mut next.views, &before.views)];
    for (origins, had) in grown {
        let mut wide: Vec<Origin> = Vec::new();
        for o in origins.iter().filter(|o| !o.lender && !had.contains(o)) {
            let from = had.iter().filter(|b| !b.lender && o.goes_on_from(b));
            let Some(b) = from.min_by_key(|b| b.tie.steps.len()) else { continue };
            let (place, payload) = (b.tie.clone(), None);
            let o = Origin { tie: place.clone(), broad: true, shifted: true, payload, ..o.clone() };
            let o = Origin { target: place, ..o };
            if !wide.contains(&o) {
                wide.push(o);
            }
        }
        origins.retain(|o| {
            let stands = |w: &&mut Origin| {
                let alike = w.dead == o.dead && w.unsaid == o.unsaid;
                alike && !o.lender && o.goes_on_from(w) && o.target.steps.len() > w.tie.steps.len()
            };
            let Some(w) = wide.iter_mut().find(stands) else { return !wide.contains(o) };
            w.twice |= o.twice;
            false
        });
        origins.extend(wide);
    }
    for (i, part) in next.parts.iter_mut().enumerate() {
        widen(part, before.parts.get(i).unwrap_or(&Value::default()));
    }
}

/// Cut a loop's provenance down to the analysis bound, parts included; whether it had to.
fn bound(value: &mut Value) -> bool {
    let mut bounded = false;
    for origins in [&mut value.places, &mut value.views] {
        if origins.len() > 64
            || origins.iter().any(|o| o.target.steps.len() > 64 || o.tie.steps.len() > 64)
        {
            origins.truncate(64);
            origins.retain(|o| o.target.steps.len() <= 64 && o.tie.steps.len() <= 64);
            bounded = true;
            value.unknown = true;
        }
    }
    for part in &mut value.parts {
        bounded |= bound(part);
    }
    bounded
}

fn merge_held(to: &mut [Value], from: &[Value]) {
    for (to, from) in to.iter_mut().zip(from) {
        merge_value(to, from);
    }
}

/// Whether dropping a value of `ty` may read the views it holds: a view struct's own
/// `drop` may. A list of views frees only its array, and reads what it holds only through
/// their drops: none for a `&str`, and for a `List<&str>` again only its array (T-0313,
/// Rust's `may_dangle`). A tuple, an array, an optional and a view struct with no `drop` of its
/// own run their parts' drops and nothing else, so each reads what one of them does (T-1353).
fn drop_reads_views(table: &TypeTable, ty: &Ty) -> bool {
    fn go(table: &TypeTable, ty: &Ty, inside: &mut Vec<Ty>) -> bool {
        if !table.needs_drop(ty) {
            return false;
        }
        match ty {
            Ty::Named { sym, args } if table.view_by_args(*sym, args) => {
                args.iter().any(|a| go(table, a, inside))
            }
            // Its fields are its bases' too.
            Ty::Named { sym, args } if table.is_view_struct(*sym) => {
                let Some(s) = table.struct_sig(*sym) else { return true };
                if s.drop.is_some() || s.polymorphic || s.cpp_owned || table.base_has_drop(*sym) {
                    return true;
                }
                // One that holds a list of itself reads what its other fields do.
                if inside.contains(ty) {
                    return false;
                }
                inside.push(ty.clone());
                let reads =
                    table.field_types(*sym, args, &s.fields).iter().any(|t| go(table, t, inside));
                inside.pop();
                reads
            }
            Ty::Tuple(parts) => parts.iter().any(|t| go(table, t, inside)),
            Ty::Array { elem, .. } => go(table, elem, inside),
            Ty::Optional(inner) => go(table, inner, inside),
            // A `T`, a trait's value and a union: what its drop does is not looked for.
            _ => true,
        }
    }
    go(table, ty, &mut Vec::new())
}

fn merge_state(to: &mut State, from: &State) {
    for (local, value) in from {
        match to.get_mut(local) {
            Some(held) => merge_value(held, value),
            None => {
                to.insert(*local, value.clone());
            }
        }
    }
}

#[derive(Clone)]
pub(crate) struct Signature {
    pub(crate) sig: FnSig,
    module: ModuleId,
    pub(super) name: String,
    self_ty: Option<Ty>,
    pub(super) owner: Option<SymbolId>,
    /// With `owner` and `name`, the body a call of it runs.
    pub(super) which: Which,
    /// The canonical paths of `sig`'s clauses.
    known: super::Known,
    /// What the call gives each type parameter that no view struct with a `drop` may stand for
    /// ([`guards::handed_on`]).
    handed: Vec<Ty>,
}

impl Signature {
    /// The type of the input `root`, `None` for a static, which is none.
    fn input_ty(&self, root: dz_check::ties::Root) -> Option<&Ty> {
        match root {
            dz_check::ties::Root::SelfValue => self.self_ty.as_ref(),
            dz_check::ties::Root::Param(i) => self.sig.params.get(i).map(|p| &p.ty),
            dz_check::ties::Root::Static(_) => None,
        }
    }

    /// [`super::call_effects`]. A result that is a view only through a plain `T` needs no
    /// exemption since T-0109: no plain `T` is a view (D-0093, point 8).
    pub(super) fn effects(
        &self,
        scope: &dz_check::ties::Scope<'_>,
        bindings: &Bindings,
    ) -> Result<super::CallEffects, dz_check::ties::Error> {
        super::call_effects_known(scope, bindings, &self.known)
    }

    pub(super) fn scope<'a>(
        &'a self,
        table: &'a TypeTable,
        res: &'a Resolution,
    ) -> dz_check::ties::Scope<'a> {
        dz_check::ties::Scope {
            table,
            res,
            module: self.module,
            name: &self.name,
            sig: &self.sig,
            self_ty: self.self_ty.clone(),
            privileged: self.owner,
        }
    }
}

/// Whether no Dazzle code calls `body`: an event, a `#[test]` or a `#[bench]`. Nothing outside
/// it holds a reference into a static, so what it kills there needs no clause (§6.7).
fn entry_point(body: &Body, table: &TypeTable) -> bool {
    let BodyOwner::Fn(sym) = body.owner else { return false };
    matches!(table.get(sym), Some(dz_check::ItemSig::Fn(sig)) if sig.entry_point)
}

pub(super) fn body_bindings(body: &Body) -> Bindings {
    let offset = usize::from(body.params.first().is_some_and(|l| body.local(*l).name == "self"));
    Bindings {
        receiver: if offset == 1 { body.params.first().map(|l| Place::local(*l)) } else { None },
        params: body.params.iter().skip(offset).map(|l| Some(Place::local(*l))).collect(),
    }
}

/// Every path the clauses of `sig` name, as written: its result's `in`, its `kills`, `sends` and
/// `lends`, and where a parameter says it points (spec §6.7).
pub fn clause_paths(sig: &FnSig) -> impl Iterator<Item = &TiePath> {
    let sends = sig.sends.iter().flat_map(|s| [&s.what, &s.to]);
    let ties = sig.params.iter().filter_map(|p| p.tie.as_ref());
    let paths = sig.ret_ties.iter().chain(&sig.ret_home).chain(&sig.kills).chain(&sig.lends);
    paths.chain(sends).chain(ties)
}

/// The signature `body` was declared with, and the name a call of it says.
pub fn declared(body: &Body, table: &TypeTable, res: &Resolution) -> Option<(FnSig, String)> {
    body_signature(body, table, res).map(|s| (s.sig, s.name))
}

pub(super) fn body_signature(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
) -> Option<Signature> {
    let (sig, home, name) = match &body.owner {
        BodyOwner::Fn(sym) => {
            let ItemSig::Fn(sig) = table.get(*sym)? else { return None };
            (sig, *sym, res.symbol(*sym).name.clone())
        }
        BodyOwner::Method { owner, name } | BodyOwner::TraitDefaults { owner, name } => {
            (table.methods_sig(*owner)?.methods.get(name)?, *owner, name.clone())
        }
        BodyOwner::Ctor { owner, index } => {
            let mut sig = table.struct_sig(*owner)?.ctors.get(*index)?.clone();
            sig.takes_self = Some(true);
            sig.ret = Ty::Void;
            return Some(Signature {
                sig,
                module: res.symbol(*owner).module,
                // Spelled as the type it builds, `Registry(…)`, in a message.
                name: res.symbol(*owner).name.clone(),
                self_ty: body.params.first().map(|l| body.local(*l).ty.clone()),
                owner: Some(*owner),
                which: Which::Ctor(*index),
                known: super::Known::default(),
                handed: Vec::new(),
            });
        }
        BodyOwner::Copy(owner) => {
            (table.struct_sig(*owner)?.copy.as_ref()?, *owner, "clone".into())
        }
        BodyOwner::Drop(owner) => (table.struct_sig(*owner)?.drop.as_ref()?, *owner, "drop".into()),
        BodyOwner::ImplMethod { imp: at, name } => {
            let imp = &table.impls()[*at as usize];
            return Some(Signature {
                sig: imp.methods.get(name)?.clone(),
                module: imp.module,
                name: name.clone(),
                self_ty: Some(imp.self_ty.clone()),
                owner: match imp.self_ty.peeled() {
                    Ty::Named { sym, .. } => Some(*sym),
                    _ => None,
                },
                which: Which::Impl(*at),
                known: super::Known::default(),
                handed: Vec::new(),
            });
        }
        // A closure's signature is its parameters, its captures first, and no clause: it
        // kills nothing it captured (spec §7.8).
        BodyOwner::Closure { .. } => {
            // Its own parameters are named as its type names them, which its clause's paths
            // are rooted at; its captures, before them, by their own names.
            let declared: Vec<Ty> =
                body.params[body.captures..].iter().map(|l| body.local(*l).ty.clone()).collect();
            let kills = body.closure_kills.clone().unwrap_or_else(ty::FnKills::none);
            let own = dz_check::ties::fn_type_sig(&declared, &body.ret, &kills);
            let params: Vec<Ty> = body.params.iter().map(|l| body.local(*l).ty.clone()).collect();
            let mut sig = dz_check::ties::fn_type_sig(&params, &body.ret, &kills);
            for (i, (p, l)) in sig.params.iter_mut().zip(&body.params).enumerate() {
                let named = i.checked_sub(body.captures).map(|j| own.params[j].name.clone());
                p.name = match named {
                    Some(n) if !n.is_empty() => n,
                    _ => body.local(*l).name.clone(),
                };
            }
            sig.fallible = body.fallible;
            sig.has_body = true;
            return Some(Signature {
                sig,
                module: res.module_of_file(body.file)?,
                name: "the closure".to_owned(),
                self_ty: None,
                owner: None,
                which: Which::Plain,
                known: super::Known::default(),
                handed: Vec::new(),
            });
        }
        _ => return None,
    };
    let self_local = body.params.first().map(|l| body.local(*l)).filter(|l| l.name == "self");
    Some(Signature {
        sig: sig.clone(),
        module: res.symbol(home).module,
        name,
        self_ty: self_local.map(|l| l.ty.peeled().clone()),
        owner: self_local.map(|_| home),
        which: Which::Plain,
        known: super::Known::default(),
        handed: Vec::new(),
        // A body reads its own signature unsubstituted, where `call_effects` already
        // leaves a `T` result unknown.
    })
}

/// Whether a method's `sends` hands its argument `arg` to its receiver, `sends v to self`
/// (D-0097): stored into the receiver, as [`Staying::stores`] infers from bodies.
pub(crate) fn sends_to_self(table: &TypeTable, callee: &Callee, arg: usize) -> bool {
    let (Callee::Method { owner, name, .. } | Callee::BaseMethod { owner, name, .. }) = callee
    else {
        return false;
    };
    table.methods_sig(*owner).and_then(|s| s.methods.get(name)).is_some_and(|sig| {
        let param = sig.params.get(arg).map(|p| p.name.as_str());
        sig.sends.iter().any(|s| {
            Some(s.what.root.name.as_str()) == param
                && s.what.steps.is_empty()
                && s.to.root.name == "self"
        })
    })
}

/// Whether lending a container `&mut`, as argument `arg` of `call`, keeps what it holds
/// (D-0097). Nothing can leave it there but what the callee's clauses say: a `&mut` cannot be
/// kept, what its `sends` hands on is followed at the call ([`Analysis::region_clauses`]), and
/// so is a result `in` its home. That needs clauses: a C function's are unknown. A function
/// value's are its type's, which every function it holds is held to (DZ0584, r120), and which
/// the call follows as a direct call's (`signature_at`); a pointer to a C function has none
/// (T-0550).
pub(crate) fn lend_keeps(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    call: ExprId,
    arg: usize,
) -> bool {
    let hir::ExprKind::Call { callee, args } = &body.expr(call).kind else { return false };
    if let Callee::Value(value) = callee {
        let Ty::Fn { params, kills, .. } = body.ty(*value) else { return false };
        return matches!(kills, ty::FnKills::Known { .. }) && arg < params.len();
    }
    let Some(signature) = call_signature(body, callee, args, call, table, res) else {
        return false;
    };
    !signature.sig.kills_unknown && arg < signature.sig.params.len()
}

/// Whether `call` makes a container of `std`'s with nothing in it, `List<String>()` or
/// `HashMap<K, V>(100)`: a constructor given no more than numbers.
fn made_empty(body: &Body, res: &Resolution, call: ExprId) -> bool {
    let hir::ExprKind::Call { callee: Callee::Ctor { owner, .. }, args } = &body.expr(call).kind
    else {
        return false;
    };
    res.symbol(*owner).module == res.prelude
        && args.iter().all(|a| {
            body.ty(*a).is_integral() || matches!(body.expr(*a).kind, hir::ExprKind::DefaultArg(_))
        })
}

/// Which of a call's arguments, by index, are arrays given where a slice is wanted (T-0298).
pub(super) fn sliced_args(
    body: &Body,
    callee: &Callee,
    args: &[ExprId],
    expression: ExprId,
    table: &TypeTable,
    res: &Resolution,
) -> Vec<usize> {
    if !args.iter().any(|a| matches!(body.ty(*a), Ty::Array { .. })) {
        return Vec::new();
    }
    let params: Vec<Ty> = match callee {
        Callee::Value(value) => match body.ty(*value) {
            Ty::Fn { params, .. } => params.clone(),
            _ => return Vec::new(),
        },
        _ => match call_signature(body, callee, args, expression, table, res) {
            Some(s) => s.sig.params.iter().map(|p| p.ty.clone()).collect(),
            None => return Vec::new(),
        },
    };
    let sliced = |(i, (arg, param)): (usize, (&ExprId, &Ty))| {
        (matches!(param, Ty::Slice { .. } | Ty::ConstSlice(_))
            && matches!(body.ty(*arg), Ty::Array { .. }))
        .then_some(i)
    };
    args.iter().zip(&params).enumerate().filter_map(sliced).collect()
}

/// Every array in `body` taken as a slice with no `&` written: `storage::arrays_viewed`, and
/// the arguments of calls. What views one must view it where it is, never a copy (T-0769).
pub fn arrays_sliced(body: &Body, table: &TypeTable, res: &Resolution) -> HashSet<ExprId> {
    let mut out = dz_check::storage::arrays_viewed(body, table);
    for (i, e) in body.exprs.iter().enumerate() {
        if let hir::ExprKind::Call { callee, args, .. } = &e.kind {
            let sliced = sliced_args(body, callee, args, ExprId(i as u32), table, res);
            out.extend(sliced.into_iter().map(|a| args[a]));
        }
    }
    out
}

pub(crate) fn call_signature(
    body: &Body,
    callee: &Callee,
    args: &[ExprId],
    expression: ExprId,
    table: &TypeTable,
    res: &Resolution,
) -> Option<Signature> {
    let (sig, home, self_ty, name, type_args, method_args) = match callee {
        Callee::Fn { sym, type_args } => {
            let ItemSig::Fn(sig) = table.get(*sym)? else { return None };
            let name = res.symbol(*sym).name.clone();
            (Cow::Borrowed(sig), *sym, None, name, Vec::new(), type_args.clone())
        }
        Callee::Method { recv, owner, name, method_args } => {
            let recv_ty = body.ty(*recv).peeled();
            if matches!(table.get(*owner), Some(ItemSig::Trait(_))) {
                let arg = args.first().map(|e| body.ty(*e));
                if let Some((index, map)) =
                    table.resolve_impl(*owner, recv_ty, name, arg, Some(body.ty(expression)))
                {
                    let imp = &table.impls()[index];
                    if let Some(sig) = imp.methods.get(name) {
                        return Some(Signature {
                            sig: substitute_signature(sig, &map, Some(recv_ty)),
                            handed: guards::handed_with(sig, &map, method_args),
                            module: imp.module,
                            name: name.clone(),
                            self_ty: Some(recv_ty.clone()),
                            owner: match recv_ty {
                                Ty::Named { sym, .. } => Some(*sym),
                                _ => None,
                            },
                            which: Which::Impl(index as u32),
                            known: super::Known::default(),
                        });
                    }
                }
            }
            let sig = Cow::Borrowed(table.methods_sig(*owner)?.methods.get(name)?);
            let type_args = match recv_ty {
                Ty::Named { sym, args } => table.args_as(*sym, args, *owner),
                _ => Vec::new(),
            };
            (sig, *owner, Some(recv_ty.clone()), name.clone(), type_args, method_args.clone())
        }
        Callee::BaseMethod { recv, owner, name } => {
            let recv_ty = body.ty(*recv).peeled();
            let type_args = match recv_ty {
                Ty::Named { sym, args } => table.args_as(*sym, args, *owner),
                _ => Vec::new(),
            };
            (
                Cow::Borrowed(table.methods_sig(*owner)?.methods.get(name)?),
                *owner,
                Some(recv_ty.clone()),
                name.clone(),
                type_args,
                Vec::new(),
            )
        }
        Callee::Assoc { owner, type_args, name, method_args } => (
            Cow::Borrowed(table.methods_sig(*owner)?.methods.get(name)?),
            *owner,
            None,
            name.clone(),
            type_args.clone(),
            method_args.clone(),
        ),
        // The implementation's own signature where the type is concrete, as for a trait
        // method; the trait's, with `Self` the type, where it is not (spec §7.6).
        Callee::TraitFn { trait_sym, self_ty, name, method_args } => {
            let arg = args.first().map(|e| body.ty(*e));
            if let Some((index, map)) =
                table.resolve_impl(*trait_sym, self_ty, name, arg, Some(body.ty(expression)))
            {
                let imp = &table.impls()[index];
                if let Some(sig) = imp.methods.get(name) {
                    return Some(Signature {
                        sig: substitute_signature(sig, &map, Some(self_ty)),
                        handed: guards::handed_with(sig, &map, method_args),
                        module: imp.module,
                        name: name.clone(),
                        self_ty: Some(self_ty.clone()),
                        owner: match self_ty {
                            Ty::Named { sym, .. } => Some(*sym),
                            _ => None,
                        },
                        which: Which::Impl(index as u32),
                        known: super::Known::default(),
                    });
                }
            }
            (
                Cow::Borrowed(table.methods_sig(*trait_sym)?.methods.get(name)?),
                *trait_sym,
                Some(self_ty.clone()),
                name.clone(),
                Vec::new(),
                method_args.clone(),
            )
        }
        // A constructor's signature returns nothing, since it fills in `self`; called, it
        // makes the struct, which a view struct's constructor elides to its one view input,
        // as a function returning it would (spec §6.7).
        Callee::Ctor { owner, index } => (
            {
                let mut sig = Cow::Borrowed(table.struct_sig(*owner)?.ctors.get(*index)?);
                if table.is_view_struct(*owner) || table.placed_as_view(body.ty(expression)) {
                    sig.to_mut().ret = body.ty(expression).clone();
                }
                sig
            },
            *owner,
            None,
            res.symbol(*owner).name.clone(),
            // A `T` that is given a view makes its struct one, and what the parameters of that
            // type take is a view too (T-1231).
            match body.ty(expression) {
                t @ Ty::Named { sym, args } if sym == owner && table.placed_as_view(t) => {
                    args.clone()
                }
                _ => Vec::new(),
            },
            Vec::new(),
        ),
        Callee::Value(value) => {
            if let hir::ExprKind::FnItem { sym, type_args } = &body.expr(*value).kind {
                return call_signature(
                    body,
                    &Callee::Fn { sym: *sym, type_args: type_args.clone() },
                    args,
                    expression,
                    table,
                    res,
                );
            }
            return None;
        }
    };
    let mut map = table
        .type_params(home)
        .iter()
        .map(|p| p.param.id)
        .zip(type_args)
        .collect::<HashMap<_, _>>();
    map.extend(sig.generics.iter().map(|p| p.param.id).zip(method_args));
    let handed = guards::handed_as(&sig, &map);
    let sig = substitute_signature(&sig, &map, self_ty.as_ref());
    let which = match callee {
        Callee::Ctor { index, .. } => Which::Ctor(*index),
        _ => Which::Plain,
    };
    Some(Signature {
        sig,
        module: res.symbol(home).module,
        name,
        self_ty,
        owner: Some(home),
        which,
        known: super::Known::default(),
        handed,
    })
}

fn substitute_signature(sig: &FnSig, map: &HashMap<u32, Ty>, self_ty: Option<&Ty>) -> FnSig {
    let mut sig = sig.clone();
    sig.ret = ty::substitute_with(&sig.ret, map, self_ty);
    for param in &mut sig.params {
        param.ty = ty::substitute_with(&param.ty, map, self_ty);
    }
    // A keyed tie is keyed by what the call chose: `@[A::Target]` with `A = &mut Position`
    // is `@[Position]` (spec §22.8).
    for (_, key) in &mut sig.tie_keys {
        // `@[..List<A::Component>]` becomes the tuple of the parts it names, once the call
        // says what the pack is (spec §8.7); passed on as a pack, it stays any part.
        if ty::pack_entry(key).is_some() {
            let one = Ty::Tuple(vec![key.clone()]);
            if let Ty::Tuple(parts) = ty::substitute_with(&one, map, self_ty) {
                if parts.iter().all(|p| ty::pack_entry(p).is_none()) {
                    *key = Ty::Tuple(parts);
                }
            }
            continue;
        }
        *key = ty::substitute_with(key, map, self_ty);
    }
    sig
}

/// A whole-input result retains the input reference's address dependency. Otherwise
/// `identity(&xs[i])` would lose xs@items when its return tie is elided. With `in (a, b)`,
/// each input named whole.
fn result_roots(
    signature: &Signature,
    scope: &dz_check::ties::Scope<'_>,
) -> Vec<dz_check::ties::Root> {
    if !signature.sig.ret_ties.is_empty() {
        return signature
            .sig
            .ret_ties
            .iter()
            .filter_map(|path| signature.known.one(scope, path).ok())
            .filter(|path| path.steps.is_empty())
            .map(|path| path.root)
            .collect();
    }
    let mut roots = Vec::new();
    if signature.sig.takes_self.is_some() {
        roots.push(dz_check::ties::Root::SelfValue);
    }
    // The same inputs `call_effects` elides over.
    for (i, param) in signature.sig.params.iter().enumerate() {
        if dz_check::ties::view_input(scope.table, &param.ty) {
            roots.push(dz_check::ties::Root::Param(i));
        }
    }
    if roots.len() == 1 {
        roots
    } else {
        Vec::new()
    }
}

/// What a lookup's result points at as, `(&T)?` read as the `&T` it holds (T-0323), so it is
/// followed as the `^T` it replaced was.
fn view_result(ret: &Ty) -> &Ty {
    match ret {
        Ty::Optional(i) if matches!(**i, Ty::Ref { .. }) => i,
        other => other,
    }
}

/// Returned pointers into an indexed container get the same logical [*] target as
/// indexing, while retaining the allocation tie for address validity. This also works
/// through wrappers such as World::first. `path` is the `in` path `place` came from, none
/// when elided.
fn logical_result(
    signature: &Signature,
    scope: &dz_check::ties::Scope<'_>,
    bindings: &Bindings,
    path: Option<&TiePath>,
    place: &Place,
) -> Place {
    let Some(path) = path else { return place.clone() };
    let Ok(path) = signature.known.one(scope, path) else { return place.clone() };
    let Some(mut target) = bindings.get(path.root) else { return place.clone() };
    let mut ty = match path.root {
        dz_check::ties::Root::SelfValue => signature.self_ty.clone().unwrap_or(Ty::Error),
        dz_check::ties::Root::Param(i) => signature.sig.params[i].ty.clone(),
        dz_check::ties::Root::Static(sym) => super::static_ty(scope.table, sym),
    };
    let mut storage_owner = None;
    for step in path.steps.iter().cloned() {
        match &step {
            Step::Field(name) => {
                let owner = ty.clone();
                let Some(next) = super::field(scope, &ty, name) else { return place.clone() };
                storage_owner = Some((owner, target.clone()));
                ty = next;
            }
            Step::Elements | Step::Element(_) => {
                ty = dz_check::ties::path_element(scope.table, &ty).unwrap_or(Ty::Error);
                storage_owner = None;
            }
            Step::Storage => {
                if let Some((owner, parent)) = storage_owner.take() {
                    let elements = dz_check::ties::elements(scope, &owner);
                    if elements
                        .clone()
                        .flatten()
                        .is_some_and(|t| t.peeled() == view_result(&signature.sig.ret).peeled())
                    {
                        return parent.followed_by(&[Step::Elements]);
                    }
                    // A type that can only be iterated keeps nothing in its storage a
                    // caller is handed but its entries, named whole at `[*]` (spec §6.7):
                    // `HashMap::get_mut` points at one. Left in the storage, a write
                    // through it was a kill no clause could name. (T-0307) An entry that is
                    // an array is one too: a write through it ended nothing (T-0942).
                    let ret = view_result(&signature.sig.ret);
                    let one = matches!(ret, Ty::Ptr { .. } | Ty::Ref { .. })
                        && !matches!(
                            ret.peeled(),
                            Ty::Slice { .. }
                                | Ty::ConstSlice(_)
                                | Ty::Str
                                | Ty::ConstStr
                                | Ty::CStr
                                | Ty::ConstCStr
                                | Ty::RawCStr
                        );
                    if elements == Some(None) && one {
                        return parent.followed_by(&[Step::Elements]);
                    }
                }
            }
            Step::Part(_) => {}
        }
        target = target.followed_by(&[step]);
    }
    place.clone()
}

fn index_signature(recv: &Ty, table: &TypeTable, res: &Resolution) -> Option<Signature> {
    let trait_sym = table.prelude_trait_named("Index")?;
    let recv = recv.peeled();
    if let Some((index, map)) =
        table.resolve_impl(trait_sym, recv, "index", Some(&Ty::Int(ty::IntTy::Usize)), None)
    {
        let imp = &table.impls()[index];
        if let Some(sig) = imp.methods.get("index") {
            return Some(Signature {
                sig: substitute_signature(sig, &map, Some(recv)),
                module: imp.module,
                name: "index".into(),
                self_ty: Some(recv.clone()),
                owner: match recv {
                    Ty::Named { sym, .. } => Some(*sym),
                    _ => None,
                },
                which: Which::Impl(index as u32),
                known: super::Known::default(),
                handed: Vec::new(),
                // `index` returns a reference, which elides whatever its type.
            });
        }
    }
    let sig = table.struct_sig(trait_sym)?.methods.get("index")?.clone();
    Some(Signature {
        sig,
        module: res.symbol(trait_sym).module,
        name: "index".into(),
        self_ty: Some(recv.clone()),
        owner: Some(trait_sym),
        which: Which::Plain,
        known: super::Known::default(),
        handed: Vec::new(),
    })
}

/// Whether `ty` lends, by a `&` or a slice that changes nothing itself, something that holds a view
/// its referent may be changed through: `&[1]&mut List<i32>`. All that is ended through one is
/// memory such a view refers to.
pub(super) fn lends_mutable(ty: &Ty, table: &TypeTable) -> bool {
    match ty {
        Ty::Ref { mutable: false, inner } => dz_check::ties::holds_mutable_view(table, inner),
        Ty::Slice { mutable: false, elem } | Ty::ConstSlice(elem) => {
            dz_check::ties::holds_mutable_view(table, elem)
        }
        _ => false,
    }
}

/// Whether a kill rooted at a view taken by value ends memory it views rather than its own:
/// its path goes on through a field that points. The view moved, dropped or rebound whole
/// does not. A type this cannot look into, a `view` parameter's or a tuple's, may.
fn ends_viewed(body: &hir::Body, table: &TypeTable, kill: &BodyKill) -> bool {
    if matches!(kill.place.steps.as_slice(), [] | [Step::Storage]) {
        return kill.kind == KillKind::Call;
    }
    let mut ty = super::root_ty(body, table, kill.place.local);
    if lends_mutable(&ty, table) {
        return matches!(kill.kind, KillKind::Call | KillKind::Assign | KillKind::Free);
    }
    for (i, step) in kill.place.steps.iter().enumerate() {
        ty = match step {
            Step::Field(name) => match super::part_of(table, &ty, name) {
                Some(field) => {
                    let points = matches!(field, Ty::Ref { .. } | Ty::Ptr { .. })
                        || matches!(field, Ty::Slice { .. } | Ty::Str)
                        || table.placed_as_view(&field);
                    if points {
                        return true;
                    }
                    field
                }
                None => return true,
            },
            Step::Elements | Step::Element(_) => match &ty {
                // What is under an element that points is not the array's (T-1306).
                Ty::Array { elem, .. } if super::points(elem) => {
                    let further = i + 1 < kill.place.steps.len();
                    return further || matches!(**elem, Ty::Ref { .. });
                }
                Ty::Array { elem, .. } => (**elem).clone(),
                // What an element of a `List<&mut T>` refers to (`Analysis::ended_in_elements`).
                Ty::Named { .. } => return kill.place.steps[i + 1..] == [Step::Storage],
                _ => return true,
            },
            Step::Part(super::Index::Walked) => return table.placed_as_view(&ty),
            Step::Storage | Step::Part(_) => return false,
        };
    }
    false
}

/// Whether `kill`, in a view struct's `drop`, ends memory the struct was lent and not its own: its
/// path goes on behind a reference one of the fields is, holds or reaches. The struct whole is its
/// own, whatever is called on it: a clause `kills self` says nothing of what `self` views, as a
/// method that ends that says it by its path. A pointer's memory may be the struct's, and is for
/// the `unsafe` around it to answer for.
fn ends_lent(body: &hir::Body, table: &TypeTable, kill: &BodyKill) -> bool {
    let lent = |ty: &Ty| {
        matches!(ty, Ty::Ref { .. } | Ty::Slice { .. } | Ty::ConstSlice(_) | Ty::Str | Ty::CStr)
    };
    let views = |ty: &Ty| match ty {
        Ty::Named { sym, .. } => table.is_view_struct(*sym),
        Ty::Param(_) | Ty::Assoc(_) => table.placed_as_view(ty),
        _ => false,
    };
    let mut ty = super::root_ty(body, table, kill.place.local);
    for (i, step) in kill.place.steps.iter().enumerate() {
        // The payload of an optional has no step of its own.
        while let Ty::Optional(inner) = ty {
            ty = (*inner).clone();
        }
        if i > 0 && lent(&ty) {
            return true;
        }
        // What a pointer refers to may be the struct's, as a list's array is, whatever is in it.
        if i > 0 && matches!(ty, Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
            return false;
        }
        let next = match step {
            Step::Field(name) => super::part_of(table, &ty, name),
            Step::Elements | Step::Element(_) => match ty.peeled() {
                Ty::Array { elem, .. } => Some((**elem).clone()),
                t if views(t) => return i > 0,
                t => dz_check::ties::path_element(table, t),
            },
            // The memory a container keeps its elements in, or one kind of them.
            Step::Storage | Step::Part(_) => {
                if i > 0 && views(ty.peeled()) {
                    return true;
                }
                continue;
            }
        };
        match next {
            Some(t) => ty = t,
            None => return false,
        }
    }
    // A `&mut` behind an optional or in a tuple, which `if let &mut x = self.list` names whole.
    fn holds(ty: &Ty) -> bool {
        match ty {
            Ty::Ref { mutable, .. } | Ty::Slice { mutable, .. } => *mutable,
            Ty::Optional(inner) | Ty::Array { elem: inner, .. } => holds(inner),
            Ty::Tuple(parts) => parts.iter().any(holds),
            _ => false,
        }
    }
    let within = !kill.place.steps.is_empty();
    match &ty {
        // Written, it is what it refers to that is replaced.
        Ty::Ref { mutable: true, .. } => within,
        Ty::Param(_) | Ty::Assoc(_) => kill.kind == KillKind::Call && views(&ty),
        ty => within && kill.kind == KillKind::Call && holds(ty),
    }
}

/// The step under an `Rc` root that stands for the value of the handles made at birthplace
/// `b` (T-0543): an element of its own, which no other birthplace's is.
fn birth_step(b: u32) -> Step {
    Step::Element(Index::Literal(i128::from(b)))
}
