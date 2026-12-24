//! Structured, per-function tie analysis (spec §6.7).
//!
//! A reference remembers both its logical target and the tie keeping its address valid.
//! For `&xs[i]` these differ: the target is `xs[*]`, but its address is in `xs@items`.
//! A later view of the element's owned allocation follows the target, not that address.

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

use super::{static_of, Bindings, Index, Mismatch, ParameterTie, Place, ReturnTie, Step};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KillKind {
    Call,
    Assign,
    Move,
    Drop,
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
        t if table.placed_as_view(t) => true,
        t => dz_check::ties::owns_memory(table, t),
    }
}

/// The reason a call is not followed when a raw pointer it kills through points at memory
/// the check cannot see; [`super::report`] gives it a help of its own (T-0678).
pub(crate) const RAW_POINTER_KILLED: &str =
    "a raw pointer is passed to a function that kills through it";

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
    /// Views the body hands a list of views it was lent, by the parameter they view and the
    /// parameter holding the list, which its `sends` must say (T-0313).
    pub view_sends: Vec<(LocalId, LocalId, Span)>,
    /// Views of the body's own locals handed to a container of views it was lent, by the
    /// local, the parameter and where: each would dangle once the call returns (T-0313).
    pub view_escapes: Vec<(LocalId, LocalId, Span)>,
    /// What a constant or a default views and hands back that is gone by then: a value it
    /// computed (spec §5.3, T-0771).
    pub dying_views: Vec<Span>,
    pub invalid_uses: Vec<InvalidUse>,
    pub aliased_kills: Vec<AliasedKill>,
    pub invalid_returns: Vec<InvalidReturn>,
    /// Each view a view struct's constructor keeps in a field, with the parameter it is of.
    pub kept: Vec<Kept>,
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
            KillKind::Drop | KillKind::Move => Reach::All,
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
        }
    }

    fn ended_by(&self, kill: &Place, reach: Reach) -> bool {
        self.ended_within(kill, 0, reach)
    }

    /// [`Self::ended_by`] for a write of what is `layers` payloads into `kill`, which leaves
    /// the variants of those as they are: only a view further in may lose its payload.
    fn ended_within(&self, kill: &Place, layers: u32, reach: Reach) -> bool {
        let changed = |p: &Inside| {
            kill.covers(&p.whole)
                && !(p.whole.covers(kill) && p.layers.is_some_and(|mine| mine <= layers))
        };
        if self.payload.as_ref().is_some_and(changed) {
            return true;
        }
        if self.broad && self.tie.covers(kill) {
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
        self.broad && self.target == self.tie && !self.tie.names_a_part()
    }

    fn field(&self, step: Step) -> Self {
        // `hero.pack`, where `hero` may be any actor in the world: still anywhere in it.
        if self.anywhere() {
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
        Self { broad: true, ..self.clone() }
    }

    /// A reference to the payload of the union or optional at this place.
    fn payload(&self) -> Self {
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
}

/// What a scope does when it ends, kept in the order it was declared and run in reverse:
/// a `defer` runs among the drops, so every local declared before it is still alive
/// (spec §6.5, T-0130). This is the order the C++ scope guard gives.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Exit {
    Drop(LocalId),
    Defer(StmtId),
}

struct Analysis<'a> {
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
    /// it ends.
    made: Vec<LocalId>,
    /// Whether what is being walked is a C block of its own inside its statement, where a
    /// temporary with no drop ends too ([`Self::on_its_own`]).
    own_block: bool,
    /// The arrays taken as slices with no `&` written, each a view of its own place
    /// (`storage::arrays_viewed`, T-0769).
    arrays_viewed: HashSet<ExprId>,
    /// The blocks whose last expression is a value something takes. It is part of the
    /// statement the block is in, and what it holds dies with that one; in any other block it
    /// is a statement of its own.
    value_blocks: HashSet<BlockId>,
    /// The expression about to be walked, when it is a statement whose value nothing takes.
    discarded: Option<ExprId>,
    result: BodyAnalysis,
    expected_return: ReturnTie,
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
    /// The call of a `parallel` block being walked, and what its arguments reach, filled in
    /// by [`Self::call_inner`] for that call alone, not for calls inside its arguments.
    parallel: Option<(ExprId, Vec<Access>)>,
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
    writes: std::rc::Rc<crate::rc_writes::RcWrites>,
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
    writes: Option<std::rc::Rc<crate::rc_writes::RcWrites>>,
    /// Only what the body itself frees through its `Rc`s is asked ([`frees_through_rcs`]): what
    /// the functions it calls do is theirs.
    freeing: bool,
    /// What the body gives of its parameters to threads and to calls is asked
    /// ([`given_to_threads`]).
    giving: bool,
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
    let (analysis, _, homes) = analyse(body, table, res, None, Some(homes), None);
    let Some(homes) = homes else { return HomesFound::default() };
    let mut found = HomesFound::default();
    for (source, to, span) in homes.sent {
        let from = homes.sources[source];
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
#[allow(clippy::too_many_arguments)]
pub(crate) fn analyse_regions(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    sites: &[(ExprId, BlockId, bool)],
    homes: &[(ExprId, LocalId)],
    arenas: &[(ExprId, LocalId)],
    params: &[LocalId],
    staying: &Staying,
) -> Vec<Option<RegionRefusal>> {
    let mut regions = Regions {
        sites: sites.iter().map(|(call, block, _)| (*call, *block)).collect(),
        results: sites.iter().map(|(_, _, result)| *result).collect(),
        by_call: sites.iter().enumerate().map(|(i, (call, _, _))| (*call, i)).collect(),
        refused: vec![None; sites.len() + homes.len() + arenas.len() + params.len()],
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
    let Some(mut regions) = analyse(body, table, res, Some(regions), None, Some(staying)).1 else {
        return Vec::new();
    };
    // A `drop` or an operator of a value here may take what these are in, with no call to see.
    if regions.refused.iter().any(Option::is_none) && staying.taken_unseen(body, table) {
        for (i, slot) in regions.refused.iter_mut().enumerate() {
            let site = regions.sites[i].0;
            let at = body.exprs.get(site.0 as usize).map_or(body.span, |e| e.span);
            let why = Refusal::Unfollowed("near a value whose `drop` takes what it holds");
            slot.get_or_insert(RegionRefusal { why, at });
        }
    }
    for (i, (site, _, _)) in sites.iter().enumerate() {
        let copy = !matches!(
            body.expr(*site).kind,
            hir::ExprKind::Call { .. } | hir::ExprKind::StructLit { .. }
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
        expected_exact: Vec::new(),
        expected_plain: Vec::new(),
        expected_anywhere: Vec::new(),
        reported: HashSet::new(),
        unsafe_depth: 0,
        moved_out: Vec::new(),
        contents: Vec::new(),
        shared: Vec::new(),
        shared_births: HashMap::new(),
        regions,
        homes,
        homes_result: Vec::new(),
        parallel: None,
        moved_from: HashMap::new(),
        closure_envs: HashMap::new(),
        closure_locals: HashMap::new(),
        stands_for_views: HashSet::new(),
        dropping: false,
        pointees: HashMap::new(),
        elements: HashMap::new(),
        held_scope: 0,
        made: Vec::new(),
        own_block: false,
        arrays_viewed: dz_check::storage::arrays_viewed(body, table),
        value_blocks: HashSet::new(),
        discarded: None,
        guard_watch: Vec::new(),
        guards_seen: HashSet::new(),
        guards_kept: HashSet::new(),
        drops: None,
        written: Vec::new(),
        guards_open: Vec::new(),
        passes: Vec::new(),
        rc_guard_writes: HashMap::new(),
        signatures: RefCell::default(),
        foreign: false,
    };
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
        // So is a tuple holding one, `(Key<T>, &T)`, which a keyed container's `filter` and
        // `map` hand a closure: each part views what the whole does (T-0446).
        // A plain `T` in one is never given a view (T-0212), so a pack's tuple is a value, whose
        // return under `in xs@home` is a move (T-0963).
        let tuple_of_views =
            matches!(l.ty, Ty::Tuple(_)) && dz_check::ties::holds_view(table, &l.ty, false);
        if super::points(&l.ty) || l.name == "self" || table.placed_as_view(&l.ty) || tuple_of_views
        {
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
            } else if table.placed_as_view(&param.ty) {
                // A view taken by value too: what it views is the caller's, and what is
                // ended through it is ended for the caller.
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
        cx.expr(init);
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
        if l.name != "self" && !super::points(&l.ty) && !table.placed_as_view(&l.ty) {
            cx.kill(Place::local(*local), body.span, KillKind::Drop);
        }
    }
    // What a static loses, a caller sees, unless nothing called this body (D-0094 point 7).
    let entry = entry_point(body, table, res);
    cx.result.actual = super::minimal(
        &cx.result
            .kills
            .iter()
            .filter(|k| {
                external.contains(&k.place.local)
                    || taken.contains(&k.place.local) && ends_viewed(body, table, k)
                    || !entry && super::static_of(k.place.local).is_some()
            })
            .map(|k| k.place.clone())
            .collect::<Vec<_>>(),
    );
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
        cx.result.mismatches =
            super::compare_ties(&ties(&cx.result.declared), &ties(&cx.result.actual));
    }
    if cx.assumed.freeing {
        cx.result.shared_kills = cx.shared_kills();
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

/// A guard on an `Rc` being watched while its block is walked (T-0002).
struct GuardWatch {
    guard: ExprId,
    handle: Vec<Place>,
    depth: usize,
}

/// The `Guarded` nodes of `body` whose guard can be left out, for `dz_c` (spec §14.5,
/// T-0002). Only a body that has a guard on an `Rc` is walked.
pub fn unguarded(body: &Body, table: &TypeTable, res: &Resolution) -> HashSet<ExprId> {
    let rc = res.lookup(res.prelude, "Rc");
    let any = body.exprs.iter().any(|e| match &e.kind {
        hir::ExprKind::Guarded { init, .. } => {
            matches!(&body.expr(*init).kind, hir::ExprKind::Call { callee: Callee::Method { recv, .. }, .. }
                if matches!(body.ty(*recv).peeled_refs(), Ty::Named { sym, .. } if Some(*sym) == rc))
        }
        _ => false,
    });
    if !any {
        return HashSet::new();
    }
    analyse_body(body, table, res).unguarded.into_iter().collect()
}

impl Analysis<'_> {
    /// Where the temporary `e` takes a view of is ([`hir::Body::held`]), which dies as the
    /// block of the statement it is in ends.
    fn temporary(&mut self, e: ExprId) -> Option<Origin> {
        let (_, local) = *self.body.held.iter().find(|(at, _)| *at == e)?;
        if let Some(scope) = self.scopes.get_mut(self.held_scope) {
            if !scope.contains(&Exit::Drop(local)) {
                scope.push(Exit::Drop(local));
            }
        }
        Some(Origin::at(Place::local(local)))
    }

    /// The same of a temporary that holds `held`, `&[s.as_str()]` or a slice of it: what is read
    /// out of it points there.
    fn temporary_holding(&mut self, e: ExprId, held: &[Origin]) -> Option<Origin> {
        let at = self.temporary(e)?;
        if !held.is_empty() {
            let value = Value { views: held.to_vec(), ..Value::default() };
            self.state.insert(at.target.local, value);
        }
        Some(at)
    }

    /// `value`, of the expression `e`, given a place of its own when it is a temporary used where
    /// it is made ([`hir::Body::made`]): a view of it is in that place, and dies with it.
    fn made_here(&mut self, e: ExprId, value: &mut Value) {
        let Some(&(_, local)) = self.body.made.iter().find(|(at, _)| *at == e) else { return };
        // A loop's condition makes another on every pass, where the last one was.
        self.kill(Place::local(local), self.body.expr(e).span, KillKind::Drop);
        if !value.unknown {
            self.state.insert(local, value.clone().held());
        }
        value.places = vec![Origin::at(Place::local(local))];
        if self.own_block || self.table.needs_drop(&self.body.local(local).ty) {
            self.made.push(local);
        } else if let Some(scope) = self.scopes.get_mut(self.held_scope) {
            // Nothing drops it, so only its storage ends, with its block.
            if !scope.contains(&Exit::Drop(local)) {
                scope.push(Exit::Drop(local));
            }
        }
    }

    /// The value of `e`, which runs only sometimes, `b` in `a or b` and `a && b`, or once a
    /// pass, or is a block's value: it is C statements of its own, and the temporaries it makes
    /// end with them, before the rest of the statement reads the value. A view of one is dead
    /// there, and said so there: what reads it next may be an operator, which names no place.
    fn on_its_own(&mut self, e: ExprId) -> Value {
        let outer = (std::mem::take(&mut self.made), std::mem::replace(&mut self.own_block, true));
        let mut value = self.expr(e);
        let span = self.body.expr(e).span;
        self.made_end(span, &mut value);
        // A part copied out, `{ make().ready }`, is where the temporary was, and no view of it.
        let ty = self.body.ty(e);
        let viewing = super::points(ty) || super::contains_views(ty, self.table);
        if self.live && viewing {
            self.read(&Value { views: value.views.clone(), ..Value::default() }, span);
        }
        // Copied or moved out before they end, as a block's value is of its locals: what it was
        // read from is not where it lives (T-0960). A number read out of a value in a region is
        // not in the region either.
        value.places.retain(|o| o.dead.is_none());
        if self.table.plain(ty) && !viewing {
            value.owned.clear();
        }
        (self.made, self.own_block) = outer;
        value
    }

    /// The temporaries of the statement that ends at `span` are dropped, the last made first,
    /// with the views into them, those `value` hands on included.
    fn made_end(&mut self, span: Span, value: &mut Value) {
        for local in std::mem::take(&mut self.made).into_iter().rev() {
            let at = Place::local(local);
            self.kill(at.clone(), span, KillKind::Drop);
            self.state.remove(&local);
            for origin in value.origins_mut() {
                if origin.dead.is_none() && origin.ended_by(&at, Reach::All) {
                    origin.dead = Some(BodyKill { place: at.clone(), span, kind: KillKind::Drop });
                }
            }
        }
    }

    /// Whether `place` is a constant object or a part of one, which is there for the whole
    /// program and views nothing that is not (`storage::constant_object`), so a view of it is
    /// exactly one of nothing that dies.
    fn in_object(&self, place: ExprId) -> bool {
        let mut at = place;
        while let hir::ExprKind::Field { base, .. }
        | hir::ExprKind::TupleIndex { base, .. }
        | hir::ExprKind::Index { base, .. } = self.body.expr(at).kind
        {
            at = base;
        }
        let array = matches!(self.body.ty(at), Ty::Array { .. });
        let object = match &self.body.expr(at).kind {
            hir::ExprKind::Const(_) => array,
            hir::ExprKind::AssocConst { name, .. } => array || dz_check::lift::is_lifted_name(name),
            _ => false,
        };
        object && !self.body.held.iter().any(|(e, _)| *e == at)
    }

    fn targets(&self, expression: ExprId, value: &Value) -> Vec<Origin> {
        // An `own` pointer is not a view in a signature, but what it denotes is still
        // the memory behind it, never the field holding it.
        let ty = self.body.ty(expression);
        if super::points(ty) || matches!(ty, Ty::OwnPtr { .. }) {
            value.views.clone()
        } else {
            value.places.clone()
        }
    }

    fn field(&mut self, base: ExprId, index: usize) -> Value {
        let value = self.expr(base);
        // A payload's fields are read like a struct's (`case Circle(&c)`, then `c.r`).
        let field = match self.body.ty(base).peeled() {
            Ty::Named { sym, args } => self
                .table
                .struct_sig(*sym)
                .and_then(|s| s.fields.get(index))
                .map(|f| (*sym, args, f)),
            Ty::Variant(sym, variant, args) => match self.table.get(*sym) {
                Some(ItemSig::Union { variants, .. }) => variants
                    .get(*variant)
                    .and_then(|v| v.fields.get(index))
                    .map(|f| (*sym, args, f)),
                _ => None,
            },
            _ => None,
        };
        let Some((sym, args, field)) = field else {
            // `Error` and `SourceLocation` hold numbers and static text: a location is
            // static storage, and every message is, since `e.message = …` takes nothing
            // else (spec §9.2). Nothing a body does ends a view of one.
            if matches!(self.body.ty(base).peeled_refs(), Ty::Builtin(_)) {
                return Value { owned: value.owned, ..Value::default() };
            }
            self.unchecked(self.body.expr(base).span, "field storage is not known");
            self.lost(&value.owned, "a field the check cannot follow", self.body.expr(base).span);
            return Value::default();
        };
        let sym = &sym;
        let field_ty = self.table.field_types(*sym, args, std::slice::from_ref(field)).remove(0);
        let places = self
            .targets(base, &value)
            .iter()
            .map(|o| o.field(Step::Field(super::canonical_field(self.table, *sym, &field.name))))
            .collect::<Vec<_>>();
        let mut views = Vec::new();
        let mut unknown = false;
        if super::points(&field_ty) || matches!(field_ty, Ty::OwnPtr { .. }) {
            if field.tie.is_some() && matches!(field_ty, Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
                views = places
                    .iter()
                    .map(|o| {
                        if o.anywhere() {
                            return o.clone();
                        }
                        let place = o.target.followed_by(&[Step::Storage]);
                        Origin {
                            target: place.clone(),
                            tie: place,
                            broad: false,
                            // What a pointer owns is not inline in a payload: dropping
                            // the payload ends it as owned memory instead.
                            payload: None,
                            dead: o.dead.clone(),
                            unsaid: None,
                        }
                    })
                    .collect();
            } else if self.table.placed_as_view(self.body.ty(base).peeled_refs())
                && !matches!(field_ty, Ty::Ptr { .. } | Ty::OwnPtr { .. })
            {
                // A view field of a view struct points where the struct's views do (D-0093).
                // A local's are in its state; a parameter's or `self`'s are the field itself,
                // which the struct's tie names: `m_slice` is `self@items` where it declares
                // `tie @items = m_slice`, so `&m_slice[i]` is in `self@items`.
                let targets = self.targets(base, &value);
                for (o, field_place) in targets.iter().zip(&places) {
                    let held = self.kept_in(o).unwrap_or_else(|| vec![field_place.clone()]);
                    for h in held {
                        if !views.contains(&h) {
                            views.push(h);
                        }
                    }
                }
                unknown = views.is_empty();
            } else {
                unknown = true;
            }
        }
        // A struct made where its field is read, `V{ xs: [s.as_str()] }.xs`, is in no place, and
        // the field points where the struct's views do all the same.
        let raw = matches!(field_ty, Ty::Ptr { .. } | Ty::OwnPtr { .. });
        if places.is_empty() && views.is_empty() && !raw && self.holds_views(&field_ty) {
            views = value.held_views();
            unknown = value.unknown || views.is_empty();
        }
        let places = places.into_iter().map(|o| self.canonical(o)).collect();
        let views = views.into_iter().map(|o| self.canonical(o)).collect();
        // A field of a value in a region is in it too: moving one out takes region memory.
        // A field of a value that holds no view holds none either: a reference or slice
        // field of a type's description, say. Not a raw pointer field, which stays untied
        // (spec §6.7, T-0114) wherever it was read from.
        if value.exact && unknown && !matches!(field_ty, Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
            unknown = false;
        }
        let exact = value.exact && !unknown;
        Value {
            places,
            views,
            unknown,
            parts: Vec::new(),
            vouched: false,
            owned: value.owned,
            exact,
        }
    }

    /// The views held at `base`, whose value is `value`, where each place it may be is in a
    /// local that keeps views ([`Self::kept_in`]) or is known to hold none. `None` where one
    /// is not.
    fn kept_at(&self, base: ExprId, value: &Value) -> Option<Value> {
        let places = self.targets(base, value);
        let mut views: Vec<Origin> = Vec::new();
        for origin in &places {
            let Some(kept) = self.kept_in(origin) else {
                let held = self.state.get(&origin.target.local)?;
                if held.exact && !held.unknown {
                    continue;
                }
                return None;
            };
            for held in kept {
                if !views.contains(&held) {
                    views.push(held);
                }
            }
        }
        let exact = views.is_empty();
        (!places.is_empty()).then(|| Value { views, exact, ..Value::default() })
    }

    /// The local tuple `t.0.1` is a part of, and the indices down to it.
    fn tuple_path(&self, id: ExprId) -> Option<(LocalId, Vec<usize>)> {
        match self.body.expr(id).kind {
            hir::ExprKind::TupleIndex { base, index } => {
                let (local, mut path) = self.tuple_path(base)?;
                path.push(index);
                Some((local, path))
            }
            hir::ExprKind::Local(local) if matches!(self.body.ty(id), Ty::Tuple(_)) => {
                Some((local, Vec::new()))
            }
            _ => None,
        }
    }

    /// `t.0`: the views that part holds, apart from the other parts', and its place in
    /// `t`. The tuple is not read as a whole, so `t.1` is fine after a kill that ended
    /// the view in `t.0`; reading the part is left to the caller, which knows the span.
    /// `local`, holding `value`, read at `span` inside every `parallel for` it is from
    /// outside of: each `Rc` type it reaches, and what it reaches, for the checks at the end
    /// of the loop ([`Self::pass_handle_reads`], [`Self::pass_alias_reads`]). Every read of a
    /// local comes here, the `Local` arm's and a tuple part's, which reads its tuple directly.
    fn pass_read(&mut self, local: LocalId, value: &Value, span: Span) {
        if self.passes.iter().any(|frame| local.index() < frame.first_local) {
            self.thread_local_lent(&value.views, span);
        }
        for frame in &mut self.passes {
            if local.index() >= frame.first_local {
                continue;
            }
            let ty = &self.body.local(local).ty;
            for rc in self.table.handles_reached(ty) {
                frame.handles.push((rc, span));
            }
            if frame.subject_root != Some(local) && static_of(local).is_none() {
                let mut reach = vec![Origin::at(Place::local(local))];
                reach.extend(value.views.iter().cloned());
                frame.reads.push((local, reach, span));
            }
        }
    }

    fn tuple_part(&mut self, id: ExprId) -> Value {
        let hir::ExprKind::TupleIndex { base, index } = self.body.expr(id).kind else {
            return self.expr(id);
        };
        let by_value = matches!(self.body.ty(base), Ty::Tuple(_));
        let value = match self.body.expr(base).kind {
            hir::ExprKind::Local(local) if by_value => {
                let mut value = self.state.get(&local).cloned().unwrap_or_default();
                self.pass_read(local, &value, self.body.expr(base).span);
                value.places = vec![Origin::at(Place::local(local))];
                value
            }
            hir::ExprKind::TupleIndex { .. } => self.tuple_part(base),
            _ => self.expr(base),
        };
        let ty = self.body.ty(id).clone();
        // A plain `T` part is never a view (D-0093); nor is static text.
        let carries = super::points(&ty) || self.holds_views(&ty);
        let mut part = if by_value && (!value.parts.is_empty() || !carries) {
            value.part(index)
        } else if by_value && !value.unknown && !value.views.is_empty() {
            // A tuple a call returned is in the call's tie as a whole (§6.7).
            Value { views: value.views.clone(), ..Value::default() }
        } else if by_value && value.exact && !value.unknown {
            // A tuple that holds no view has parts that hold none.
            Value { exact: true, ..Value::default() }
        } else if let Some(kept) = carries.then(|| self.kept_at(base, &value)).flatten() {
            // One in a view struct, an array or a list this body holds: its views are kept
            // with that local's, whole.
            kept
        } else {
            if carries {
                self.unchecked(
                    self.body.expr(id).span,
                    "tuple field provenance is not modeled yet",
                );
            }
            Value { unknown: carries, ..Value::default() }
        };
        // A part is a place under the tuple wherever the tuple is, a field, an element or
        // behind a reference, as a field is under its struct (T-0942). No clause can write
        // `t.0`, so there a kill in one is a kill of the tuple whole ([`super::ties`]).
        part.places = self
            .targets(base, &value)
            .iter()
            .map(|o| o.field(Step::Field(index.to_string())))
            .collect();
        // A region the tuple is in as a whole may be any part's.
        for site in &value.owned {
            if !part.owned.contains(site) {
                part.owned.push(*site);
            }
        }
        part
    }

    /// `origin` with its places spelt as the ties that name them ([`super::canonicalize`]):
    /// `m_data[i]` inside a `List` is `self[*]`, and a `SlotMap`'s second list its
    /// `@items`, as the first is.
    fn canonical(&self, mut origin: Origin) -> Origin {
        let canon = |p: &Place| {
            super::canonical_place(
                self.table,
                self.res,
                &super::root_ty(self.body, self.table, p.local),
                p,
            )
        };
        origin.target = canon(&origin.target);
        origin.tie = canon(&origin.tie);
        // Compared with the signature's places by the return check, so spelt as they are.
        origin.payload = origin.payload.map(|p| Inside { whole: canon(&p.whole), ..p });
        origin
    }

    fn index_origins(&mut self, base: ExprId, value: &Value, span: Span) -> Vec<Origin> {
        self.index_origins_at(base, value, None, span)
    }

    /// Which element an index expression names, when that can be told without running it:
    /// a literal, or a local that is not `mut`, plus or minus a literal (spec §6.7).
    fn index_key(&self, index: ExprId) -> Option<Index> {
        let constant = |e: ExprId| match self.body.expr(e).kind {
            hir::ExprKind::Int(v) => Some(v),
            _ => None,
        };
        let fixed = |e: ExprId| match self.body.expr(e).kind {
            hir::ExprKind::Local(l) if !self.body.local(l).mutable && static_of(l).is_none() => {
                Some(l)
            }
            _ => None,
        };
        // Index arithmetic wraps at the index type's width (§5.1), so `i + c` and `i + d` are
        // apart only where `c - d` is no multiple of 2^width: `i + 18446744073709551615` is
        // `i - 1` on a `usize`. An offset under half that span keeps any two apart, and is
        // every offset a program writes; a larger one is no key at all (T-0390).
        // The narrowest target's width, so two keys apart here are apart on every target,
        // and this analysis need not know which it is building for (T-0660).
        let span = match self.body.ty(index) {
            Ty::Int(t) => {
                let (lo, hi) = t.range(32);
                hi - lo + 1
            }
            _ => 0,
        };
        let small = |c: i128| c == 0 || c.unsigned_abs() * 2 < span.unsigned_abs();
        let offset = |l: LocalId, c: i128| small(c).then_some(Index::Offset(l, c));
        match &self.body.expr(index).kind {
            hir::ExprKind::Int(v) => Some(Index::Literal(*v)),
            hir::ExprKind::Local(_) => fixed(index).map(|l| Index::Offset(l, 0)),
            hir::ExprKind::Binary { op: hir::BinaryOp::Add, lhs, rhs } => {
                match (fixed(*lhs), constant(*rhs), constant(*lhs), fixed(*rhs)) {
                    (Some(l), Some(c), _, _) | (_, _, Some(c), Some(l)) => offset(l, c),
                    _ => None,
                }
            }
            hir::ExprKind::Binary { op: hir::BinaryOp::Sub, lhs, rhs } => {
                offset(fixed(*lhs)?, constant(*rhs)?.checked_neg()?)
            }
            _ => None,
        }
    }

    /// Where `base[index]` is: [`Self::index_origins`], with the element named by `key`
    /// where it is known.
    fn index_origins_at(
        &mut self,
        base: ExprId,
        value: &Value,
        key: Option<Index>,
        span: Span,
    ) -> Vec<Origin> {
        let element = key.map_or(Step::Elements, Step::Element);
        let targets = self.targets(base, value);
        match self.body.ty(base).peeled_refs() {
            Ty::Named { .. } => {
                let Some(signature) = index_signature(self.body.ty(base), self.table, self.res)
                else {
                    self.unchecked(span, "the indexed element's storage is unknown");
                    return Vec::new();
                };
                let result =
                    self.invoke(&signature, Some(value), &[], &[], &Handles::default(), span);
                let mut elements = Vec::new();
                // Each possible receiver has its own result provenance. Keep its
                // logical element path even when the returned address is @items.
                for parent in &targets {
                    if parent.anywhere() {
                        elements.push(parent.clone());
                        continue;
                    }
                    for origin in &result.views {
                        if parent.target.covers(&origin.target) {
                            let mut origin = origin.clone();
                            origin.target =
                                parent.target.followed_by(std::slice::from_ref(&element));
                            elements.push(origin);
                        }
                    }
                }
                elements
            }
            Ty::Ptr { .. } | Ty::OwnPtr { .. } => {
                // An element behind a tied pointer is the type's `[*]` where it declares
                // `tie [*] = m_data[*]`; its address stays valid as long as the storage.
                let elements: Vec<Origin> = targets
                    .iter()
                    .map(|o| {
                        let storage = o.target.steps.last() == Some(&Step::Storage);
                        let mut e = o.field(Step::Elements);
                        if storage {
                            e.tie = o.tie.clone();
                        }
                        self.canonical(e)
                    })
                    .collect();
                if elements.iter().any(|o| o.target.steps.contains(&Step::Storage)) {
                    self.incomplete(span, "the type declares no `tie [*]` for this pointer");
                } else if targets.iter().any(|o| o.target.steps.last() == Some(&Step::Storage)) {
                    // Uses are followed through `[*]` all the same; only the summary is not
                    // held to the clause. std's clauses over raw storage are written by hand
                    // and trusted (§6.7): a move from one slot of `[*]` to another, or into a
                    // fresh buffer that becomes `m_data`, would read as killing `self[*]`.
                    // deferred: T-0116 checks these clauses in debug builds instead.
                    self.incomplete(span, "a body over a tied pointer's elements is trusted");
                }
                elements
            }
            _ => targets.iter().map(|o| o.field(element.clone())).collect(),
        }
    }

    /// The container a `for` walks through `Iterable::iter` or `IterableMut::iter_mut`, the
    /// call the checker writes for `for e in xs` (spec §10.4); `None` for anything else.
    fn iterated_container(&self, subject: ExprId) -> Option<ExprId> {
        let hir::ExprKind::Call { callee: Callee::Method { recv, owner, name, .. }, args } =
            &self.body.expr(subject).kind
        else {
            return None;
        };
        let walks = [("Iterable", "iter"), ("IterableMut", "iter_mut")]
            .iter()
            .any(|(t, m)| name == m && self.table.prelude_trait_named(t) == Some(*owner));
        (walks && args.is_empty()).then_some(*recv)
    }

    /// What a `for` over a view struct walks (spec §6.7, D-0093, T-0206): the memory the
    /// struct views, read from the local holding it or, for a temporary such as `one(xs)`,
    /// from what the expression carries. `None` for anything else, or a view not known.
    fn iterated_view(&self, subject: ExprId, value: &Value) -> Option<Vec<Origin>> {
        if !self.table.placed_as_view(self.body.ty(subject).peeled()) || value.unknown {
            return None;
        }
        let mut viewed: Vec<Origin> = Vec::new();
        // Whether some input was a local view of nothing that dies, a `&str` given a literal:
        // the words of `t.split_whitespace()` are in the literal, which no place names
        // (spec §6.7, T-0580).
        let mut of_static = false;
        for origin in value.places.iter().chain(&value.views) {
            let held = match self.what_it_views(origin) {
                Some(held) => held,
                None if origin.target.steps.is_empty() && self.views_only_statics(origin) => {
                    of_static = true;
                    continue;
                }
                // A view parameter stands for what it views, the caller's (D-0093): its
                // elements are named under it, as a reference parameter's are.
                None if origin.target.steps.is_empty()
                    && self.body.params.contains(&origin.target.local) =>
                {
                    vec![origin.clone()]
                }
                // A local view struct whose views are not known: nothing to follow.
                None if origin.target.steps.is_empty()
                    && self.table.placed_as_view(
                        super::local_ty(self.body, self.table, origin.target.local).peeled(),
                    ) =>
                {
                    return None
                }
                None => vec![origin.clone()],
            };
            for o in held {
                if !viewed.contains(&o) {
                    viewed.push(o);
                }
            }
        }
        (!viewed.is_empty() || of_static).then_some(viewed)
    }

    /// Whether `origin` is a local view that holds exactly nothing that dies: a `&str` local
    /// given a literal, whose value is known and views no place.
    fn views_only_statics(&self, origin: &Origin) -> bool {
        let local = origin.target.local;
        self.table.placed_as_view(super::local_ty(self.body, self.table, local).peeled())
            && self
                .state
                .get(&local)
                .is_some_and(|v| v.exact && !v.unknown && v.views.is_empty() && v.places.is_empty())
    }

    /// Where each element of the container `base` denotes is, as a loop over it sees them.
    /// Through `Index` they are what `&xs[i]` points into, slot and owned memory apart;
    /// a type that can only be iterated has its elements named whole at `[*]` (§6.7), so
    /// any kill under the container ends them.
    fn iterated_origins(&mut self, base: ExprId, value: &Value, span: Span) -> Vec<Origin> {
        if index_signature(self.body.ty(base), self.table, self.res).is_some() {
            return self.index_origins(base, value, span);
        }
        self.targets(base, value)
            .iter()
            .map(|o| {
                if o.anywhere() {
                    return o.clone();
                }
                Origin {
                    target: o.target.followed_by(&[Step::Elements]),
                    tie: o.target.clone(),
                    broad: true,
                    payload: None,
                    dead: o.dead.clone(),
                    unsaid: None,
                }
            })
            .collect()
    }

    fn call(&mut self, callee: &Callee, args: &[ExprId], expression: ExprId) -> Value {
        let mut result = self.call_inner(callee, args, expression);
        if self.live {
            self.rc_values_written(callee, args, expression);
            if !self.passes.is_empty() {
                let w = self.call_writes(callee, args);
                let at = self.body.expr(expression).span;
                if w.every {
                    self.pass_writes_handle(None, at, true);
                }
                for (rc, _) in w.rcs {
                    self.pass_writes_handle(Some(rc), at, true);
                }
            }
        }
        if let Some(r) = &mut self.regions {
            for site in std::mem::take(&mut r.result) {
                if !result.owned.contains(&site) {
                    result.owned.push(site);
                }
            }
        }
        for source in std::mem::take(&mut self.homes_result) {
            if !result.owned.contains(&source) {
                result.owned.push(source);
            }
        }
        // An element taken out of a container is in whatever region the values stored
        // into it were (T-0145): `pop`, `remove`, `HashMap::replace`.
        for site in self.taken_out(callee, expression) {
            if !result.owned.contains(&site) {
                result.owned.push(site);
            }
        }
        result
    }

    /// Where each handle of the program may have been made (T-0543), when the whole program
    /// is known; `None` where only signatures are read, and every `Rc<T>`'s value is one
    /// place.
    fn births(&self) -> Option<&crate::births::Births> {
        self.assumed.writes.as_deref().map(|w| &w.births)
    }

    /// Add to `into` the birthplaces of the handles argument `e` reaches.
    fn births_reached(&self, e: ExprId, into: &mut Option<crate::births::BirthSet>) {
        if let (Some(births), Some(all)) = (self.births(), into.as_mut()) {
            all.union(&births.reached(self.table, self.res, self.body, e));
        }
    }

    /// What argument or receiver `e` reaches through the `Rc`s and `Weak`s in it, one access
    /// for each type of value, with the birthplaces of the handles it reaches when known.
    fn handle_accesses(&self, e: ExprId, write: bool, at: Span) -> Vec<Access> {
        let mut found = handles(self.table, self.body.ty(e), write, at);
        if let Some(births) = self.births() {
            let reached = births.reached(self.table, self.res, self.body, e);
            for a in &mut found {
                a.births = Some(reached.clone());
            }
        }
        found
    }

    /// What the call `callee(args)` writes through `Rc`s in the bodies it runs, worked out
    /// over the whole program (T-0544); nothing where only signatures are read.
    fn call_writes(&self, callee: &Callee, args: &[ExprId]) -> crate::rc_writes::Writes {
        match &self.assumed.writes {
            Some(w) => w.call(self.table, self.res, self.body, callee, args),
            None => crate::rc_writes::Writes::default(),
        }
    }

    /// See [`BodyAnalysis::shared_kills`].
    fn shared_kills(&self) -> Vec<(Ty, Vec<Step>)> {
        if !self.result.incomplete.is_empty() || !self.result.unfollowed.is_empty() {
            return self.shared.iter().map(|(t, _)| (t.clone(), Vec::new())).collect();
        }
        let mut out: Vec<(Ty, Vec<Step>)> = Vec::new();
        for k in &self.result.kills {
            let Some((ty, _)) = self.shared.iter().find(|(_, r)| *r == k.place.local) else {
                continue;
            };
            // Past the pointer and the handle's birthplace: the guard itself going is no write.
            let Some([Step::Storage, _, path @ ..]) = k.place.steps.get(..) else { continue };
            if !self.owns_memory(&k.place) {
                continue;
            }
            let freed = (ty.clone(), path.to_vec());
            if !out.contains(&freed) {
                out.push(freed);
            }
        }
        out
    }

    /// Those of `handles` whose values the call may take a view into: it opens one that may
    /// be the same. `push(kid)` opens none (T-0817).
    fn opened(&self, handles: &Handles, callee: &Callee, args: &[ExprId]) -> Handles {
        let some = !handles.receiver.is_empty() || handles.params.iter().any(|p| !p.is_empty());
        let known = some && !self.shared.is_empty() && self.assumed.writes.is_some();
        let w = known.then(|| self.call_writes(callee, args));
        let opens = |held: &Vec<Ty>| -> Vec<Ty> {
            let kept = |t: &&Ty| w.as_ref().is_none_or(|w| w.opens(self.table, t));
            held.iter().filter(kept).cloned().collect()
        };
        Handles {
            receiver: opens(&handles.receiver),
            params: handles.params.iter().map(opens).collect(),
        }
    }

    /// Where the values of `root`'s type may be that handles made at `births` hold, or all of
    /// them where that is not known: only those this body has views of (T-0543).
    fn values_of(&self, root: LocalId, births: Option<&crate::births::BirthSet>) -> Vec<Place> {
        let steps: Vec<Step> = match (births, self.shared_births.get(&root)) {
            (Some(b), Some(here)) => {
                here.iter().filter(|x| b.contains(*x)).map(birth_step).collect()
            }
            (Some(_), None) => Vec::new(),
            (None, _) => vec![Step::Elements],
        };
        let at = |step| Place::local(root).followed_by(&[Step::Storage, step]);
        steps.into_iter().map(at).collect()
    }

    /// A call may not free, through an `Rc` it reaches some other way, what its receiver or one
    /// of its arguments views (spec §14.5, D-0185): inside it they are taken as separate, so the
    /// view would be read after. Tested by path, so a function that replaces `names` may be
    /// given a view of `children`; what each frees is worked out from the bodies.
    fn freed_through_an_rc(
        &mut self,
        callee: &Callee,
        (recv, called): (Option<&Value>, Option<&Value>),
        args: &[ExprId],
        values: &[Value],
        expression: ExprId,
    ) {
        if self.shared.is_empty() || self.assumed.writes.is_none() {
            return;
        }
        // What is given: the receiver, each argument, and a closure called, which hands its
        // body what it captured as arguments are handed.
        let mut given: Vec<(String, Option<Span>, Vec<Origin>)> = Vec::new();
        if let Some(r) = recv {
            let at = if r.places.is_empty() { &r.views } else { &r.places };
            given.push(("self".into(), None, at.clone()));
        }
        let names = self.signature(callee, args, expression);
        let name = |i: usize| {
            let p = names.as_ref().and_then(|s| s.sig.params.get(i));
            p.map_or_else(|| "an argument".to_owned(), |p| p.name.clone())
        };
        for (i, (a, v)) in args.iter().zip(values).enumerate() {
            given.push((name(i), Some(self.body.expr(*a).span), v.held_views()));
        }
        if let (Callee::Value(f), Some(v)) = (callee, called) {
            let at = self.body.expr(*f).span;
            given.push(("the closure".into(), Some(at), v.held_views()));
        }
        let shared = |o: &Origin| self.shared.iter().any(|(_, root)| *root == o.target.local);
        given.retain(|(.., origins)| origins.iter().any(shared));
        if given.is_empty() {
            return;
        }
        let written = self.call_writes(callee, args);
        let freed = self.places_freed(&written);
        let span = self.body.expr(expression).span;
        for (other, other_span, origins) in given {
            let meets = |f: &&Place| {
                origins.iter().any(|o| o.ended_by(f, Reach::Owned) || o.target.covers(f))
            };
            let Some(killed) = freed.iter().find(meets) else { continue };
            if self.reported.insert(span) {
                self.result.aliased_kills.push(AliasedKill {
                    span,
                    killed: killed.clone(),
                    through: String::new(),
                    other,
                    other_span,
                    by_handle: true,
                });
            }
            return;
        }
    }

    /// Where the locals not yet bound begin, for a `parallel for _ in …`, which names none of its
    /// own to tell what is from outside it (T-0943): locals are numbered as they are written.
    fn next_local(&self) -> usize {
        let temporary =
            |l: &LocalId| self.body.held.iter().chain(&self.body.made).any(|t| t.1 == *l);
        let exits = self.scopes.iter().flatten().filter_map(|e| match e {
            Exit::Drop(l) => Some(*l),
            _ => None,
        });
        let bound = self.state.keys().copied().chain(exits).chain(self.body.params.iter().copied());
        bound
            .filter(|l| l.index() < self.body.locals.len() && !temporary(l))
            .map(|l| l.index() + 1)
            .max()
            .unwrap_or(0)
    }

    /// A pass of the innermost `parallel for` being walked writes the value of an `Rc` at
    /// `at`: any two `Rc`s of a type may hold one value, so another pass may write it too
    /// (spec §22.4, T-0544).
    fn pass_writes_handle(&mut self, rc: Option<Ty>, at: Span, call: bool) {
        let Some(frame) = self.passes.last() else { return };
        let w = PassWritesHandle { rc, at, call, subject: frame.subject };
        if !self.result.pass_handle_writes.contains(&w) {
            self.result.pass_handle_writes.push(w);
        }
    }

    /// A call that may write the value of an `Rc` ends this body's views into the value of
    /// every `Rc` whose value may be the same (spec §14.5, T-0527). A callee writes one through
    /// a handle it reaches writably, `&mut` or given by value, and no clause says it: in its
    /// body the value is one place for its type, under no parameter. So the call is taken to
    /// write the value of each `Rc` type its writable arguments and receiver reach, of each a
    /// closure given to it captures other than through `&`, and of every one when it calls a
    /// `view fn` whose captures are not known. `std`'s functions write none of their own: its
    /// generic code cannot open a caller's `T`, only call what the program wrote for it, which
    /// `written` counts; and `Rc`'s and `Weak`'s own methods only count owners.
    /// What dies is what the value owns: a view of a plain field, `n.hits`, still reads valid
    /// memory, as after a write of the field.
    fn rc_values_written(&mut self, callee: &Callee, args: &[ExprId], expression: ExprId) {
        if self.shared.is_empty() || self.assumed.freeing {
            return;
        }
        // What the callee's body writes, through handles of any kind: one it is lent through
        // `&` and clones, one it reaches through a `#[thread_local]` (T-0544).
        let written = self.call_writes(callee, args);
        let read_only = |t: &Ty| {
            matches!(
                t,
                Ty::Ref { mutable: false, .. }
                    | Ty::Slice { mutable: false, .. }
                    | Ty::ConstSlice(_)
            )
        };
        let prelude = |sym: SymbolId, trait_too: bool| {
            let s = self.res.symbol(sym);
            s.module == self.res.prelude && (trait_too || s.kind != dz_resolve::SymbolKind::Trait)
        };
        let in_std = match callee {
            Callee::Fn { sym, .. } => prelude(*sym, false),
            Callee::Ctor { owner, .. } | Callee::Assoc { owner, .. } => prelude(*owner, false),
            // A trait's method may run the program's own implementation.
            // but on a type of `std`'s, `ds[0]`, it runs `std`'s; what that runs of the
            // program's is in `written` (T-0796).
            Callee::Method { recv, owner, .. } | Callee::BaseMethod { recv, owner, .. } => {
                let on = self.body.ty(*recv).peeled().named();
                prelude(*owner, on.is_some_and(|s| prelude(s, false)))
            }
            _ => false,
        };
        self.writes_freed(&written, self.body.expr(expression).span);
        // What the call is given a handle to write: its types, and the birthplaces of each, or
        // `None` where one is not known.
        let mut births = self.births().map(|_| crate::births::BirthSet::default());
        let mut reached: Vec<Ty> = Vec::new();
        let mut every = written.every;
        // A closure's captures are what it is given: one bound here is known, any other
        // function value may capture anything.
        let closure_of = |this: &Self, mut e: ExprId| {
            if let hir::ExprKind::Move(inner) = this.body.expr(e).kind {
                e = inner;
            }
            if let hir::ExprKind::Local(l) = this.body.expr(e).kind {
                e = this.closure_locals.get(&l).copied().unwrap_or(e);
            }
            this.closure_envs.get(&e).map(|env| env.iter().map(|(c, _)| *c).collect::<Vec<_>>())
        };
        let captured = |this: &Self, captures: Vec<ExprId>, reached: &mut Vec<Ty>| {
            // A capture is a reference to what it captures, or the value moved in: through
            // `&` it still writes what a `&mut` it captured points at.
            for c in captures {
                let t = match this.body.ty(c) {
                    Ty::Ref { mutable: false, inner } => inner.as_ref(),
                    t => t,
                };
                let writes = match t {
                    Ty::Ref { mutable, .. } | Ty::Ptr { mutable, .. } => *mutable,
                    _ => !matches!(this.body.ty(c), Ty::Ref { mutable: false, .. }),
                };
                if writes {
                    reached.extend(this.table.handles_reached(t));
                }
            }
        };
        if let Callee::Value(f) = callee {
            match closure_of(self, *f) {
                Some(captures) => {
                    births = None;
                    captured(self, captures, &mut reached)
                }
                None => every = self.table.holds_view_fn(self.body.ty(*f)),
            }
        }
        if every {
            births = None;
        }
        if !in_std {
            let signature = self.signature(callee, args, expression);
            if let Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } = callee {
                if signature.as_ref().is_none_or(|s| s.sig.takes_self != Some(false)) {
                    reached.extend(self.table.handles_reached(self.body.ty(*recv)));
                    self.births_reached(*recv, &mut births);
                }
            }
            for (i, arg) in args.iter().enumerate() {
                if matches!(self.body.expr(*arg).kind, hir::ExprKind::DefaultArg(_)) {
                    continue;
                }
                let ty = self.body.ty(*arg);
                let param_reads = signature
                    .as_ref()
                    .and_then(|s| s.sig.params.get(i))
                    .is_some_and(|p| read_only(&p.ty));
                if !read_only(ty) && !param_reads {
                    reached.extend(self.table.handles_reached(ty));
                    self.births_reached(*arg, &mut births);
                }
            }
        }
        for arg in args {
            if let Some(captures) = closure_of(self, *arg) {
                births = None;
                captured(self, captures, &mut reached);
            }
        }
        let span = self.body.expr(expression).span;
        self.values_written(reached, every, births.as_ref(), span);
    }

    /// The values of the `Rc`s `reached`, or of `every` one, are written at `at`, through
    /// handles made at `births` when that is known: this body's views of what they own end.
    fn values_written(
        &mut self,
        reached: Vec<Ty>,
        every: bool,
        births: Option<&crate::births::BirthSet>,
        at: Span,
    ) {
        for (ty, root) in self.shared.clone() {
            if every || reached.iter().any(|rc| self.table.handles_meet(&ty, rc)) {
                // Only the values of the handles written through, where their birthplaces
                // are known, and only those this body has views of can be ended: one kill
                // each, not one for every birthplace the call may write, which may be
                // thousands.
                for value in self.values_of(root, births) {
                    self.kill(value, at, KillKind::Call);
                }
            }
        }
        self.now_written(reached);
    }

    /// `w` is written at `at`: this body's views of what it frees end, each by its path in the
    /// value (D-0185).
    fn writes_freed(&mut self, w: &crate::rc_writes::Writes, at: Span) {
        for freed in self.places_freed(w) {
            self.kill(freed, at, KillKind::Call);
        }
        self.now_written(w.rcs.iter().map(|(t, _)| t.clone()));
    }

    /// Where, in the values this body has views of, `w` frees something.
    fn places_freed(&self, w: &crate::rc_writes::Writes) -> Vec<Place> {
        let mut out: Vec<Place> = Vec::new();
        for (ty, root) in &self.shared {
            if w.every {
                out.extend(self.values_of(*root, None));
                continue;
            }
            for (rc, births, path) in &w.frees {
                if self.table.handles_meet(ty, rc) {
                    let at = self.values_of(*root, self.births().map(|_| births));
                    out.extend(at.into_iter().map(|p| p.followed_by(path)));
                }
            }
        }
        out
    }

    /// Notes the types of `Rc` whose values were written, for [`Self::guards_dropped`].
    fn now_written(&mut self, tys: impl IntoIterator<Item = Ty>) {
        if self.drops.is_some() {
            for ty in tys {
                if !self.written.contains(&ty) {
                    self.written.push(ty);
                }
            }
        }
    }

    /// Values of the types `tys` die at `at`: what their `drop`s, their fields' and their
    /// elements' write through a handle ends this body's views of it, as a call that wrote it
    /// would (spec §14.5, T-0795). `value` is one being handed on past the drop.
    fn dropped(&mut self, tys: &[Ty], at: Span, value: &mut Value) {
        let Some(writes) = self.assumed.writes.clone() else { return };
        for ty in tys {
            self.writes_end(writes.drop_of(self.table, ty), at, value);
        }
    }

    /// Code no line of the program calls by name, a `drop` or a `clone`, writes `w` at `at`.
    fn writes_end(&mut self, w: crate::rc_writes::Writes, at: Span, value: &mut Value) {
        if !w.is_empty() {
            if !self.passes.is_empty() {
                if w.every {
                    self.pass_writes_handle(None, at, true);
                }
                for (rc, _) in &w.rcs {
                    self.pass_writes_handle(Some(rc.clone()), at, true);
                }
            }
            self.held.push(std::mem::take(value));
            self.writes_freed(&w, at);
            *value = self.held.pop().unwrap_or_default();
        }
    }

    /// `local` goes out of scope at `at`, and is dropped there unless it was moved out.
    fn local_dropped(&mut self, local: LocalId, at: Span, value: &mut Value) {
        if self.drops.as_ref().is_some_and(|d| d.locals.contains(&local)) {
            self.dropped(&[self.body.local(local).ty.clone()], at, value);
        }
    }

    /// The guards taken in the block now ending are dropped. One holds the last share of its
    /// value only when the handle it came from went meanwhile, and dropping that one counted
    /// what the value's own drop writes: if nothing did, this drops nothing.
    fn guards_dropped(&mut self, at: Span, value: &mut Value) {
        let depth = self.scopes.len();
        while let Some(&(guard, d, before)) = self.guards_open.last() {
            if d < depth {
                break;
            }
            self.guards_open.pop();
            let ty = self.body.local(guard).ty.clone();
            let Some(writes) = &self.assumed.writes else { continue };
            let w = writes.drop_of(self.table, &ty);
            if w.rcs.iter().any(|(t, _)| self.written[before.min(self.written.len())..].contains(t))
            {
                self.dropped(&[ty], at, value);
            }
        }
    }

    fn call_inner(&mut self, callee: &Callee, args: &[ExprId], expression: ExprId) -> Value {
        let held_start = self.held.len();
        let mut called = None;
        let recv = match callee {
            Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => {
                let mut value = self.expr(*recv);
                // A method called through a pointer acts on its pointee, never on the
                // place holding the pointer: `c.p.add()` must not kill `c`.
                if matches!(self.body.ty(*recv), Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
                    value.places = value.views.clone();
                }
                // Nor on where a list keeps the `&str` it is called on, `words[1].trim()`: the
                // text it views is what the result is in (T-0915).
                let node = self.body.expr(*recv);
                if matches!(node.kind, hir::ExprKind::Deref(_))
                    && matches!(node.ty, Ty::Ref { .. } | Ty::Str | Ty::CStr | Ty::Slice { .. })
                    && !value.views.is_empty()
                {
                    value.places = value.views.clone();
                }
                Some(value)
            }
            Callee::Value(value) => {
                called = Some(self.expr(*value));
                None
            }
            _ => None,
        };
        let has_recv = recv.is_some();
        if let Some(recv) = recv {
            self.held.push(recv);
        }
        // In the order they run, which a call passing some by name may not pass them in
        // (spec §7.2): each is held from when it runs.
        let order: Vec<usize> = match self.body.arg_order(expression) {
            Some(o) if o.len() == args.len() => o.iter().map(|&k| k as usize).collect(),
            _ => (0..args.len()).collect(),
        };
        for &k in &order {
            let arg = &args[k];
            let mut value = self.expr(*arg);
            // A clone is copied as its argument runs (spec §6.3, D-0106): what a later
            // argument kills of the place it read is no longer its, so `f(s.clone(), s)` is
            // a copy and then a move.
            if self.body.is_clone(*arg) {
                value.places.clear();
            }
            self.held.push(value);
        }
        let span = self.body.expr(expression).span;
        if !self.live {
            self.held.truncate(held_start);
            return Value::default();
        }
        let mut held = self.held.split_off(held_start).into_iter();
        let recv = if has_recv { held.next() } else { None };
        let mut values = held.collect::<Vec<_>>();
        // Back in the order they are passed, as the rest reads them.
        if order.iter().enumerate().any(|(i, &k)| i != k) {
            let mut passed: Vec<Value> = (0..values.len()).map(|_| Value::default()).collect();
            for (v, &k) in values.into_iter().zip(&order) {
                passed[k] = v;
            }
            values = passed;
        }
        self.arrays_as_slices(callee, args, expression, &mut values);
        // A call given a `&mut` to the handle of a watched guard may replace it, which no
        // clause says, since replacing an `Rc` kills nothing the ties check follows (T-0002).
        if !self.guard_watch.is_empty() {
            if let (Some(value), Callee::Method { .. } | Callee::BaseMethod { .. }) =
                (&recv, callee)
            {
                let writes = self
                    .signature(callee, args, expression)
                    .is_none_or(|s| s.sig.takes_self != Some(false));
                if writes {
                    let origins =
                        if value.places.is_empty() { &value.views } else { &value.places };
                    self.guards_meet_origins(&origins.clone(), value.unknown);
                }
            }
            for (arg, value) in args.iter().zip(&values) {
                let mutable = matches!(
                    self.body.ty(*arg),
                    Ty::Ref { mutable: true, .. }
                        | Ty::Slice { mutable: true, .. }
                        | Ty::Ptr { mutable: true, .. }
                        | Ty::OwnPtr { mutable: true, .. }
                );
                if mutable {
                    self.guards_meet_origins(&value.views, value.unknown);
                }
            }
        }
        if matches!(self.parallel, Some((at, _)) if at == expression) {
            let recv = recv.as_ref().or(called.as_ref());
            self.record_parallel(callee, args, recv, &values, expression);
        }
        if let Some(value) = &recv {
            if let Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } = callee {
                self.read(value, self.body.expr(*recv).span);
            }
        }
        let arg_spans: Vec<Span> = args.iter().map(|a| self.body.expr(*a).span).collect();
        let callers = (recv.as_ref(), called.as_ref());
        self.freed_through_an_rc(callee, callers, args, &values, expression);
        self.gives_to_threads(callee, args, recv.as_ref(), &values, expression);
        let boxed = self.regions.is_some() && crate::placement::boxes_argument(self.res, callee);
        for (i, (arg, value)) in args.iter().zip(&values).enumerate() {
            self.read(value, self.body.expr(*arg).span);
            // The homes walk follows what a call keeps in [`Self::homes_call`].
            if self.homes.is_some() {
                continue;
            }
            // What a `Box` is made of is its contents, in the box's own memory: it holds
            // the region as a struct literal holds its fields' (spec §14.6). The call's
            // value carries it, through `contents`.
            if boxed && i == 0 {
                let owned = self.passed(*arg, value.clone()).all_owned();
                self.contents.extend(owned);
                continue;
            }
            // A value given to a call by value is the callee's, which may keep it anywhere:
            // `push`, a constructor, a function of the program's own. A receiver is always
            // borrowed (spec §7.3), and a reference argument carries no region. A parameter
            // that stays in the call does not keep it: it is gone when the call returns. A
            // copy made for one is a site of its own, in the region it is proposed for, which
            // the call cannot take it out of; it is followed there as any site is, so the
            // check sees it rather than refusing it as unfollowed (T-0727).
            if self.stays_in_call(callee, args, i) {
                if self.is_copy(*arg) {
                    self.passed(*arg, value.clone());
                }
                continue;
            }
            // What may leave in the call for somewhere no clause names is the callee's to keep,
            // whatever its clauses say of the rest (T-0997).
            if self.leaves_in_call(callee, args, Some(i)) {
                self.sink(*arg, value, Refusal::Passed(expression));
                continue;
            }
            // A copy a constructor makes a field of the value it builds is in that value, as
            // the proposer reads it: [`Self::region_clauses`] gives the result its region
            // (T-0727), as it does any argument the constructor keeps.
            if self.is_copy(*arg) && self.ctor_keeps(callee, i) {
                continue;
            }
            // Stored into the receiver, a local's container: it lives where that local
            // does (T-0145).
            if let Some(container) = self.stored_into(callee, i) {
                self.region_store(container, *arg, value, expression);
                continue;
            }
            if self.placed_by_clauses(callee, args, i, value, expression) {
                continue;
            }
            // A value in a lent container's home, handed to that container by a call whose
            // `sends` says so, is where it belongs (D-0097): a copy made there too.
            let roots = self.home_sent_roots(callee, args, i);
            if !roots.is_empty() && self.is_copy(*arg) {
                let site = self.regions.as_ref().and_then(|r| r.by_call.get(arg).copied());
                let home = site.and_then(|s| {
                    self.regions.as_ref().and_then(|r| r.home_input.get(s).copied().flatten())
                });
                if let (Some(site), Some(input)) = (site, home) {
                    if roots.contains(&input) {
                        regions_seen(&mut self.regions, site);
                        continue;
                    }
                }
            }
            let value = &self.without_home(&roots, value);
            self.sink(*arg, value, Refusal::Passed(expression));
        }
        if self.homes.is_some() {
            self.homes_left_by(callee, args, &values, expression);
            self.homes_call(callee, args, &values, expression);
        }
        if self.regions.is_some() {
            self.region_clauses(callee, recv.as_ref(), args, &values, expression);
        }
        if let Some(signature) = self.signature(callee, args, expression) {
            if !signature.sig.lends.is_empty() {
                let recv_at = match callee {
                    Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => {
                        Some(self.body.expr(*recv).span)
                    }
                    _ => None,
                };
                let receiver = recv.as_ref().zip(recv_at);
                self.record_lends(&signature, receiver, args, &values);
            }
            // A default left out is the callee's own expression, which cannot name the
            // caller's places: it kills nothing here, and its provenance is unknown, which
            // `invoke` reports only where a clause or tie depends on that parameter.
            self.hold_sent(&signature, recv.as_ref(), &values, span);
            let handles = self.handles_of(callee, args);
            let opened = self.opened(&handles, callee, args);
            let mut result =
                self.invoke(&signature, recv.as_ref(), &values, &arg_spans, &opened, span);
            // What an `in self@home` result takes out of a container of views points where
            // it did, not into the container.
            let holders = recv.as_ref().map(|r| self.view_holders(r)).unwrap_or_default();
            if !holders.is_empty() {
                let ret = self.body.ty(expression);
                let ret_views = super::points(ret)
                    || self.table.stored_as_view(ret)
                    || matches!(ret, Ty::Optional(inner) if super::points(inner)
                        || self.table.stored_as_view(inner));
                if !signature.sig.ret_home.is_empty() && ret_views {
                    let views = self.held_views(&holders);
                    // A container given nothing but text that never dies holds nothing that
                    // does, and what comes out of it is followed (T-0865).
                    let exact = views.is_empty()
                        && !result.unknown
                        && holders
                            .iter()
                            .all(|h| self.state.get(h).is_some_and(|v| v.exact && !v.unknown));
                    result = Value { views, unknown: result.unknown, exact, ..Value::default() };
                }
            }
            if !signature.sig.lends.is_empty() {
                let recv_at = match callee {
                    Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => {
                        Some(self.body.expr(*recv).span)
                    }
                    _ => None,
                };
                self.lent_apart(&signature, recv.as_ref(), recv_at, args, &values, &handles, span);
            }
            if let Callee::Method { owner, .. } = callee {
                let index = self.table.prelude_trait_named("Index") == Some(*owner)
                    || self.table.prelude_trait_named("IndexMut") == Some(*owner);
                if index {
                    if let Some(recv) = &recv {
                        let parents =
                            if recv.places.is_empty() { &recv.views } else { &recv.places };
                        // `xs[1]` on a `List` is this call; its argument may say which element.
                        let element = args
                            .first()
                            .and_then(|a| self.index_key(*a))
                            .map_or(Step::Elements, Step::Element);
                        let mut elements = Vec::new();
                        for parent in parents {
                            // The result is spelt canonically, as the tie that names it:
                            // `self.m_books@items` is `self@items` where a struct declares
                            // `tie @items = m_books@items` (T-0207).
                            let canonical = self.canonical(parent.clone()).target;
                            if parent.anywhere() {
                                elements.push(parent.clone());
                                continue;
                            }
                            for origin in &result.views {
                                if parent.target.covers(&origin.target)
                                    || canonical.covers(&origin.target)
                                {
                                    let mut origin = origin.clone();
                                    origin.target =
                                        parent.target.followed_by(std::slice::from_ref(&element));
                                    elements.push(origin);
                                }
                            }
                        }
                        // Never fewer views than the call said: a result no parent covers
                        // keeps the ones it has, where `index` put it (T-0275).
                        if !elements.is_empty() || result.views.is_empty() {
                            result.views = elements;
                        }
                    }
                }
            }
            return result;
        }
        // A call through a function value reads the function type's clause, the most a
        // function stored in it may kill, as a direct call reads its callee's (§6.7). A
        // pointer from C has none, and kills what its `&mut` arguments reach.
        if let Callee::Value(value) = callee {
            if let Ty::Fn { params, ret, kills, .. } = self.body.ty(*value) {
                let signature = Signature {
                    sig: dz_check::ties::fn_type_sig(params, ret, kills),
                    module: self.module(),
                    name: "the function value".into(),
                    self_ty: None,
                    owner: None,
                    which: Which::Plain,
                    known: super::Known::default(),
                };
                // The type's `lends` is the call's, as a named function's is (§22.12).
                if !signature.sig.lends.is_empty() {
                    self.record_lends(&signature, None, args, &values);
                }
                self.hold_sent(&signature, None, &values, span);
                let handles = self.handles_of(callee, args);
                let opened = self.opened(&handles, callee, args);
                let result = self.invoke(&signature, None, &values, &arg_spans, &opened, span);
                if !signature.sig.lends.is_empty() {
                    self.lent_apart(&signature, None, None, args, &values, &handles, span);
                }
                return result;
            }
        }
        self.incomplete(span, "the callee's signature is unknown");
        let ret = self.body.ty(expression);
        let carries = super::points(ret) || super::contains_views(ret, self.table);
        Value { unknown: carries, ..Value::default() }
    }

    /// What each argument of the `parallel` call `expression`, and its receiver or the function
    /// value it calls, reaches,
    /// and whether it writes it (spec §22.3): a `&mut` writes what it refers to, a `&` reads
    /// it; a view taken by value writes what it views unless it is `Share`; any other value
    /// is moved out of its place, a write, unless it is copied, which reads it.
    fn record_parallel(
        &mut self,
        callee: &Callee,
        args: &[ExprId],
        recv: Option<&Value>,
        values: &[Value],
        expression: ExprId,
    ) {
        let mut found = Vec::new();
        // `grows`: what is reached may own memory, which the call could grow; only that is lent
        // (spec §22.12), while every write counts for the conflict check (§22.3).
        let reach =
            |this: &Self, origins: &[Origin], unknown: bool, write: bool, grows: bool, at: Span| {
                let moves = false;
                let mut out = Vec::new();
                if origins.is_empty() && unknown && write {
                    let births = None;
                    out.push(Access { place: None, shared: None, births, write, moves, grows, at });
                }
                for o in origins {
                    let place = Some(this.canonical(o.clone()).target);
                    let births = None;
                    out.push(Access { place, shared: None, births, write, moves, grows, at });
                }
                out
            };
        let signature = self.signature(callee, args, expression);
        // The callee grows an input only where its `kills` clause says, growing killing
        // `@items` (§6.7), and a clause is the most it may kill (T-0137): `age(&mut w.units)`
        // that kills nothing grows nothing, however its parameter's type could grow
        // (T-0529). With no signature, or its kills unknown, it may grow anything.
        let killed: Option<Vec<dz_check::ties::Root>> = signature.as_ref().and_then(|s| {
            if s.sig.kills_unknown {
                return None;
            }
            let scope = s.scope(self.table, self.res);
            let roots = s.sig.kills.iter().filter_map(|k| dz_check::ties::resolve(&scope, k).ok());
            Some(roots.map(|t| t.root).collect())
        });
        let may_kill =
            |root: dz_check::ties::Root| killed.as_ref().is_none_or(|k| k.contains(&root));
        if let (Some(value), Callee::Method { recv: r, .. } | Callee::BaseMethod { recv: r, .. }) =
            (recv, callee)
        {
            let write = signature.as_ref().is_none_or(|s| s.sig.takes_self != Some(false));
            let origins = if value.places.is_empty() { &value.views } else { &value.places };
            let grows =
                may_grow(self.table, self.body.ty(*r)) && may_kill(dz_check::ties::Root::SelfValue);
            let at = self.body.expr(*r).span;
            found.extend(reach(self, origins, value.unknown, write, grows, at));
            // A receiver taken by value is copied before the block starts.
            if signature.as_ref().is_none_or(|s| s.sig.takes_self.is_some()) {
                self.thread_local_lent(&origins.clone(), at);
            }
            // Its handles are read here; what the method writes through them, or any other
            // handle, is its body's, below (spec §22.4, D-0165).
            found.extend(self.handle_accesses(*r, false, at));
        }
        // A closure given to the call is each of its captures given to it: a `&mut` capture
        // writes its place and a `&` one reads it, as such an argument would (spec §22.7,
        // T-0470). Taken as one value, a closure reached its captures' views but wrote none.
        // A capture's node is the compiler's, at the closure's first byte: what is said about
        // it is said at the closure.
        let mut given: Vec<(Option<usize>, ExprId, Value, Span)> = Vec::new();
        // One the block calls is given what it captured as one given to a call is (T-0929).
        let run = match (callee, recv) {
            (Callee::Value(f), Some(value)) => Some((None, f, value)),
            _ => None,
        };
        let passed = args.iter().zip(values).enumerate().map(|(i, (a, v))| (Some(i), a, v));
        for (i, arg, value) in run.into_iter().chain(passed) {
            let span = self.body.expr(*arg).span;
            let mut closure = *arg;
            if let hir::ExprKind::Move(inner) = self.body.expr(closure).kind {
                closure = inner;
            }
            if let hir::ExprKind::Local(l) = self.body.expr(closure).kind {
                closure = self.closure_locals.get(&l).copied().unwrap_or(closure);
            }
            match self.closure_envs.get(&closure) {
                Some(env) => given.extend(env.iter().map(|(e, v)| (None, *e, v.clone(), span))),
                None => given.push((i, *arg, value.clone(), span)),
            }
        }
        for (i, arg, value, span) in &given {
            if matches!(self.body.expr(*arg).kind, hir::ExprKind::DefaultArg(_)) {
                continue;
            }
            // What the callee can do with it is what its parameter says: `&ys[0..1]` of a
            // writable list is a `&mut []i32` made before the block starts, and given to a
            // `&[]i32` parameter the call only reads it (T-0281).
            let read_only = |t: &Ty| {
                matches!(
                    t,
                    Ty::Ref { mutable: false, .. }
                        | Ty::Slice { mutable: false, .. }
                        | Ty::ConstSlice(_)
                )
            };
            let param_reads = signature
                .as_ref()
                .and_then(|s| s.sig.params.get((*i)?))
                .is_some_and(|p| read_only(&p.ty));
            self.thread_local_lent(&self.views_given(*arg, value), *span);
            let ty = self.body.ty(*arg);
            // A handle it reaches is read, however it is lent: the call writes an `Rc`'s value
            // only where its body does, which `call_writes` below says (spec §22.4, D-0165).
            // Replacing or dropping a handle writes the place that holds it, seen above as
            // the argument's own, and lowers a count that is atomic here (D-0154).
            found.extend(self.handle_accesses(*arg, false, *span));
            let (origins, write) = match ty {
                Ty::Ref { mutable, .. } | Ty::Slice { mutable, .. } | Ty::Ptr { mutable, .. } => {
                    (&value.views, *mutable && !param_reads)
                }
                // A view closure whose captures are not known here, or a value holding one: it
                // may write any of them. Before the views below, which only read (T-0929).
                t if self.table.holds_view_fn(t) => (&value.views, true),
                t if super::points(t) => (&value.views, false),
                t if self.table.placed_as_view(t) => (&value.views, !self.table.shareable(t)),
                // Moved, where the checker wrapped it so: its place is written. Otherwise a
                // copy, which reads its place, or a temporary, which has none.
                _ => match self.moved_from.get(arg) {
                    Some(from) => {
                        let at = *span;
                        for o in from {
                            let place = Some(self.canonical(o.clone()).target);
                            let a = Access {
                                place,
                                shared: None,
                                births: None,
                                write: true,
                                moves: true,
                                grows: false,
                                at,
                            };
                            found.push(a);
                        }
                        continue;
                    }
                    None => (&value.places, false),
                },
            };
            // A closure's capture, with no parameter of its own, may be grown by any.
            let grows = may_grow(self.table, ty)
                && i.is_none_or(|i| may_kill(dz_check::ties::Root::Param(i)));
            let at = *span;
            let mut reached = reach(self, origins, value.unknown, write, grows, at);
            // A view given by value reaches each type's part as what it holds of it says: a
            // query reading `Velocity` beside writing `Position` reads that part (§22.8).
            if write && self.table.placed_as_view(ty) && !matches!(ty, Ty::Ref { .. }) {
                for access in &mut reached {
                    let read = access.place.as_ref().is_some_and(|place| {
                        super::access::reads_part(self.table, self.res, ty, place)
                    });
                    if read {
                        access.write = false;
                        access.grows = false;
                    }
                }
            }
            found.extend(reached);
        }
        // What the callee writes through `Rc`s itself, however it reached the handles: one it
        // was lent through `&` and cloned, one in a `#[thread_local]` (spec §22.4, T-0544).
        // Said at the call, which is what writes.
        let written = self.call_writes(callee, args);
        let at = self.body.expr(expression).span;
        let (write, moves, grows) = (true, false, false);
        for (rc, births) in written.rcs {
            let (shared, births) = (Some(rc), Some(births));
            found.push(Access { place: None, shared, births, write, moves, grows, at });
        }
        if written.every {
            found.push(Access { place: None, shared: None, births: None, write, moves, grows, at });
        }
        // What a call changes on another thread, where it may grow it, is lent: placed on the
        // heap if it is a local of this body, said in the `lends` clause if it is a
        // parameter's (spec §22.12). A value moved in is the call's own, and placement follows
        // it already.
        for a in &found {
            if let (true, false, true, Some(place)) = (a.write, a.moves, a.grows, &a.place) {
                self.lend_to_thread(place.local, a.at);
                self.lend_place(place.local, leading_fields(&place.steps), a.at);
            }
            // Written there at all, a parameter is in `lends`, so callers keep it apart from
            // what else they give this function (T-0268).
            if let (true, false, Some(place)) = (a.write, a.moves, &a.place) {
                self.written_on_thread(place.local, a.at);
            }
        }
        if let Some((_, accesses)) = &mut self.parallel {
            accesses.extend(found);
        }
    }

    /// `origins` are reached by code on another thread: each that is in a `#[thread_local]`
    /// static is this thread's copy, which this thread goes on writing by name (D-0187).
    fn thread_local_lent(&mut self, origins: &[Origin], at: Span) {
        if self.regions.is_some() || self.homes.is_some() {
            return;
        }
        for o in origins {
            let local = self.canonical(o.clone()).target.local;
            if self.assumed.giving && self.body.params.contains(&local) {
                self.result.read_on_threads.push((local, at));
            }
        }
        self.thread_local_given(origins, at, None);
    }

    /// `origins` go to another thread at `at`, or are given there to a function that gives
    /// them to one at `through`.
    fn thread_local_given(
        &mut self,
        origins: &[Origin],
        at: Span,
        through: Option<(FileId, Span)>,
    ) {
        for o in origins {
            let Some(sym) = static_of(self.canonical(o.clone()).target.local) else { continue };
            let said = self.result.thread_locals_lent.iter().any(|(s, a, _)| (*s, *a) == (sym, at));
            if self.table.is_thread_local(sym) && !said {
                self.result.thread_locals_lent.push((sym, at, through));
            }
        }
    }

    /// What the call `callee(args)` is given, against what the functions it may run give to
    /// another thread, which no signature says of what is only read there (T-0897).
    fn gives_to_threads(
        &mut self,
        callee: &Callee,
        args: &[ExprId],
        recv: Option<&Value>,
        values: &[Value],
        expression: ExprId,
    ) {
        if !self.asks_threads() {
            return;
        }
        let target = Target::of(self.body, callee);
        if let (Some(v), Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. }) =
            (recv, callee)
        {
            let signature = self.signature(callee, args, expression);
            let by_value = signature.is_some_and(|s| s.sig.takes_self.is_none());
            let origins = if by_value || v.places.is_empty() { &v.views } else { &v.places };
            self.given(&target, At::Receiver, &origins.clone(), self.body.expr(*recv).span);
        }
        for (i, (a, v)) in args.iter().zip(values).enumerate() {
            let at = match callee {
                Callee::Value(_) => At::Through(i, args.len()),
                _ => At::Arg(i),
            };
            self.given(&target, at, &self.views_given(*a, v), self.body.expr(*a).span);
        }
    }

    /// What the argument `arg` views. One read out of a reference to a view, as a closure
    /// reads a view it captured, has only the place it was read from: what that views, too.
    fn views_given(&self, arg: ExprId, value: &Value) -> Vec<Origin> {
        let mut views = value.held_views();
        if views.is_empty() && super::points(self.body.ty(arg)) {
            for o in &value.places {
                if let Some(held) = self.state.get(&o.target.local) {
                    views.extend(held.held_views());
                }
                views.push(o.clone());
            }
        }
        views
    }

    fn asks_threads(&self) -> bool {
        self.regions.is_none()
            && self.homes.is_none()
            && (self.assumed.giving
                || self.assumed.writes.as_ref().is_some_and(|w| !w.threads.is_empty()))
    }

    fn given(&mut self, target: &Target, at: At, origins: &[Origin], span: Span) {
        if self.assumed.giving {
            for o in origins {
                let local = self.canonical(o.clone()).target.local;
                if self.body.params.contains(&local) {
                    self.result.params_given.push((local, target.clone(), at, span));
                }
            }
            return;
        }
        let Some(writes) = &self.assumed.writes else { return };
        if let Some(through) = writes.threads.read(self.table, self.res, target, at) {
            self.thread_local_given(origins, span, Some(through));
        }
    }

    /// Record that this body lets another thread change what `local` reaches.
    fn lend_to_thread(&mut self, local: LocalId, at: Span) {
        if !self.result.lent.iter().any(|(l, _)| *l == local) {
            self.result.lent.push((local, at));
        }
    }

    /// Record that another thread may grow what is under `fields` of `local` (T-0529).
    fn lend_place(&mut self, local: LocalId, fields: Vec<String>, at: Span) {
        if !self.result.lent_places.iter().any(|(l, f, _)| *l == local && *f == fields) {
            self.result.lent_places.push((local, fields, at));
        }
    }

    /// A call to a function that `lends` some of its parameters: what this body gives it
    /// there is lent too (spec §22.12).
    fn record_lends(
        &mut self,
        signature: &Signature,
        recv: Option<(&Value, Span)>,
        args: &[ExprId],
        values: &[Value],
    ) {
        let scope = signature.scope(self.table, self.res);
        for path in &signature.sig.lends {
            let Ok(tie) = dz_check::ties::resolve(&scope, path) else { continue };
            let (value, at) = match tie.root {
                dz_check::ties::Root::SelfValue => {
                    let Some((v, at)) = recv else { continue };
                    let origins = if v.places.is_empty() { &v.views } else { &v.places };
                    (origins.clone(), Some(at))
                }
                dz_check::ties::Root::Param(i) => {
                    let (Some(v), Some(a)) = (values.get(i), args.get(i)) else { continue };
                    (v.views.clone(), Some(self.body.expr(*a).span))
                }
                dz_check::ties::Root::Static(_) => continue,
            };
            let at = at.unwrap_or(signature.sig.span);
            self.thread_local_lent(&value, at);
            // The callee may grow what it lends only where its clause kills it: growing
            // kills `@items` (§6.7). Only then does its memory need the heap, and only what
            // the kill names, by the fields it goes through below the lent path: `kills
            // w.names@items lends w` grows `w.names`, not `w.units` (T-0529). Fields that
            // part from the lent path name nothing lent.
            let lent_fields = check_fields(&tie.steps);
            let grown: Vec<Vec<String>> = if signature.sig.kills_unknown {
                vec![lent_fields.clone()]
            } else {
                signature
                    .sig
                    .kills
                    .iter()
                    .filter_map(|k| dz_check::ties::resolve(&scope, k).ok())
                    .filter(|t| t.root == tie.root)
                    .filter_map(|t| {
                        let killed = check_fields(&t.steps);
                        if killed.starts_with(&lent_fields) {
                            Some(killed)
                        } else if lent_fields.starts_with(&killed) {
                            Some(lent_fields.clone())
                        } else {
                            None
                        }
                    })
                    .collect()
            };
            let grows =
                signature.sig.kills_unknown
                    || signature.sig.kills.iter().any(|k| {
                        dz_check::ties::resolve(&scope, k).is_ok_and(|t| t.root == tie.root)
                    });
            for o in value {
                let target = self.canonical(o).target;
                if grows {
                    self.lend_to_thread(target.local, at);
                }
                // Below the argument's own place, when that is a path of fields: `&mut
                // w.inner` lent, and `inner.names` killed, is `w.inner.names`.
                let own = leading_fields(&target.steps);
                let whole = own.len() == target.steps.len();
                for fields in &grown {
                    let mut place = own.clone();
                    if whole {
                        place.extend(fields.iter().cloned());
                    }
                    self.lend_place(target.local, place, at);
                }
                self.written_on_thread(target.local, at);
            }
        }
    }

    /// Record that another thread writes what the parameter `local` reaches, when it is one.
    fn written_on_thread(&mut self, local: LocalId, at: Span) {
        let parameter = self.body.params.contains(&local);
        if parameter && !self.result.written_on_threads.iter().any(|(l, _)| *l == local) {
            self.result.written_on_threads.push((local, at));
        }
    }

    /// A call to a function that `lends`: nothing else it is given may reach what it lends,
    /// which another thread writes while the function may read the rest (spec §22.12,
    /// T-0268). As a `kills` clause keeps its argument apart (DZ0420), with every `Rc` of a
    /// type taken as one place (§14.5).
    #[allow(clippy::too_many_arguments)]
    fn lent_apart(
        &mut self,
        signature: &Signature,
        recv: Option<&Value>,
        recv_at: Option<Span>,
        args: &[ExprId],
        values: &[Value],
        handles: &Handles,
        span: Span,
    ) {
        let scope = signature.scope(self.table, self.res);
        let mut inputs: Vec<Input<'_>> = Vec::new();
        if let Some(r) = recv {
            let origins = if r.places.is_empty() { &r.views } else { &r.places };
            let places = origins.iter().map(|o| self.canonical(o.clone()).target).collect();
            inputs.push(Input {
                index: None,
                name: "self".into(),
                at: recv_at,
                places,
                held: &handles.receiver,
            });
        }
        for (i, p) in signature.sig.params.iter().enumerate() {
            // A value taken by value is copied or moved in before the call starts, so it
            // reaches nothing of the caller's, but the `Rc`s in it still do.
            let view = super::points(&p.ty) || self.table.placed_as_view(&p.ty);
            let places = match values.get(i) {
                Some(v) if view => {
                    v.views.iter().map(|o| self.canonical(o.clone()).target).collect()
                }
                _ => Vec::new(),
            };
            let held = handles.params.get(i).map_or(&[][..], Vec::as_slice);
            let at = args.get(i).map(|a| self.body.expr(*a).span);
            inputs.push(Input { index: Some(i), name: p.name.clone(), at, places, held });
        }
        for path in &signature.sig.lends {
            let Ok(tie) = dz_check::ties::resolve(&scope, path) else { continue };
            let lent = match tie.root {
                dz_check::ties::Root::SelfValue => None,
                dz_check::ties::Root::Param(i) => Some(i),
                dz_check::ties::Root::Static(_) => continue,
            };
            let Some(l) = inputs.iter().position(|x| x.index == lent) else { continue };
            for o in 0..inputs.len() {
                if o == l {
                    continue;
                }
                let (lent_places, lent_held) = (&inputs[l].places, inputs[l].held);
                let (other_places, other_held) = (&inputs[o].places, inputs[o].held);
                let through = |places: &[Place], held: &[Ty]| {
                    places.iter().find_map(|p| {
                        let t = self.shared_type_of(p)?;
                        held.iter().any(|h| self.table.handles_meet(&t, h)).then_some(t)
                    })
                };
                let direct = lent_places
                    .iter()
                    .any(|p| other_places.iter().any(|q| p.covers(q) || q.covers(p)));
                let shared =
                    through(lent_places, other_held).or_else(|| through(other_places, lent_held));
                if (direct || shared.is_some()) && self.reported.insert(span) {
                    self.result.lent_aliases.push(LentAlias {
                        span,
                        callee: signature.name.clone(),
                        lent: inputs[l].name.clone(),
                        lent_at: inputs[l].at,
                        other: inputs[o].name.clone(),
                        other_at: inputs[o].at,
                        shared: if direct { None } else { shared },
                    });
                }
            }
        }
    }

    /// Hold the calls of one `parallel` block to §22.3's rule: a place one call writes is
    /// touched by no other call. One finding per pair of calls.
    fn parallel_conflicts(&mut self, calls: &[(ExprId, Vec<Access>)]) {
        for (i, (a, a_reach)) in calls.iter().enumerate() {
            for (b, b_reach) in &calls[i + 1..] {
                // Two writes first, so a pair that both write is said as such, though one of
                // them also reads what it is lent (T-0544).
                let clash =
                    [true, false].into_iter().find_map(|both| self.clash(a_reach, b_reach, both));
                let Some((x, y)) = clash else { continue };
                let (writer, w, other, o) = if x.write { (a, x, b, y) } else { (b, y, a, x) };
                let place = match (&w.place, &o.place) {
                    (Some(p), Some(q)) => Some(if p.covers(q) { q.clone() } else { p.clone() }),
                    _ => None,
                };
                let shared = w.shared.clone().or_else(|| o.shared.clone());
                self.result.parallel_conflicts.push(ParallelConflict {
                    place: if shared.is_some() { None } else { place },
                    shared,
                    writer: *writer,
                    writer_at: w.at,
                    writer_moves: w.moves,
                    other: *other,
                    other_at: o.at,
                    other_writes: o.write,
                });
            }
        }
    }

    /// The first two accesses of two calls that meet, one a write, or both when `both`.
    fn clash(
        &self,
        a_reach: &[Access],
        b_reach: &[Access],
        both: bool,
    ) -> Option<(Access, Access)> {
        a_reach.iter().find_map(|x| {
            b_reach.iter().find_map(|y| {
                if !x.write && !y.write || both && !(x.write && y.write) {
                    return None;
                }
                let births_meet = match (&x.births, &y.births) {
                    (Some(a), Some(b)) => a.meets(b),
                    _ => true,
                };
                let meet = match (&x.shared, &y.shared) {
                    (Some(a), Some(b)) => self.table.handles_meet(a, b) && births_meet,
                    (Some(rc), None) => self.meets_shared(rc, x.births.as_ref(), &y.place),
                    (None, Some(rc)) => self.meets_shared(rc, y.births.as_ref(), &x.place),
                    (None, None) => match (&x.place, &y.place) {
                        (Some(p), Some(q)) => p.covers(q) || q.covers(p),
                        _ => true,
                    },
                };
                meet.then(|| (x.clone(), y.clone()))
            })
        })
    }

    /// A `parallel for` whose passes write their elements, in a container in an `Rc`'s value
    /// (`element` rooted where this body's views through one are), while the body reads an
    /// `Rc` that may hold that value: a pass would read what another writes (spec §22.4).
    fn pass_handle_reads(
        &mut self,
        bindings: &[Option<LocalId>],
        element: &[Origin],
        frame: PassFrame,
        subject: Span,
    ) {
        let writes = bindings
            .iter()
            .flatten()
            .any(|l| matches!(self.body.local(*l).ty, Ty::Ref { mutable: true, .. }));
        if !writes {
            return;
        }
        let roots: Vec<Ty> = element
            .iter()
            .filter_map(|o| {
                let local = self.canonical(o.clone()).target.local;
                self.shared.iter().find(|(_, root)| *root == local).map(|(t, _)| t.clone())
            })
            .collect();
        let found = frame
            .handles
            .into_iter()
            .find(|(rc, _)| roots.iter().any(|container| self.table.handles_meet(container, rc)));
        if let Some((rc, read)) = found {
            let r = PassReadsHandle { rc, read, subject };
            if !self.result.pass_handle_reads.contains(&r) {
                self.result.pass_handle_reads.push(r);
            }
        }
    }

    /// A `parallel for` whose passes write their elements (`element`) while the body reads a
    /// local from outside that reaches them: one pass would read what another writes (spec
    /// §22.3). The subject's own local is `dz_check`'s, which tells its fields apart; this is
    /// every other name for the same memory, which only the ties walk can see (T-0276).
    fn pass_alias_reads(
        &mut self,
        bindings: &[Option<LocalId>],
        element: &[Origin],
        reads: Vec<(LocalId, Vec<Origin>, Span)>,
        subject: Span,
    ) {
        let writes = bindings
            .iter()
            .flatten()
            .any(|l| matches!(self.body.local(*l).ty, Ty::Ref { mutable: true, .. }));
        if !writes {
            return;
        }
        // The container whose elements the passes write: `xs` of `xs[*]`, `ls[0]` of
        // `ls[0][*]`. What a read reaches is compared with it, not with the elements, since a
        // slice of the list is in its `@items`, `xs.m_data` and its storage, a place the
        // elements' `xs[*]` neither covers nor is under.
        let written: Vec<Place> = element
            .iter()
            .map(|o| {
                let mut place = self.canonical(o.clone()).target;
                if matches!(place.steps.last(), Some(Step::Elements | Step::Element(_))) {
                    place.steps.pop();
                }
                place
            })
            .collect();
        for (local, reach, read) in reads {
            let meets = reach.into_iter().any(|o| {
                let target = self.canonical(o).target;
                written.iter().any(|w| w.covers(&target) || target.covers(w))
            });
            if meets {
                let local = self.body.local(local).name.to_string();
                let r = PassReadsAlias { local, read, subject };
                if !self.result.pass_alias_reads.contains(&r) {
                    self.result.pass_alias_reads.push(r);
                }
            }
        }
    }

    /// The local an expression is a place in, through fields, parts, indexing, slicing,
    /// references and the calls that index or iterate a receiver.
    fn place_root(&self, e: ExprId) -> Option<LocalId> {
        match &self.body.expr(e).kind {
            hir::ExprKind::Local(l) => Some(*l),
            hir::ExprKind::Field { base, .. }
            | hir::ExprKind::TupleIndex { base, .. }
            | hir::ExprKind::Index { base, .. }
            | hir::ExprKind::SliceRange { base, .. }
            | hir::ExprKind::Deref(base)
            | hir::ExprKind::Ref { place: base, .. } => self.place_root(*base),
            hir::ExprKind::Call { callee: Callee::Method { recv, .. }, .. } => {
                self.place_root(*recv)
            }
            _ => None,
        }
    }

    /// The `Rc` types a call's receiver and each argument reach, for [`Self::invoke`].
    fn handles_of(&self, callee: &Callee, args: &[ExprId]) -> Handles {
        let receiver = match callee {
            Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => {
                handles_reached(self.table, self.body.ty(*recv))
            }
            _ => Vec::new(),
        };
        let params = args.iter().map(|a| handles_reached(self.table, self.body.ty(*a))).collect();
        Handles { receiver, params }
    }

    /// The `Rc` type whose value `place` is in, when it is rooted where this body's views
    /// through one are (see [`Self::shared_root`]).
    fn shared_type_of(&self, place: &Place) -> Option<Ty> {
        self.shared.iter().find(|(_, root)| *root == place.local).map(|(t, _)| t.clone())
    }

    /// Whether `place` may be in the value of an `Rc` of type `rc`: it is rooted where this
    /// body's views through such an `Rc` are (see `shared_root`), or it cannot be followed.
    fn meets_shared(
        &self,
        rc: &Ty,
        births: Option<&crate::births::BirthSet>,
        place: &Option<Place>,
    ) -> bool {
        let Some(p) = place else { return true };
        // The value of one birthplace's handles is under its own element of the root
        // (T-0543): apart from an access reaching none of that birthplace.
        let born = match (births, p.steps.get(1)) {
            (Some(b), Some(Step::Element(Index::Literal(at)))) => b.contains(*at as u32),
            _ => true,
        };
        born && self
            .shared
            .iter()
            .any(|(t, root)| *root == p.local && self.table.handles_meet(t, rc))
    }

    /// The signature a call's clauses are read from: its callee's, or, through a function
    /// value, the function type's, whose `sends` and `in … @home` place a call through it as
    /// a declaration's place a direct call (§6.7, T-0202).
    /// A container of views holds what it is given (T-0313): every `sends v to x` whose `x`
    /// is one, `self` or a parameter, hands it what `v` views. Called before the call's
    /// kills, which reach what it hands over as much as the rest. A call through a function
    /// value has no receiver, and a method named as one has its receiver as a parameter named
    /// `self` (T-0329), so there `self` is looked up as any parameter is.
    fn hold_sent(
        &mut self,
        signature: &Signature,
        recv: Option<&Value>,
        values: &[Value],
        span: Span,
    ) {
        let param_at = |name: &str| signature.sig.params.iter().position(|p| p.name == name);
        for s in &signature.sig.sends {
            let Some(from) = param_at(&s.what.root.name) else { continue };
            let Some(value) = values.get(from) else { continue };
            let to = match (s.to.root.name == "self", recv) {
                (true, Some(r)) => Some(r),
                _ => param_at(&s.to.root.name).and_then(|i| values.get(i)),
            };
            let Some(to) = to else { continue };
            // Held broad: what `sends s to xs` hands over may point anywhere under `s`, so a
            // kill of `s@text` ends it as much as one of `s`.
            let sent: Vec<Origin> =
                value.held_views().into_iter().map(|o| Origin { broad: true, ..o }).collect();
            let lost = value.unknown || (sent.is_empty() && !value.exact);
            for h in self.kept_by(to) {
                if lost {
                    self.not_exact(h);
                }
                if sent.is_empty() {
                    continue;
                }
                self.hold(h, &sent, span);
            }
        }
    }

    /// [`call_signature`] of the call `expression`, worked out once: a call is asked for it
    /// several times, and walked again for each pass over the loops it is in.
    fn signature(
        &self,
        callee: &Callee,
        args: &[ExprId],
        expression: ExprId,
    ) -> Option<Rc<Signature>> {
        if let Some(known) = self.signatures.borrow().get(&expression) {
            return known.clone();
        }
        let found = call_signature(self.body, callee, args, expression, self.table, self.res);
        let found = found.map(Rc::new);
        self.signatures.borrow_mut().insert(expression, found.clone());
        found
    }

    fn signature_at(
        &self,
        callee: &Callee,
        args: &[ExprId],
        expression: ExprId,
    ) -> Option<Rc<Signature>> {
        if let Some(s) = self.signature(callee, args, expression) {
            return Some(s);
        }
        let Callee::Value(value) = callee else { return None };
        let Ty::Fn { params, ret, kills, .. } = self.body.ty(*value) else { return None };
        Some(Rc::new(Signature {
            sig: dz_check::ties::fn_type_sig(params, ret, kills),
            module: self.module(),
            name: "the function value".into(),
            self_ty: None,
            owner: None,
            which: Which::Plain,
            known: super::Known::default(),
        }))
    }

    /// The module this body is in, which a function type's clause is read in.
    fn module(&self) -> ModuleId {
        let sym = match &self.body.owner {
            BodyOwner::Fn(s)
            | BodyOwner::Copy(s)
            | BodyOwner::Drop(s)
            | BodyOwner::Const(s)
            | BodyOwner::Static(s) => Some(*s),
            BodyOwner::Method { owner, .. }
            | BodyOwner::Ctor { owner, .. }
            | BodyOwner::AssocConst { owner, .. }
            | BodyOwner::FieldDefault { owner, .. }
            | BodyOwner::PayloadDefault { owner, .. }
            | BodyOwner::TraitDefaults { owner, .. } => Some(*owner),
            BodyOwner::ImplMethod { imp, .. } => {
                return self.table.impls()[*imp as usize].module;
            }
            #[allow(unreachable_patterns)]
            _ => None,
        };
        sym.map_or(ModuleId(0), |s| self.res.symbol(s).module)
    }

    /// Whether `p` is a view struct's own storage, as distinct from what it views (D-0093,
    /// option A of r95): a field holding no view, or the struct itself behind a reference
    /// that `returned` is. A result elided to a view struct, or `in` it whole, is in what it
    /// views, so it may be neither.
    fn own_storage(&self, p: &Place, returned: &Ty) -> bool {
        let ty = &super::local_ty(self.body, self.table, p.local);
        if !self.table.placed_as_view(ty.peeled()) {
            return false;
        }
        match p.steps.first() {
            None => matches!(
                returned,
                Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } if self.table.placed_as_view(inner)
            ),
            Some(Step::Field(name)) => super::field_of(self.table, ty, name)
                .is_some_and(|f| !dz_check::ties::holds_view(self.table, &f, true)),
            Some(_) => false,
        }
    }

    /// What an origin denoting a view struct itself stands for, as a result's input (D-0093,
    /// option A of r95): what the struct views. `None` for an origin that is not a view
    /// struct local, or whose views are not known; it stands for itself then.
    fn what_it_views(&self, origin: &Origin) -> Option<Vec<Origin>> {
        if !origin.target.steps.is_empty() {
            return None;
        }
        let local = origin.target.local;
        if !self.table.placed_as_view(super::local_ty(self.body, self.table, local).peeled()) {
            return None;
        }
        let value = self.state.get(&local)?;
        (!value.unknown && !value.views.is_empty()).then(|| value.views.clone())
    }

    /// What a view read out of the place `origin` points into, where that is in a local that
    /// keeps views, however deep: `rows[0]`, `h.inner.text`. What its parts hold is not told
    /// apart. `None` for a parameter, whose views are the caller's, and for a local whose
    /// views are not known.
    fn kept_in(&self, origin: &Origin) -> Option<Vec<Origin>> {
        let local = origin.target.local;
        let value = self.state.get(&local)?;
        let held = value.held_views();
        // The type last: most locals hold no view, and a large struct is long to walk.
        let known = !value.unknown && !held.is_empty() && !self.body.params.contains(&local);
        (known && self.keeps_views(local)).then_some(held)
    }

    /// What a result `in` a path through a view struct's view field points into (spec
    /// §6.7, D-0093): `tie @items = m_slice` on a `view struct` and `-> &T in self@items`
    /// name what `m_slice` views, so the result is in what the receiver holds, and outlives
    /// the local holding it. What the path names past the field is followed from there, so
    /// `in self.m_list@items` is in the storage of the list `m_list` refers to, which a push
    /// through the field ends; `broad` is a result anywhere under that, as at a plain place.
    /// `None` where the path is not through such a field, or what the input holds is not
    /// known; the place then stands.
    fn through_view_field(
        &self,
        signature: &Signature,
        scope: &dz_check::ties::Scope<'_>,
        path: &TiePath,
        recv: Option<&Value>,
        args: &[Value],
        broad: bool,
    ) -> Option<Vec<Origin>> {
        let normalized = signature.known.one(scope, path).ok()?;
        let (root_ty, input) = match normalized.root {
            dz_check::ties::Root::SelfValue => (signature.self_ty.clone()?, recv?),
            dz_check::ties::Root::Param(i) => {
                (signature.sig.params.get(i)?.ty.clone(), args.get(i)?)
            }
            // A static is no input: nothing the caller passed holds it.
            dz_check::ties::Root::Static(_) => return None,
        };
        let Ty::Named { sym, .. } = root_ty.peeled() else { return None };
        if !self.table.is_view_struct(*sym) {
            return None;
        }
        let Some(Step::Field(name)) = normalized.steps.first() else { return None };
        let field_ty = super::field_of(self.table, &root_ty, name)?;
        if !dz_check::ties::holds_view(self.table, &field_ty, true) {
            return None;
        }
        // A temporary has no place, only the views it holds; a local's are in the state.
        // The struct's views are kept whole, which is its one tie (D-0093, point 3).
        let held = if input.places.is_empty() {
            if input.views.is_empty() {
                return None;
            }
            input.views.clone()
        } else {
            let mut held = Vec::new();
            for origin in &input.places {
                if !origin.target.steps.is_empty() {
                    return None;
                }
                let value = self.state.get(&origin.target.local)?;
                if value.unknown || value.views.is_empty() {
                    return None;
                }
                // A parameter views itself, standing for its caller's memory: what its field
                // views is not known here, so the path names it, `self.m`, as the body's own
                // `in self@s` does. Taken as the parameter whole, it was outside that `in`
                // (T-0728).
                if value.views.iter().any(|v| v.target == origin.target) {
                    return None;
                }
                held.extend(value.views.iter().cloned());
            }
            held
        };
        // What the field views stands for the field, so the rest of the path goes on from
        // there: since T-0460 a view at a place is its own bytes, and stopping at the list
        // would let a push through the field leave an element of it alive.
        let rest = &normalized.steps[1..];
        Some(
            held.into_iter()
                .map(|o| {
                    let o = rest.iter().fold(o, |o, step| o.field(step.clone()));
                    if broad {
                        o.broadened()
                    } else {
                        o
                    }
                })
                .collect(),
        )
    }

    /// An array given where a slice is wanted, `evens(&mut xs)`, is the place the slice points
    /// into: the argument is the array itself, which views nothing, and a slice parameter is
    /// bound by what its argument views, so a result `in` it would point nowhere (T-0298).
    fn arrays_as_slices(
        &self,
        callee: &Callee,
        args: &[ExprId],
        expression: ExprId,
        values: &mut [Value],
    ) {
        for i in sliced_args(self.body, callee, args, expression, self.table, self.res) {
            if let Some(value) = values.get_mut(i).filter(|v| v.views.is_empty()) {
                value.views = value.places.clone();
            }
        }
    }

    fn invoke(
        &mut self,
        signature: &Signature,
        recv: Option<&Value>,
        args: &[Value],
        arg_spans: &[Span],
        handles: &Handles,
        span: Span,
    ) -> Value {
        // The `in` a help is trying out on this callee ([`analyse_body_assuming`]).
        let names = |who: &Called| {
            signature.owner == Some(who.home)
                && signature.name == who.name
                && signature.which == who.which
        };
        let assumed = self
            .assumed
            .ins
            .as_ref()
            .filter(|(who, _)| names(who) && signature.sig.ret_ties.is_empty())
            .map(|(_, paths)| {
                let mut s = signature.clone();
                s.sig.ret_ties = paths.clone();
                s
            });
        let signature = assumed.as_ref().unwrap_or(signature);
        // The `kills` a help is trying out on it ([`analyse_body_killing`]).
        let assumed = self
            .assumed
            .kills
            .iter()
            .find(|(who, _)| names(who) && !signature.sig.kills_unknown)
            .map(|(_, paths)| {
                let mut s = signature.clone();
                s.sig.kills = paths.clone();
                s
            });
        let signature = assumed.as_ref().unwrap_or(signature);
        let outer_foreign = self.foreign;
        self.foreign |= signature.sig.kills_unknown;
        let scope = signature.scope(self.table, self.res);
        let origins = |value: &Value, reference: bool| {
            if reference {
                value.views.clone()
            } else {
                value.places.clone()
            }
        };
        let receiver = recv
            .map(|r| if r.places.is_empty() { r.views.clone() } else { r.places.clone() })
            .unwrap_or_default();
        // A view taken by value is bound by what it views, as a reference is by what it
        // refers to (D-0093).
        let params = signature
            .sig
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let view = super::points(&p.ty) || self.table.placed_as_view(&p.ty);
                args.get(i).map(|v| origins(v, view)).unwrap_or_default()
            })
            .collect::<Vec<_>>();
        let first = |origins: &[Origin]| origins.first().map(|o| o.target.clone());
        let initial = Bindings {
            receiver: first(&receiver),
            params: params.iter().map(|o| first(o)).collect(),
        };
        let mut variants = vec![initial.clone()];
        // Every tie has exactly one root, so varying one argument at a time gives the
        // union without a Cartesian product of branch-merged argument origins.
        for origin in receiver.iter().skip(1) {
            variants.push(Bindings { receiver: Some(origin.target.clone()), ..initial.clone() });
        }
        for (i, origins) in params.iter().enumerate() {
            for origin in origins.iter().skip(1) {
                let mut bindings = initial.clone();
                bindings.params[i] = Some(origin.target.clone());
                variants.push(bindings);
            }
        }
        let mut value = Value::default();
        let mut kills = Vec::new();
        for bindings in variants {
            match signature.effects(&scope, &bindings) {
                Ok(effects) => {
                    // A kill through a temporary, `make().push(x)`: nothing this body can
                    // still use is in it, since a view of a temporary cannot be kept (DZ0407).
                    let temporary = |v: Option<&Value>| {
                        v.is_some_and(|v| v.places.is_empty() && v.views.is_empty() && !v.unknown)
                    };
                    let unbound_are_temporaries = (bindings.receiver.is_some()
                        || signature.sig.takes_self.is_none()
                        || temporary(recv))
                        && signature.sig.params.iter().enumerate().all(|(i, p)| {
                            !super::mutable_input(&p.ty)
                                || bindings.params.get(i).is_some_and(Option::is_some)
                                || temporary(args.get(i))
                        });
                    // A raw pointer given for a parameter the clause kills through, with
                    // nothing known of what it points at: C's handle, most often. It has
                    // its own help, which names the binding that makes it safe (T-0678).
                    let raw = signature.sig.params.iter().enumerate().any(|(i, p)| {
                        matches!(p.ty, Ty::Ptr { .. })
                            && bindings.params.get(i).is_some_and(Option::is_none)
                            && args.get(i).is_some_and(|v| v.views.is_empty() && v.unknown)
                    });
                    if effects.incomplete && !unbound_are_temporaries {
                        self.incomplete(
                            span,
                            if raw {
                                RAW_POINTER_KILLED
                            } else {
                                "a call effect has unknown provenance"
                            },
                        );
                    }
                    for kill in effects.kills {
                        if !kills.contains(&kill.place) {
                            kills.push(kill.place);
                        }
                    }
                    match &effects.result {
                        ReturnTie::Explicit(_) | ReturnTie::Elided(_) => {
                            // A Dazzle body held to its tie, not C's or an `unsafe fn`'s.
                            value.vouched = !signature.sig.is_unsafe
                                && (signature.sig.has_body || signature.sig.takes_self.is_some());
                            // `in (a, b)`: the result may be in either, so it holds a view
                            // of each, and a kill of any ends it.
                            let paths: Vec<Option<&TiePath>> = match &effects.result {
                                ReturnTie::Explicit(_) => effects
                                    .result_paths
                                    .iter()
                                    .map(|i| signature.sig.ret_ties.get(*i))
                                    .collect(),
                                _ => vec![None],
                            };
                            for (place, path) in effects.result.places().iter().zip(paths) {
                                // Bound through an input that may be anywhere under a value,
                                // `hero.pack.first()` with `hero` from a result with no `in`:
                                // anywhere under it too, whatever the signature says it is
                                // in relative to that input (T-0324).
                                let root = match path {
                                    Some(p) => signature.known.one(&scope, p).ok().map(|n| n.root),
                                    None if bindings.receiver.as_ref() == Some(place) => {
                                        Some(dz_check::ties::Root::SelfValue)
                                    }
                                    None => bindings
                                        .params
                                        .iter()
                                        .position(|b| b.as_ref() == Some(place))
                                        .map(dz_check::ties::Root::Param),
                                };
                                let (bound, inputs): (Option<&Place>, &[Origin]) = match root {
                                    Some(dz_check::ties::Root::SelfValue) => {
                                        (bindings.receiver.as_ref(), &receiver)
                                    }
                                    Some(dz_check::ties::Root::Param(i)) => (
                                        bindings.params.get(i).and_then(Option::as_ref),
                                        params.get(i).map_or(&[][..], Vec::as_slice),
                                    ),
                                    _ => (None, &[]),
                                };
                                if let Some(input) =
                                    inputs.iter().find(|o| Some(&o.target) == bound && o.anywhere())
                                {
                                    let origin = Origin { dead: None, ..input.clone() };
                                    if !value.views.contains(&origin) {
                                        value.views.push(origin);
                                    }
                                    continue;
                                }
                                // A result `in` a place is that place's own bytes, not what it
                                // owns: `-> &mut Actor in w.hero` is the `Actor`, so a push
                                // into its pack does not end it (T-0460). `@*` and a result
                                // with no `in` are anywhere under the place, what it owns
                                // included. A storage, `in self@items`, was always exact.
                                //
                                // A result of another type than the place, `-> &mut Actor in
                                // w`, is somewhere inside its bytes, but where is not known: a
                                // change made through it cannot be placed, so it is taken as
                                // anywhere under the place, as before. Naming the place itself,
                                // `in w.hero`, which `dz fix` writes, makes it exact.
                                let storage = matches!(place.steps.last(), Some(Step::Storage));
                                let elided = path.is_none();
                                // A tie is the memory its type says, whatever the type of the
                                // first field it names: `in self@text` on a `String` is the
                                // text, a `&str` into it is in it, as the type's `kills
                                // self@text` ends it.
                                let tie = path.is_some_and(|p| {
                                    matches!(
                                        p.steps.last(),
                                        Some(dz_ast::TieStep::Tie(t)) if t.name != "*"
                                    ) || matches!(
                                        p.steps.last(),
                                        Some(dz_ast::TieStep::Keyed(_, _, true))
                                    )
                                });
                                let itself = tie
                                    || path.and_then(|p| super::path_ty(&scope, p)).is_some_and(
                                        |t| t.peeled() == view_result(&signature.sig.ret).peeled(),
                                    );
                                let broad = !storage
                                    && (elided
                                        || !itself
                                        || path.is_some_and(dz_check::ties::ends_anywhere));
                                // Through a view struct's view field: in what the input
                                // holds, not in the local holding it (spec §6.7).
                                if let Some(held) = path.and_then(|p| {
                                    self.through_view_field(signature, &scope, p, recv, args, broad)
                                }) {
                                    for origin in held {
                                        if !value.views.contains(&origin) {
                                            value.views.push(origin);
                                        }
                                    }
                                    continue;
                                }
                                // In a view struct whole: anywhere in what it views (D-0093).
                                // Not where it views, though a struct built by a literal views
                                // an exact place: its method may return anything under that
                                // place, an element of the list it views say (T-0461).
                                let whole = path.is_none_or(|p| {
                                    signature.known.one(&scope, p).is_ok_and(|n| n.steps.is_empty())
                                });
                                if let Some(held) = whole
                                    .then(|| self.what_it_views(&Origin::at(place.clone())))
                                    .flatten()
                                {
                                    for origin in held {
                                        let origin = origin.broadened();
                                        if !value.views.contains(&origin) {
                                            value.views.push(origin);
                                        }
                                    }
                                    continue;
                                }
                                let target =
                                    logical_result(signature, &scope, &bindings, path, place);
                                // A tie reached through no pointer's storage is memory inside
                                // the input itself, a short `String`'s text say (T-0156). When
                                // the input lives in another value's storage, an element of a
                                // list, the view dies with that storage too, as a field read
                                // through the element would (`Origin::field`): growing or
                                // sorting the list moves the element and what is inside it.
                                let bound = bindings
                                    .receiver
                                    .iter()
                                    .chain(bindings.params.iter().flatten())
                                    .collect::<Vec<_>>();
                                let holders: Vec<Place> = receiver
                                    .iter()
                                    .chain(params.iter().flatten())
                                    .filter(|o| {
                                        o.tie != o.target
                                            && bound.contains(&&o.target)
                                            && o.target.covers(place)
                                            && !place.past(&o.target).contains(&Step::Storage)
                                    })
                                    .map(|o| o.tie.clone())
                                    // And named through `[*]`, `in xs[*]@text`: inside the
                                    // array the elements are in, as `&xs[0]` is (T-0462).
                                    .chain(path.into_iter().flat_map(|p| {
                                        super::element_arrays(&scope, p)
                                            .into_iter()
                                            .filter_map(|a| a.bind(&bindings))
                                    }))
                                    .collect();
                                for holder in holders {
                                    let inside = Origin {
                                        target: target.clone(),
                                        tie: holder,
                                        broad: false,
                                        payload: None,
                                        dead: None,
                                        unsaid: None,
                                    };
                                    if !value.views.contains(&inside) {
                                        value.views.push(inside);
                                    }
                                }
                                // Tied to the input whole only because the signature says
                                // no more: remembered, so a use a kill ends can say that an
                                // `in` there may be the cure (T-0308). A `virtual` method's
                                // `in` is its overriders' too, so it is not one to narrow.
                                let unsaid = signature
                                    .owner
                                    .filter(|_| {
                                        broad
                                            && matches!(effects.result, ReturnTie::Elided(_))
                                            && signature.sig.has_body
                                            && signature.sig.dispatch == dz_ast::Dispatch::Static
                                    })
                                    .map(|home| {
                                        let known = self.unsaid.iter().position(|u| {
                                            u.home == home
                                                && u.name == signature.name
                                                && u.which == signature.which
                                        });
                                        known.unwrap_or_else(|| {
                                            let name = signature.name.clone();
                                            let which = signature.which;
                                            self.unsaid.push(Called { home, name, which });
                                            self.unsaid.len() - 1
                                        }) as u32
                                    });
                                // Its own bytes may still change under it: a short `String`'s
                                // text is inside the string, rewritten when it grows. So any
                                // kill of the place, or of what holds it, ends it, as a kill of
                                // a union ends a view of its payload; one strictly inside it,
                                // into what it owns, does not.
                                let payload = (!storage && !broad)
                                    .then(|| Inside { whole: place.clone(), layers: None });
                                let origin = Origin {
                                    target,
                                    tie: place.clone(),
                                    broad,
                                    payload,
                                    dead: None,
                                    unsaid,
                                };
                                if !value.views.contains(&origin) {
                                    value.views.push(origin);
                                }
                            }
                            for root in result_roots(signature, &scope) {
                                let input = match root {
                                    dz_check::ties::Root::SelfValue => &receiver,
                                    dz_check::ties::Root::Param(i) => &params[i],
                                    // The clause bound the static's own place above.
                                    dz_check::ties::Root::Static(_) => continue,
                                };
                                // A result in an input that is a local view, a `str` say,
                                // is in what that local views too: `v.trim()` dies with
                                // the text `v` points into, not only with `v`. A view
                                // struct stands for what it views alone (D-0093).
                                let mut all = Vec::new();
                                for origin in input {
                                    if let Some(held) = self.what_it_views(origin) {
                                        all.extend(held.iter().map(Origin::broadened));
                                        continue;
                                    }
                                    all.push(origin.clone());
                                    if origin.target.steps.is_empty() {
                                        if let Some(v) = self.state.get(&origin.target.local) {
                                            all.extend(v.views.iter().cloned());
                                        }
                                    }
                                }
                                for origin in all {
                                    if !value.views.contains(&origin) {
                                        value.views.push(origin);
                                    }
                                }
                            }
                        }
                        // An elided result whose view inputs hold nothing that dies, static
                        // text say, holds nothing either: `"a b".split_whitespace()` is in
                        // the literal, which no place names (spec §6.7).
                        ReturnTie::Unknown if self.static_inputs(signature, recv, args) => {
                            value.exact = true;
                        }
                        // A view struct's constructor with a body keeps only what it says
                        // `into` of, which its body is held to and the arm after this binds:
                        // an argument with no `into` is only read (D-0155 point 5).
                        ReturnTie::Unknown
                            if signature.sig.takes_self.is_none()
                                && signature.sig.ret_ties.is_empty()
                                && signature.sig.has_body
                                && self.table.placed_as_view(&signature.sig.ret) =>
                        {
                            value.exact = true;
                        }
                        // One with none, which nothing checks, keeps what it is given: its
                        // value is in every view input, as `in (a, b)` says (D-0093).
                        ReturnTie::Unknown
                            if signature.sig.takes_self.is_none()
                                && signature.sig.ret_ties.is_empty()
                                && self.table.placed_as_view(&signature.sig.ret) =>
                        {
                            for (i, p) in signature.sig.params.iter().enumerate() {
                                if !dz_check::ties::view_input(self.table, &p.ty) {
                                    continue;
                                }
                                let arg = args.get(i);
                                if arg.is_none_or(|a| a.unknown) {
                                    value.unknown = true;
                                }
                                for origin in &params[i] {
                                    let held = self
                                        .what_it_views(origin)
                                        .unwrap_or_else(|| vec![origin.clone()]);
                                    for o in held {
                                        if !value.views.contains(&o) {
                                            value.views.push(o);
                                        }
                                    }
                                }
                            }
                        }
                        // `in (self, separator)` given a literal separator: a root that holds
                        // nothing that dies adds nothing, and the result is in the others.
                        ReturnTie::Unknown
                            if !signature.sig.ret_ties.is_empty()
                                && self
                                    .static_roots_only_unbound(signature, &scope, recv, args) =>
                        {
                            for root in result_roots(signature, &scope) {
                                let input = match root {
                                    dz_check::ties::Root::SelfValue => &receiver,
                                    dz_check::ties::Root::Param(i) => &params[i],
                                    dz_check::ties::Root::Static(_) => continue,
                                };
                                for origin in input {
                                    // In the input somewhere, as `in self` says of a result
                                    // with one root (the arm above): any kill inside it ends
                                    // the result, `xs.clear()` ending `xs.filter(keep)`
                                    // (T-0448).
                                    let held = self
                                        .what_it_views(origin)
                                        .unwrap_or_else(|| vec![origin.broadened()]);
                                    for o in held {
                                        if !value.views.contains(&o) {
                                            value.views.push(o);
                                        }
                                    }
                                    if origin.target.steps.is_empty() {
                                        if let Some(v) = self.state.get(&origin.target.local) {
                                            for o in v.views.clone() {
                                                if !value.views.contains(&o) {
                                                    value.views.push(o);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        // `m.remove(&k)`, `in self@home`: what comes out of a container of
                        // views is in what the container holds, which the caller of this
                        // reads, and in no other input.
                        ReturnTie::Unknown
                            if !signature.sig.ret_home.is_empty()
                                && recv.is_some_and(|r| !self.view_holders(r).is_empty()) =>
                        {
                            value.unknown = recv.is_some_and(|r| r.unknown);
                        }
                        ReturnTie::Unknown => {
                            value.unknown = true;
                            if !receiver.is_empty() || params.iter().any(|p| !p.is_empty()) {
                                // A raw pointer from an allocator, say: untied, so safe code
                                // can neither read through it nor make a reference of it
                                // (spec §5.2, T-0114), and losing where it points hides
                                // nothing.
                                let raw = matches!(
                                    signature.sig.ret,
                                    Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::RawCStr
                                );
                                self.unsafe_depth += u32::from(raw);
                                self.unchecked(
                                    span,
                                    "a returned view has no unambiguous input tie",
                                );
                                self.unsafe_depth -= u32::from(raw);
                            }
                        }
                        // The signature's result holds no view: a plain `T` given static text at
                        // most, since a view there is refused (DZ0517, D-0093). Not when it owns
                        // memory: a `String` holds no view, but a view into it dies with it.
                        ReturnTie::None => {
                            value.exact = !self.table.needs_drop(&signature.sig.ret);
                        }
                    }
                }
                Err(_) => self.incomplete(span, "a callee's tie path does not resolve"),
            }
        }
        // A view struct made with `into @t` is kept in exactly what each such argument was
        // given, and in nothing an argument with no `into` gave, which it only read (spec
        // §6.7, D-0155): `Edit(&mut xs)` is at `xs`, and an argument already anywhere in
        // `world` stays so. Its ties are one span of validity, so a kill of any ends it.
        let filled: Vec<usize> = signature
            .sig
            .params
            .iter()
            .enumerate()
            .filter(|(_, p)| p.into.is_some())
            .map(|(i, _)| i)
            .collect();
        if !filled.is_empty() {
            value.views = Vec::new();
            for origin in filled.iter().flat_map(|i| params.get(*i).into_iter().flatten()) {
                let origin = Origin { dead: None, unsaid: None, ..origin.clone() };
                if !value.views.contains(&origin) {
                    value.views.push(origin);
                }
            }
            value.unknown = filled.iter().any(|i| args.get(*i).is_some_and(|a| a.unknown));
            value.vouched = !signature.sig.is_unsafe && signature.sig.has_body;
            // Given only literals, it views exactly nothing that dies.
            value.exact = true;
        }
        // What the call binds is spelt in the callee's frame, or in that of the type whose
        // method produced it (`List::index`'s `self@items` bound to `w.b`), so each place is
        // made canonical in this one before it meets this body's own: a tie standing for
        // several places names them by its first, `w.b@items` as `w.a@items`, and a kill
        // through any of them ends a view into any other (§6.7, T-0207).
        value.views = {
            let mut views: Vec<Origin> = Vec::new();
            for origin in std::mem::take(&mut value.views) {
                let origin = self.canonical(origin);
                if !views.contains(&origin) {
                    views.push(origin);
                }
            }
            views
        };
        // The callee's `kills` paths in its own frame, worked out once for the call: each
        // kill below asks of each of them for each input, and resolving one is most of what
        // a call costs this walk (T-0291). One that does not resolve names nothing.
        let kill_paths: Vec<Rc<super::Path>> = if kills.is_empty() {
            Vec::new()
        } else {
            signature.sig.kills.iter().filter_map(|p| signature.known.one(&scope, p).ok()).collect()
        };
        for exact in kills {
            // The input the clause names this kill through. Where that input may be anywhere
            // under a value, so may what the call kills, and the kill is of that value whole:
            // `hero.pack.push(1)`, `hero` from a result with no `in`, kills `world` (T-0324).
            // Which input it was is still `exact`'s, so the call is not refused for it.
            let owner = |root: dz_check::ties::Root, origins: &[Origin]| {
                kill_paths.iter().find_map(|p| {
                    if p.root != root {
                        return None;
                    }
                    origins.iter().find(|o| o.target.followed_by(&p.steps) == exact).cloned()
                })
            };
            let wide = std::iter::once(owner(dz_check::ties::Root::SelfValue, &receiver))
                .chain(
                    params
                        .iter()
                        .enumerate()
                        .map(|(i, o)| owner(dz_check::ties::Root::Param(i), o)),
                )
                .flatten()
                .find(Origin::anywhere);
            let kill = wide.map_or_else(|| exact.clone(), |o| o.target);
            let canonical = self.canonical(Origin::at(kill.clone())).target;
            // Independent argument aliases that the call can invalidate cannot safely
            // be given to it. The argument through which this kill happens is allowed:
            // `reset(&mut world)` is what the clause is for.
            let receiver_owns_kill = kill_paths.iter().any(|p| {
                p.root == dz_check::ties::Root::SelfValue
                    && receiver.iter().any(|o| o.target.followed_by(&p.steps) == exact)
            }) || (signature.sig.kills_unknown
                && signature.sig.takes_self == Some(true)
                && signature.sig.is_mut
                && receiver.iter().any(|o| o.target == exact));
            // The inputs the clause kills this through, and the others that reach it, by
            // name and argument: the receiver first, then the parameters in order.
            let mut naming: Vec<(String, Option<Span>)> = Vec::new();
            let mut reaching: Vec<(String, Option<Span>)> = Vec::new();
            let reaches = |origins: &[Origin]| origins.iter().any(|o| o.target.covers(&kill));
            // What dies may be in the value of an `Rc`, which any `Rc` of a type whose value
            // may be the same one reaches, wherever it is held: an argument holding one
            // reaches what dies, by value too, since the callee can take a view through it
            // (spec §14.5, T-0272).
            let shared = self.shared_type_of(&kill).or_else(|| self.shared_type_of(&canonical));
            let through_handle = |held: &[Ty]| {
                shared.as_ref().is_some_and(|t| held.iter().any(|h| self.table.handles_meet(t, h)))
            };
            if receiver_owns_kill {
                naming.push(("self".into(), None));
            } else if reaches(&receiver) || through_handle(&handles.receiver) {
                reaching.push(("self".into(), None));
            }
            if !receiver_owns_kill {
                for origin in &receiver {
                    let ended = origin.ended_by(&kill, Reach::Owned)
                        || origin.ended_by(&canonical, Reach::Owned);
                    if ended && self.reported.insert(span) {
                        self.result.invalid_uses.push(InvalidUse {
                            span,
                            tie: origin.tie.clone(),
                            next_pass: false,
                            by_drop: false,
                            unsaid: None,
                            killed: BodyKill { place: kill.clone(), span, kind: KillKind::Call },
                        });
                    }
                }
            }
            for (i, origins) in params.iter().enumerate() {
                let owns_kill = kill_paths.iter().any(|p| {
                    p.root == dz_check::ties::Root::Param(i)
                        && origins.iter().any(|o| o.target.followed_by(&p.steps) == exact)
                }) || (signature.sig.kills_unknown
                    && super::mutable_input(&signature.sig.params[i].ty)
                    && origins.iter().any(|o| o.target == exact));
                // A value parameter is a copy made before the callee runs, so where it was
                // read from cannot dangle inside the call: `counts.insert(*n, 0)`.
                let holds = super::points(&signature.sig.params[i].ty);
                let name = signature.sig.params[i].name.clone();
                let held = handles.params.get(i).map_or(&[][..], Vec::as_slice);
                if owns_kill {
                    naming.push((name, arg_spans.get(i).copied()));
                } else if (holds && reaches(origins)) || through_handle(held) {
                    reaching.push((name, arg_spans.get(i).copied()));
                }
                if !owns_kill && holds {
                    for origin in origins {
                        let ended = origin.ended_by(&kill, Reach::Owned)
                            || origin.ended_by(&canonical, Reach::Owned);
                        if ended && self.reported.insert(span) {
                            self.result.invalid_uses.push(InvalidUse {
                                span,
                                tie: origin.tie.clone(),
                                next_pass: false,
                                by_drop: false,
                                unsaid: None,
                                killed: BodyKill {
                                    place: kill.clone(),
                                    span,
                                    kind: KillKind::Call,
                                },
                            });
                        }
                    }
                }
            }
            // A call may reach what it kills through one argument only (D-0094 point 1): the
            // callee was checked with its parameters taken as separate. Another argument
            // pointing at the owner of what dies (`append_copy(&mut ys, &ys)`), or naming
            // the same kill, would dangle inside it. Memory that cannot die, an `i32`
            // field, is no reason to refuse two arguments.
            // A static the clause names is one of the callee's roots too, apart from its
            // parameters inside it: `read_and_grow(&SCORES.list)`, whose body views `xs` and
            // grows `SCORES.list`, would read freed memory, so an argument reaching what a
            // static loses is refused as one reaching what a parameter loses is (T-0469).
            if naming.is_empty()
                && kill_paths.iter().any(|p| {
                    matches!(p.root, dz_check::ties::Root::Static(sym)
                        if super::static_of(exact.local) == Some(sym))
                })
            {
                let root = Place::local(exact.local);
                naming.push((super::report::render(self.table, self.res, self.body, &root), None));
            }
            if let Some((through, _)) = naming.first() {
                let other = naming.get(1).or_else(|| reaching.first());
                if let Some((other, other_span)) = other {
                    if self.owns_memory(&kill) && self.reported.insert(span) {
                        self.result.aliased_kills.push(AliasedKill {
                            span,
                            killed: kill.clone(),
                            through: through.clone(),
                            other: other.clone(),
                            other_span: *other_span,
                            by_handle: false,
                        });
                    }
                }
            }
            let also = (canonical != kill).then_some(&canonical);
            // Through a reference to a payload, `replace(p, v)`, the callee writes that payload
            // and not the union or optional it is in. The least of the inputs that name it.
            let layers = kill_paths
                .iter()
                .flat_map(|p| {
                    let given: &[Origin] = match p.root {
                        dz_check::ties::Root::SelfValue => &receiver,
                        dz_check::ties::Root::Param(i) => &params[i],
                        dz_check::ties::Root::Static(_) => &[],
                    };
                    given.iter().filter(|o| o.target.followed_by(&p.steps) == exact).map(|o| {
                        if p.steps.is_empty() {
                            o.layers()
                        } else {
                            0
                        }
                    })
                })
                .min()
                .filter(|_| kill == exact)
                .unwrap_or(0);
            self.kill_spelt(kill.clone(), layers, also, span, KillKind::Call);
        }
        // Trusted whatever was known of the inputs: the callee's body is held to the tie its
        // signature declares, `in` or elided to its one view input (T-0114).
        let inputs = usize::from(signature.sig.takes_self.is_some())
            + signature
                .sig
                .params
                .iter()
                .filter(|p| dz_check::ties::view_input(self.table, &p.ty))
                .count();
        let declares = !signature.sig.ret_ties.is_empty() || inputs == 1;
        value.vouched |= declares
            && !signature.sig.is_unsafe
            && (signature.sig.has_body || signature.sig.takes_self.is_some());
        // A C or C++ result in nothing but raw pointers it was given has no tie (T-0378): a
        // pointer is untied, so `or` on it needs `unsafe`, and a reference, which is safe to
        // use as it is, needs it at the call.
        if dz_check::ties::foreign_untied(self.table, &signature.sig) {
            if matches!(view_result(&signature.sig.ret), Ty::Ref { .. }) {
                if self.unsafe_depth == 0 && !self.result.untied_references.contains(&span) {
                    self.result.untied_references.push(span);
                }
            } else {
                value = Value { owned: value.owned, ..Value::default() };
            }
        }
        self.foreign = outer_foreign;
        value
    }

    fn branches(&mut self, blocks: &[Option<BlockId>]) -> Value {
        let entry = self.state.clone();
        let held_entry = self.held.clone();
        let scope_entry = self.scopes.clone();
        let mut scopes = scope_entry.clone();
        let mut joined = None;
        let mut held_joined: Option<Vec<Value>> = None;
        let mut value = Value::default();
        for block in blocks {
            self.state = entry.clone();
            self.held = held_entry.clone();
            self.scopes = scope_entry.clone();
            self.live = true;
            let branch = block.map(|b| self.block(b)).unwrap_or_default();
            if self.live {
                self.hoisted(&scope_entry, &mut scopes);
                merge_value(&mut value, &branch);
                if let Some(joined) = &mut joined {
                    merge_state(joined, &self.state);
                } else {
                    joined = Some(self.state.clone());
                }
                if let Some(held) = &mut held_joined {
                    merge_held(held, &self.held);
                } else {
                    held_joined = Some(self.held.clone());
                }
            }
        }
        self.live = joined.is_some();
        if self.live {
            self.scopes = scopes;
        }
        self.state = joined.unwrap_or(entry);
        self.held = held_joined.unwrap_or(held_entry);
        value
    }

    /// Adds to `scopes` each temporary a branch held for the statement around it, which
    /// lives past the branch: what `self.scopes` has now and `entry`, before it, had not.
    fn hoisted(&self, entry: &[Vec<Exit>], scopes: &mut [Vec<Exit>]) {
        for ((now, was), into) in self.scopes.iter().zip(entry).zip(scopes) {
            for exit in now.iter().skip(was.len()) {
                if !into.contains(exit) {
                    into.push(*exit);
                }
            }
        }
    }

    /// The blocks `e` takes its value from.
    fn takes_value_of(&mut self, e: ExprId) {
        let mut blocks = Vec::new();
        match &self.body.expr(e).kind {
            hir::ExprKind::Block(b) | hir::ExprKind::Formatted { body: b, .. } => blocks.push(*b),
            hir::ExprKind::If { then, else_branch, .. }
            | hir::ExprKind::IfLet { then, else_branch, .. } => {
                blocks.push(*then);
                blocks.extend(*else_branch);
            }
            hir::ExprKind::Switch { arms, default, .. } => {
                blocks.extend(arms.iter().map(|a| a.body));
                blocks.extend(*default);
            }
            hir::ExprKind::Or { clause: hir::OrClause::Block { body, .. }, .. } => {
                blocks.push(*body);
            }
            _ => {}
        }
        self.value_blocks.extend(blocks);
    }

    fn loop_body(
        &mut self,
        cond: Option<ExprId>,
        body: BlockId,
        label: Option<u32>,
        fresh: &[(LocalId, Value)],
        iterator: Option<(Span, Value, StmtId)>,
    ) {
        let iterator_key = iterator.as_ref().map(|(_, value, _)| {
            let key = LocalId((self.body.locals.len() + self.loops.len()) as u32);
            self.state.insert(key, value.clone());
            key
        });
        let entry = self.state.clone();
        let held_entry = self.held.clone();
        let scope_entry = self.scopes.clone();
        let mut header = entry.clone();
        let mut held_header = held_entry;
        self.loops.push(Loop { label, scope_depth: self.scopes.len(), ..Loop::default() });
        let frame = self.loops.len() - 1;
        let mut exit = entry;
        let mut held_exit = held_header.clone();
        let mut exit_live = true;
        for iteration in 0..32 {
            self.loops[frame].breaks.clear();
            self.loops[frame].continues.clear();
            self.state = header.clone();
            self.held = held_header.clone();
            self.scopes = scope_entry.clone();
            self.live = true;
            if let Some(cond) = cond {
                self.on_its_own(cond);
            }
            if let (Some(key), Some((span, _, stmt))) = (iterator_key, &iterator) {
                if let Some(value) = self.state.get(&key).cloned() {
                    let found = self.result.invalid_uses.len();
                    self.read(&value, *span);
                    for u in &mut self.result.invalid_uses[found..] {
                        u.next_pass = true;
                    }
                }
                self.stmt_writes(*stmt, &mut Value::default());
            }
            let condition_exit = self.state.clone();
            let condition_live = self.live;
            let condition_held = self.held.clone();
            for (local, value) in fresh {
                self.bind(*local, value.clone());
            }
            if self.live {
                self.block(body);
            }
            if self.live {
                for (local, _) in fresh {
                    self.local_dropped(*local, self.body.block(body).span, &mut Value::default());
                }
            }
            let mut next = header.clone();
            let mut held_next = held_header.clone();
            if self.live {
                merge_state(&mut next, &self.state);
                merge_held(&mut held_next, &self.held);
            }
            for (state, held) in &self.loops[frame].continues {
                merge_state(&mut next, state);
                merge_held(&mut held_next, held);
            }
            exit = condition_exit;
            held_exit = condition_held;
            exit_live = condition_live || !self.loops[frame].breaks.is_empty();
            for (state, held) in &self.loops[frame].breaks {
                merge_state(&mut exit, state);
                merge_held(&mut held_exit, held);
            }
            let mut bounded = false;
            for value in next.values_mut().chain(&mut held_next) {
                bounded |= bound(value);
            }
            if bounded {
                self.incomplete(
                    self.body.block(body).span,
                    "loop provenance exceeded the analysis bound",
                );
            }
            if next == header && held_next == held_header {
                break;
            }
            header = next;
            held_header = held_next;
            if iteration == 31 {
                self.incomplete(self.body.block(body).span, "loop provenance did not converge");
            }
        }
        self.loops.pop();
        self.state = exit;
        if let Some(key) = iterator_key {
            self.state.remove(&key);
        }
        self.held = held_exit;
        if exit_live {
            // What the condition held, `while next(&make())`, lives past the loop.
            let mut scopes = scope_entry.clone();
            self.hoisted(&scope_entry, &mut scopes);
            self.scopes = scopes;
        }
        self.live = exit_live;
    }

    /// A reference to the payload of the union or optional `subject` denotes.
    fn payload_ref(&self, subject: ExprId, value: &Value) -> Value {
        let views = self.targets(subject, value).iter().map(Origin::payload).collect();
        Value { views, unknown: value.unknown, ..Value::default() }
    }

    /// The payload of an optional, taken out by value. An optional carries the views of
    /// what it holds where they were followed into it; otherwise a view taken out of one
    /// has unknown provenance.
    fn unwrapped(&mut self, operand: ExprId, value: Value, span: Span) -> Value {
        if let Ty::Optional(inner) = self.body.ty(operand).peeled_refs() {
            // A plain `T?` holds no view (D-0093), and an exact one, `none`, holds none. A
            // reference or nothing, `(&T)?`, carries its views as the reference does, as the
            // `^T` it replaced did (T-0323).
            if self.holds_views(inner)
                && !matches!(**inner, Ty::Ref { .. })
                && !value.exact
                && value.views.is_empty()
                && value.parts.is_empty()
            {
                self.unchecked(span, "optional view provenance is not modeled yet");
                // Where its memory is does not depend on its views: a region or a home stays.
                return Value { unknown: true, owned: value.owned, ..Value::default() };
            }
        }
        value
    }

    // --- regions (spec §14.6) ---------------------------------------------------------

    /// Whether `e` reads a place by value without moving it, which for a copyable type is
    /// a copy (spec §6.3): `counts.insert(word, 1)`, `let y = x`. `move(x)` is not one,
    /// and a move-only place read by value is `DZ0403` before this runs.
    fn is_copy(&self, e: ExprId) -> bool {
        matches!(
            self.body.expr(e).kind,
            hir::ExprKind::Local(_)
                | hir::ExprKind::Field { .. }
                | hir::ExprKind::TupleIndex { .. }
                | hir::ExprKind::Index { .. }
                | hir::ExprKind::Deref(_)
        ) && self.table.copyable(self.body.ty(e))
    }

    /// `value`, as computed by `e`, where it is taken by value: a copy carries none of the
    /// regions of what it copies, since a copy builds in its own placement, the heap unless
    /// it is placed (T-0117 step 3). The check trusts that rule of `List::copy`,
    /// `HashMap::copy` and the member-wise copies as it trusts std's clauses (§6.7). A copy
    /// that is a proposed site carries its own region (T-0140).
    fn passed(&mut self, e: ExprId, value: Value) -> Value {
        if self.regions.is_some() && self.is_copy(e) {
            self.region_site(e, value.without_owned())
        } else if self.homes.is_some() && self.is_copy(e) {
            value.without_owned()
        } else {
            value
        }
    }

    /// Whether argument `arg` of a call to `callee` stays in the call ([`Staying`]).
    fn stays_in_call(&self, callee: &Callee, args: &[ExprId], arg: usize) -> bool {
        let (Some(staying), Some(module)) = (self.staying, self.walk_module()) else {
            return false;
        };
        staying.stays(self.table, self.res, self.body, module, callee, args, arg)
    }

    /// Whether what the callee is given for its input `input`, its `self` when `None`, may
    /// leave in the call for somewhere no clause names ([`Staying::leaves`]).
    fn leaves_in_call(&self, callee: &Callee, args: &[ExprId], input: Option<usize>) -> bool {
        match (self.staying, self.walk_module()) {
            (Some(staying), Some(module)) => {
                staying.leaves(self.body, self.res, module, callee, args, input)
            }
            _ => false,
        }
    }

    /// `owned` leaves for somewhere no clause names, in [`analyse_leaving`]'s walk.
    fn homes_leave(&mut self, owned: &[usize], span: Span) {
        if let Some(left) = self.homes.as_mut().and_then(|h| h.left.as_mut()) {
            left.extend(owned.iter().map(|s| (*s, span)));
        }
    }

    /// What a call keeps of its inputs' memory that no clause of its callee's says, in
    /// [`analyse_leaving`]'s walk. A by-value argument no clause speaks of stays in the call or
    /// is the callee's to keep anywhere, as the region check takes it.
    fn homes_left_by(&mut self, callee: &Callee, args: &[ExprId], values: &[Value], call: ExprId) {
        if self.homes.as_ref().is_none_or(|h| h.left.is_none()) {
            return;
        }
        let span = self.body.expr(call).span;
        let signature = self.signature_at(callee, args, call);
        let made = matches!(callee, Callee::Ctor { .. });
        // `Rc(v)`, whose value another handle may keep: `std`'s other constructors hold what
        // they are given where they are.
        let counted = made && crate::placement::counts_handles(self.res, callee);
        if let Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } = callee {
            if self.leaves_in_call(callee, args, None) {
                let owned = self.homes_under(*recv);
                self.homes_leave(&owned, span);
            }
        }
        for (i, (a, v)) in args.iter().zip(values).enumerate() {
            let ty = self.body.ty(*a);
            if matches!(ty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::Slice { .. }) {
                if self.leaves_in_call(callee, args, Some(i)) {
                    let owned = self.homes_under(*a);
                    self.homes_leave(&owned, span);
                }
                continue;
            }
            // An `Rc` is on the heap already.
            if !ty.has_params() && !crate::placement::keeps_allocator(self.table, self.res, ty) {
                continue;
            }
            let owned = self.passed(*a, v.clone()).all_owned();
            if owned.is_empty() || self.stays_in_call(callee, args, i) {
                continue;
            }
            let said = signature.as_ref().is_some_and(|s| {
                s.sig.params.get(i).is_some_and(|p| {
                    s.sig.ret_home.iter().any(|t| t.root.name == p.name)
                        || s.sig.sends.iter().any(|t| t.what.root.name == p.name)
                })
            });
            let held = made && !counted || crate::placement::boxes_argument(self.res, callee);
            if self.leaves_in_call(callee, args, Some(i)) || !(said || held) {
                self.homes_leave(&owned, span);
            }
        }
    }

    /// Whether argument `arg` of a constructor call becomes a field of the value it makes and
    /// nothing else, so the result is in its home, as the proposer reads it (T-0671).
    fn ctor_keeps(&self, callee: &Callee, arg: usize) -> bool {
        match (self.staying, self.regions.as_ref().and_then(|r| r.module)) {
            (Some(staying), Some(module)) => staying.ctor_keeps(self.res, module, callee, arg),
            _ => false,
        }
    }

    /// The local whose container argument `arg` of a call to `callee` is stored into, when
    /// the callee stores it into its receiver ([`Staying::stores`]) and the receiver is a
    /// by-value path from a local (T-0145).
    fn stored_into(&self, callee: &Callee, arg: usize) -> Option<LocalId> {
        let (staying, module) = (self.staying?, self.regions.as_ref()?.module?);
        if staying.stores(self.res, module, callee, arg).is_none()
            && !sends_to_self(self.table, callee, arg)
        {
            return None;
        }
        let Callee::Method { recv, .. } = callee else { return None };
        self.local_root(*recv)
    }

    /// Whether the callee's clauses say all that a by-value argument `i` can become, and it
    /// is followed there (T-0579): stored in each local container a `sends` hands it to,
    /// lent `&mut` (`keep(&mut names, name)`, `sends name to names`), or the call's result,
    /// `-> String in (a@home, b@home)`, which [`Self::region_clauses`] gives the regions
    /// of. A function's body keeps an argument past the call only where its clauses say
    /// (D-0097), so what is not one of those is dropped in the call.
    fn placed_by_clauses(
        &mut self,
        callee: &Callee,
        args: &[ExprId],
        i: usize,
        value: &Value,
        expression: ExprId,
    ) -> bool {
        let arg = args[i];
        if self.is_copy(arg) {
            return false;
        }
        let Some(signature) = self.signature_at(callee, args, expression) else { return false };
        let sig = &signature.sig;
        let Some(param) = sig.params.get(i) else { return false };
        if matches!(
            param.ty,
            Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Slice { .. }
        ) {
            return false;
        }
        let in_result =
            sig.ret_home.iter().any(|t| t.module.is_empty() && t.root.name == param.name)
                || self.ctor_keeps(callee, i);
        let mut stores = Vec::new();
        for send in sig.sends.iter().filter(|s| s.what.root.name == param.name) {
            if !send.what.steps.is_empty() || !send.what.module.is_empty() {
                return false;
            }
            let Some(j) = sig.params.iter().position(|p| p.name == send.to.root.name) else {
                return false;
            };
            let Some(&to) = args.get(j) else { return false };
            let hir::ExprKind::Ref { mutable: true, place, .. } = self.body.expr(to).kind else {
                return false;
            };
            let Some(container) = self.local_root(place) else { return false };
            stores.push(container);
        }
        if !in_result && stores.is_empty() {
            return false;
        }
        for container in stores {
            self.region_store(container, arg, value, expression);
        }
        true
    }

    /// `value`, argument `arg` of `call`, stored into the container in `container`: it may
    /// go only into one declared inside each of its regions' blocks, as for an assignment
    /// ([`Self::region_assign`]), and the container then holds it.
    fn region_store(&mut self, container: LocalId, arg: ExprId, value: &Value, call: ExprId) {
        let owned = self.passed(arg, value.clone()).all_owned();
        self.region_keep(container, owned, call);
    }

    /// [`Self::region_store`] of what is in the regions `owned`: an argument's own, or what a
    /// `sends` hands on from a place `call` is lent.
    fn region_keep(&mut self, container: LocalId, owned: Vec<usize>, call: ExprId) {
        if owned.is_empty() {
            return;
        }
        let span = self.body.expr(call).span;
        let Some(regions) = &mut self.regions else { return };
        let declared = regions.frames.get(&container).copied();
        let refused: Vec<usize> = owned
            .iter()
            .copied()
            .filter(|site| {
                // A value in an owner arena belongs in that one container (T-0120).
                if let Some(c) = regions.arena_of.get(*site).copied().flatten() {
                    return c != container;
                }
                match (declared, regions.active.get(&regions.sites[*site].1)) {
                    (Some(at), Some(frame)) => at < *frame,
                    _ => true,
                }
            })
            .collect();
        for site in &owned {
            regions.stored.insert((container, *site));
        }
        let recv = match &self.body.expr(call).kind {
            hir::ExprKind::Call { callee: Callee::Method { recv, .. }, .. } => *recv,
            _ => call,
        };
        self.refuse(&refused, Refusal::Stored(recv), span);
        let v = self.state.entry(container).or_default();
        for site in owned {
            if !v.owned.contains(&site) {
                v.owned.push(site);
            }
        }
    }

    /// The regions stored into the container a call takes an element out of: a `&mut self`
    /// method whose result owns memory, on a by-value path from a local (T-0145).
    fn taken_out(&self, callee: &Callee, call: ExprId) -> Vec<usize> {
        let Some(regions) = &self.regions else { return Vec::new() };
        let Callee::Method { recv, owner, name, .. } = callee else { return Vec::new() };
        let mutates = self
            .table
            .methods_sig(*owner)
            .and_then(|s| s.methods.get(name))
            .is_some_and(|sig| sig.takes_self == Some(true));
        if !mutates || !crate::storing::owns(self.table, self.body.ty(call)) {
            return Vec::new();
        }
        let Some(container) = self.local_root(*recv) else { return Vec::new() };
        let Some(v) = self.state.get(&container) else { return Vec::new() };
        v.owned.iter().copied().filter(|s| regions.stored.contains(&(container, *s))).collect()
    }

    /// `&mut place`: what was stored into a container under it is lost (T-0145).
    fn lend(&mut self, place: ExprId, span: Span) {
        let Some(regions) = &self.regions else { return };
        let Some(container) = self.local_root(place) else { return };
        let Some(v) = self.state.get(&container) else { return };
        let lost: Vec<usize> =
            v.owned.iter().copied().filter(|s| regions.stored.contains(&(container, *s))).collect();
        self.lost(&lost, "lent as `&mut` once stored", span);
    }

    /// Whether the site `call` may be made on every pass of a loop its region outlives
    /// (T-0145): its value, or a value holding it, is the argument a method keeps on every
    /// call, stored into a local's container that keeps everything stored into it
    /// ([`crate::storing::keeps`]). The region then grows only as the container does.
    fn kept_each_pass(&self, call: ExprId) -> bool {
        let (Some(staying), Some(module)) =
            (self.staying, self.regions.as_ref().and_then(|r| r.module))
        else {
            return false;
        };
        let body = self.body;
        let parent = crate::placement::value_parents(body);
        // `format!`'s text is stored as the macro's value (T-0149).
        let from = crate::placement::formatted_by(body, call).unwrap_or(call);
        let top = crate::placement::held_top(body, self.res, &parent, from);
        // The argument itself, or a `let`'s value moved into the call as surely
        // ([`crate::storing::stored_after_let`]), or a failed call's error, bound by
        // `{ e -> … }` and stored by the clause's first statements (T-0617).
        let bound = match parent.get(&call).map(|(p, _)| &body.expr(*p).kind) {
            Some(hir::ExprKind::Or {
                operand,
                clause: hir::OrClause::Block { binding: Some(b), body: clause },
            }) if *operand == call => {
                crate::storing::stored_in_order(body, *b, &body.block(*clause).stmts)
            }
            _ => None,
        };
        let (p, i) = match (bound, parent.get(&top)) {
            (Some(found), _) => found,
            (None, Some(&(p, _))) => {
                let hir::ExprKind::Call { args, .. } = &body.expr(p).kind else { return false };
                let Some(i) = args.iter().position(|a| *a == top) else { return false };
                (p, i)
            }
            (None, None) => match crate::storing::stored_after_let(body, top) {
                Some(found) => found,
                None => return false,
            },
        };
        let hir::ExprKind::Call { callee, .. } = &body.expr(p).kind else { return false };
        // Kept on every call, or added under a lookup that found nothing (T-0149).
        match staying.stores(self.res, module, callee, i) {
            Some(true) => {}
            Some(false) if crate::storing::adds_new(body, self.res, p) => {}
            _ => return false,
        }
        let Callee::Method { recv, .. } = callee else { return false };
        self.local_root(*recv).is_some_and(|l| crate::storing::keeps(body, self.table, self.res, l))
    }

    /// Whether the site `call`, in the region of the block at `frame`, may be made on every
    /// pass of the loops that region outlives (T-0146): its value is kept by a local that
    /// grows from itself ([`crate::storing::grown_by`]), declared outside each of those
    /// loops, so it lives from one pass to the next and nothing a pass makes dies with it.
    fn grown_each_pass(&self, call: ExprId, frame: usize) -> bool {
        let Some(regions) = &self.regions else { return false };
        let body = self.body;
        let parent = crate::placement::value_parents(body);
        let top = crate::placement::held_top(body, self.res, &parent, call);
        let Some(y) = crate::storing::grown_by(body, self.table, self.res, top) else {
            return false;
        };
        let Some(&declared) = regions.frames.get(&y) else { return false };
        self.loops.iter().filter(|l| frame < l.scope_depth).all(|l| declared < l.scope_depth)
    }

    /// `value`, computed by `e`, goes where the walk does not follow it: every region in it
    /// is refused. A copy carries none of them, only its own when it is a site (T-0140).
    fn sink(&mut self, e: ExprId, value: &Value, why: Refusal) {
        let Some(regions) = &self.regions else {
            if self.homes.as_ref().is_some_and(|h| h.left.is_some()) && !self.is_copy(e) {
                self.homes_leave(&value.all_owned(), self.body.expr(e).span);
            }
            return;
        };
        if self.is_copy(e) {
            if let Some(&site) = regions.by_call.get(&e) {
                regions_seen(&mut self.regions, site);
                self.refuse(&[site], why, self.body.expr(e).span);
            }
            return;
        }
        let owned = value.all_owned();
        self.refuse(&owned, why, self.body.expr(e).span);
    }

    /// Regions lost where the walk gives up on a value.
    fn lost(&mut self, owned: &[usize], what: &'static str, at: Span) {
        self.refuse(owned, Refusal::Unfollowed(what), at);
    }

    fn refuse(&mut self, owned: &[usize], why: Refusal, at: Span) {
        let Some(regions) = &mut self.regions else { return };
        for site in owned {
            if let Some(slot @ None) = regions.refused.get_mut(*site) {
                *slot = Some(RegionRefusal { why: why.clone(), at });
            }
        }
    }

    /// A call's result: in its region when the call is a proposed site. A site that can
    /// run more than once while its region lives is refused (T-0117's loop rule): that is
    /// one inside a loop its region's block encloses, such as a `while` condition.
    fn region_site(&mut self, call: ExprId, mut value: Value) -> Value {
        let Some(regions) = &self.regions else { return value };
        let Some(&site) = regions.by_call.get(&call) else { return value };
        regions_seen(&mut self.regions, site);
        let regions = self.regions.as_ref().unwrap();
        // A home is the caller's: no block of this body releases it, and a value built on
        // every pass into it is kept by the container it is given to.
        if regions.home_input.get(site).copied().flatten().is_some() {
            value.owned.push(site);
            return value;
        }
        // An owner arena is reset when its container is cleared, which frees what each
        // pass made whether or not the container kept it.
        if regions.arena_of.get(site).copied().flatten().is_some() {
            value.owned.push(site);
            return value;
        }
        let block = regions.sites[site].1;
        let span = self.body.expr(call).span;
        match regions.active.get(&block).copied() {
            None => self.refuse(&[site], Refusal::Unfollowed("outside its region's block"), span),
            Some(frame) => {
                if self.loops.last().is_some_and(|l| frame < l.scope_depth)
                    && !self.kept_each_pass(call)
                    && !self.grown_each_pass(call, frame)
                    && !crate::placement::returned_at_once(self.body, self.res, call)
                    && !crate::placement::error_returned_at_once(
                        self.body, self.table, self.res, call,
                    )
                {
                    self.refuse(&[site], Refusal::EveryPass, span);
                }
            }
        }
        value.owned.push(site);
        value
    }

    /// `target = value`: a region may go only into a place rooted at a local declared
    /// inside its block, reached without a pointer, a reference or an index. Anything else
    /// — a field of `self` or of a parameter, an element, a static — outlives the block.
    fn region_assign(&mut self, target: ExprId, op: hir::AssignOp, value: &Value, span: Span) {
        if self.regions.is_none() {
            return;
        }
        let owned = value.all_owned();
        let whole = op == hir::AssignOp::Assign
            && matches!(self.body.expr(target).kind, hir::ExprKind::Local(_));
        let root = self.local_root(target);
        if owned.is_empty() {
            // The old value, and whatever region it was in, is gone.
            if let (true, Some(local)) = (whole, root) {
                if let Some(v) = self.state.get_mut(&local) {
                    v.owned.clear();
                }
            }
            return;
        }
        if op != hir::AssignOp::Assign {
            self.lost(&owned, "used by an operator", span);
            return;
        }
        let regions = self.regions.as_ref().unwrap();
        let declared = root.and_then(|l| regions.frames.get(&l).copied());
        // A constructor building a field of the value it makes (round 3): what is in the
        // result placement may go there, since the value lives where it does. `self`
        // then holds it, so moving the field out later is followed like any other value.
        let into_self = root.is_none()
            && matches!(self.body.owner, BodyOwner::Ctor { .. } | BodyOwner::Copy(_))
            && crate::placement::self_field(self.body, target);
        let refused: Vec<usize> = owned
            .iter()
            .copied()
            .filter(|site| {
                // A value in an owner arena may go only into its container: assigned
                // anywhere, it could outlive the next reset (T-0120).
                if regions.arena_of.get(*site).copied().flatten().is_some() {
                    return true;
                }
                if into_self && regions.results[*site] {
                    return false;
                }
                let block = regions.sites[*site].1;
                match (declared, regions.active.get(&block)) {
                    (Some(at), Some(frame)) => at < *frame,
                    _ => true,
                }
            })
            .collect();
        self.refuse(&refused, Refusal::Stored(target), span);
        let root = if into_self { self.self_local() } else { root };
        if let Some(local) = root {
            let v = self.state.entry(local).or_default();
            if whole {
                v.owned.clear();
            }
            for site in owned {
                if !v.owned.contains(&site) {
                    v.owned.push(site);
                }
            }
        }
    }

    /// The body's `self`, if it has one.
    /// The inputs a place is under (D-0097): a parameter or `self` it is a path of, through
    /// fields, elements and references, a static, or what a local reference views.
    fn input_roots(&self, e: ExprId) -> Vec<LocalId> {
        match self.body.expr(e).kind {
            hir::ExprKind::Local(l) if self.body.params.contains(&l) => vec![l],
            hir::ExprKind::Local(l) => match self.state.get(&l) {
                Some(v) if matches!(self.body.local(l).ty, Ty::Ref { .. } | Ty::Ptr { .. }) => {
                    let mut roots: Vec<LocalId> = Vec::new();
                    for o in v.views.iter().chain(&v.places) {
                        let t = o.target.local;
                        let input = self.body.params.contains(&t) || static_of(t).is_some();
                        if input && !roots.contains(&t) {
                            roots.push(t);
                        }
                    }
                    roots
                }
                _ => Vec::new(),
            },
            hir::ExprKind::Static(sym) => vec![super::static_local(sym)],
            hir::ExprKind::Field { base, .. }
            | hir::ExprKind::TupleIndex { base, .. }
            | hir::ExprKind::Index { base, .. }
            | hir::ExprKind::Deref(base)
            | hir::ExprKind::Ref { place: base, .. } => self.input_roots(base),
            _ => Vec::new(),
        }
    }

    /// The homes of what is under a place: the input it is under, as a source, and what was
    /// stored into a local container it is a path of.
    fn homes_under(&mut self, e: ExprId) -> Vec<usize> {
        let mut out = Vec::new();
        let inner = match self.body.expr(e).kind {
            hir::ExprKind::Ref { place, .. } => place,
            _ => e,
        };
        for root in self.input_roots(inner) {
            let Some(h) = &mut self.homes else { break };
            if h.dests.contains(&root) {
                let s = h.source(root);
                if !out.contains(&s) {
                    out.push(s);
                }
            } else if let Some(v) = self.state.get(&root) {
                // A by-value parameter's value, in its own home.
                for s in &v.owned {
                    if !out.contains(s) {
                        out.push(*s);
                    }
                }
            }
        }
        if let Some(local) = self.local_root(inner) {
            if let Some(v) = self.state.get(&local) {
                for s in &v.owned {
                    if !out.contains(s) {
                        out.push(*s);
                    }
                }
            }
        }
        out
    }

    /// What argument `e`, of value `value`, hands a callee (D-0097): a reference argument the
    /// homes of what it refers to, any other the homes of its own memory.
    fn homes_carried(&mut self, e: ExprId, value: &Value) -> Vec<usize> {
        if matches!(self.body.ty(e), Ty::Ref { .. } | Ty::Ptr { .. } | Ty::Slice { .. }) {
            self.homes_under(e)
        } else {
            self.passed(e, value.clone()).all_owned()
        }
    }

    /// Memory in `owned`'s homes, handed to the place `dest` (D-0097): a send to each input
    /// it is under, or else held by the local container it is a path of.
    fn homes_give(&mut self, owned: &[usize], dest: ExprId, span: Span) {
        if owned.is_empty() || self.homes.is_none() {
            return;
        }
        let inner = match self.body.expr(dest).kind {
            hir::ExprKind::Ref { place, .. } => place,
            _ => dest,
        };
        let roots = self.input_roots(inner);
        let homes = self.homes.as_mut().unwrap();
        let mut given = false;
        // Under an input it cannot be sent to, a `&` whose value a lock or an `Rc` lets change.
        let mut lost = false;
        // Put in a value this body was given, which holds it as one of its own would.
        let mut holder = None;
        for root in roots {
            if homes.dests.contains(&root) || static_of(root).is_some() {
                for s in owned {
                    homes.sent.push((*s, root, span));
                }
                given = true;
                lost |= static_of(root).is_some();
            } else if super::points(&self.body.local(root).ty)
                || self.body.local(root).name == "self"
            {
                // What a constructor puts in a field is in the value it makes.
                match self.body.owner {
                    BodyOwner::Ctor { .. } | BodyOwner::Copy(_) => given = true,
                    _ => lost = true,
                }
            } else {
                holder = Some(root);
            }
        }
        if lost || self.under_shared(inner) {
            lost = true;
            self.homes_leave(owned, span);
        }
        if given {
            return;
        }
        let to = holder.or_else(|| self.local_root(inner));
        if to.is_none() && !lost {
            self.homes_give_viewed(owned, inner, span);
        }
        if let Some(local) = to {
            let v = self.state.entry(local).or_default();
            for s in owned {
                if !v.owned.contains(s) {
                    v.owned.push(*s);
                }
            }
        }
    }

    /// Whether the path `e` goes through a handle several may hold, `x.shared.list`: what is
    /// put there lives as long as the last of them, whatever `x` is.
    fn under_shared(&self, e: ExprId) -> bool {
        let mut at = e;
        while let hir::ExprKind::Field { base, .. }
        | hir::ExprKind::TupleIndex { base, .. }
        | hir::ExprKind::Index { base, .. }
        | hir::ExprKind::Deref(base)
        | hir::ExprKind::Ref { place: base, .. } = self.body.expr(at).kind
        {
            at = base;
            if crate::placement::is_shared_handle(self.res, self.body.ty(at)) {
                return true;
            }
        }
        // `if let &mut x = h.shared`: what `x` is into is `h`, by way of its handle.
        let hir::ExprKind::Local(l) = self.body.expr(at).kind else { return false };
        let ty = &self.body.local(l).ty;
        if !matches!(ty, Ty::Ref { .. }) {
            return false;
        }
        let Some(v) = self.state.get(&l) else { return false };
        v.views.iter().chain(&v.places).any(|o| {
            let root = self.canonical(o.clone()).target.local;
            root != l && static_of(root).is_none() && {
                // The hidden handle an `if let` holds is one itself.
                let from = super::local_ty(self.body, self.table, root);
                crate::rc_writes::behind_handle(
                    self.table,
                    self.res,
                    from.peeled_refs(),
                    ty.peeled_refs(),
                )
            }
        })
    }

    /// Memory in `owned`'s homes, handed to a place `dest` that no input and no local's own path
    /// is: the locals a reference in it points into hold it, `for &mut x in xs { x.push(p) }`, and
    /// it has left where the walk does not know them, or where one is a handle's value.
    fn homes_give_viewed(&mut self, owned: &[usize], dest: ExprId, span: Span) {
        if self.homes.as_ref().is_none_or(|h| h.left.is_none()) {
            return;
        }
        let mut at = dest;
        let mut held_by = Vec::new();
        let known = loop {
            match self.body.expr(at).kind {
                hir::ExprKind::Field { base, .. }
                | hir::ExprKind::TupleIndex { base, .. }
                | hir::ExprKind::Index { base, .. }
                | hir::ExprKind::Deref(base)
                | hir::ExprKind::Ref { place: base, .. } => at = base,
                hir::ExprKind::Local(l) => {
                    let Some(v) = self.state.get(&l) else { break false };
                    // A guard is a value, and what is put through it goes to what it guards.
                    if !super::points(&self.body.local(l).ty) && v.views.is_empty() && !v.unknown {
                        held_by.push(l);
                        break true;
                    }
                    for o in v.views.iter().chain(&v.places) {
                        held_by.push(self.canonical(o.clone()).target.local);
                    }
                    break !v.unknown && !held_by.is_empty();
                }
                // `self.storage().push(v)`: into what the reference the call returned is into.
                // It is into no `Rc`, whose value no function may return a reference to.
                hir::ExprKind::Call { .. } => {
                    let into = self.homes.as_ref().and_then(|h| h.returned_into.get(&at));
                    let Some(into) = into else { break false };
                    held_by.extend(into.iter().copied());
                    // `held.get_mut()` of a lock's guard: into what the guard is of.
                    for l in into {
                        let guards = static_of(*l).is_none()
                            && !self.body.params.contains(l)
                            && !super::points(&self.body.local(*l).ty);
                        if let (true, Some(v)) = (guards, self.state.get(l)) {
                            for o in v.views.iter().chain(&v.places) {
                                held_by.push(self.canonical(o.clone()).target.local);
                            }
                        }
                    }
                    break !held_by.is_empty();
                }
                _ => break false,
            }
        };
        // An input a signature may name is one the body's own must, as a place in it is.
        let said = |l: &LocalId, s: &usize| {
            let (Some(sig), Some(homes)) =
                (body_signature(self.body, self.table, self.res), self.homes.as_ref())
            else {
                return false;
            };
            let name = |l: LocalId| self.body.local(l).name.as_str();
            homes.dests.contains(l)
                && sig.sig.sends.iter().any(|t| {
                    t.to.root.name == name(*l) && t.what.root.name == name(homes.sources[*s])
                })
        };
        // What a static holds, or an `Rc` through the handle an `if let` keeps, outlives the body.
        let outlives = |l: &LocalId| {
            static_of(*l).is_some()
                || crate::placement::is_shared_handle(self.res, &self.body.local(*l).ty)
        };
        if !known || held_by.iter().any(outlives) {
            self.homes_leave(owned, span);
            return;
        }
        for l in held_by.iter().filter(|l| self.body.params.contains(l)) {
            let unsaid: Vec<usize> = owned
                .iter()
                .copied()
                .filter(|s| self.homes.as_ref().is_some_and(|h| h.sources[*s] != *l) && !said(l, s))
                .collect();
            if !unsaid.is_empty() {
                self.homes_leave(&unsaid, span);
                return;
            }
        }
        held_by.retain(|l| !self.body.params.contains(l));
        for local in held_by {
            let v = self.state.entry(local).or_default();
            for s in owned {
                if !v.owned.contains(s) {
                    v.owned.push(*s);
                }
            }
        }
    }

    /// What a call does with its inputs' homes (D-0097), in the homes walk: what it sends
    /// from one argument to another, and which homes its result is in, kept for
    /// [`Self::call`] to add to the result.
    fn homes_call(
        &mut self,
        callee: &Callee,
        args: &[ExprId],
        values: &[Value],
        expression: ExprId,
    ) {
        let span = self.body.expr(expression).span;
        let recv = match callee {
            Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => Some(*recv),
            _ => None,
        };
        let mut result: Vec<usize> = Vec::new();
        // A constructor's value is built from what it is given by value, as a struct
        // literal's is from its fields.
        if matches!(callee, Callee::Ctor { .. })
            || crate::placement::boxes_argument(self.res, callee)
        {
            for (a, v) in args.iter().zip(values) {
                if !matches!(self.body.ty(*a), Ty::Ref { .. } | Ty::Ptr { .. } | Ty::Slice { .. }) {
                    result.extend(self.passed(*a, v.clone()).all_owned());
                }
            }
        }
        let signature = self.signature_at(callee, args, expression);
        if let Some(signature) = &signature {
            let scope = signature.scope(self.table, self.res);
            let carried_by = |cx: &mut Self, root: dz_check::ties::Root| -> Vec<usize> {
                match root {
                    dz_check::ties::Root::Param(i) => match (args.get(i), values.get(i)) {
                        (Some(a), Some(v)) => cx.homes_carried(*a, v),
                        _ => Vec::new(),
                    },
                    dz_check::ties::Root::SelfValue => match recv {
                        Some(r) => cx.homes_under(r),
                        None => Vec::new(),
                    },
                    // A static's memory is the heap's, which outlives every home.
                    dz_check::ties::Root::Static(_) => Vec::new(),
                }
            };
            for send in &signature.sig.sends {
                let (Ok(what), Ok(to)) = (
                    dz_check::ties::resolve(&scope, &send.what),
                    dz_check::ties::resolve(&scope, &send.to),
                ) else {
                    continue;
                };
                let owned = carried_by(self, what.root);
                match to.root {
                    dz_check::ties::Root::Param(j) => {
                        if let Some(a) = args.get(j) {
                            self.homes_give(&owned, *a, span);
                        }
                    }
                    dz_check::ties::Root::SelfValue => {
                        if let Some(r) = recv {
                            self.homes_give(&owned, r, span);
                        }
                    }
                    dz_check::ties::Root::Static(sym) => {
                        if let Some(h) = &mut self.homes {
                            for s in &owned {
                                h.sent.push((*s, super::static_local(sym), span));
                            }
                            if let Some(left) = &mut h.left {
                                left.extend(owned.iter().map(|s| (*s, span)));
                            }
                        }
                    }
                }
            }
            for path in &signature.sig.ret_home {
                if let Ok(tie) = dz_check::ties::resolve(&scope, path) {
                    result.extend(carried_by(self, tie.root));
                }
            }
        }
        result.sort_unstable();
        result.dedup();
        self.homes_result = result;
    }

    /// What a call's clauses do with the regions of what it is lent (D-0097, T-0200 stage 4).
    /// A callee may build into the home of a container its `sends` hands something to, so
    /// that container is marked [`Regions::built_into`]. What a `sends` hands on from a lent
    /// container goes with that container's regions: into a local container, which must die
    /// within them ([`Self::region_store`]), or under an input or a static, which outlives
    /// them all, so they are refused. A result its callee says is `in x@home` is in the
    /// regions of what `x` is.
    fn region_clauses(
        &mut self,
        callee: &Callee,
        recv_value: Option<&Value>,
        args: &[ExprId],
        values: &[Value],
        expression: ExprId,
    ) {
        let Some(signature) = self.signature_at(callee, args, expression) else {
            return;
        };
        let unfollowed = Value { unknown: true, ..Value::default() };
        let recv = match callee {
            Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => Some(*recv),
            _ => None,
        };
        let sig = &signature.sig;
        // A function of the program's own may build into the home of any container it is
        // lent `&mut`, with nothing in its signature to say so: a value it makes is not
        // sent from an input. `std`'s methods only move what they are given.
        let program_callee = match callee {
            Callee::Fn { sym, .. } => self.res.symbol(*sym).module != self.res.prelude,
            Callee::Method { owner, .. }
            | Callee::BaseMethod { owner, .. }
            | Callee::Assoc { owner, .. }
            | Callee::Ctor { owner, .. } => self.res.symbol(*owner).module != self.res.prelude,
            // Any implementation may be the program's, whatever module declares the trait.
            Callee::TraitFn { .. } | Callee::Value(_) => true,
        };
        if program_callee {
            // Lent `&mut` directly, or through a local `&mut` reference to it.
            // What owns no memory, a counter or a random number's state, has no home to
            // build in.
            let builds =
                |cx: &Self, e: ExprId| crate::storing::owns(cx.table, cx.body.ty(e).peeled_refs());
            let mut containers: Vec<LocalId> = Vec::new();
            for (a, v) in args.iter().zip(values) {
                if matches!(self.body.ty(*a), Ty::Ref { mutable: true, .. }) && builds(self, *a) {
                    containers.extend(self.containers_of(*a, v));
                }
            }
            if let (Some(r), Some(true)) = (recv.filter(|r| builds(self, *r)), sig.takes_self) {
                containers.extend(self.containers_of(r, recv_value.unwrap_or(&unfollowed)));
            }
            if let Some(r) = &mut self.regions {
                r.built_into.extend(containers);
            }
        }
        // A clause path's root, as the expression the call gives it.
        let arg_of = |name: &str| -> Option<ExprId> {
            if name == "self" {
                return recv;
            }
            let i = sig.params.iter().position(|p| p.name == name)?;
            args.get(i).copied()
        };
        let value_of = |e: ExprId| -> &Value {
            if Some(e) == recv {
                return recv_value.unwrap_or(&unfollowed);
            }
            args.iter().position(|a| *a == e).and_then(|i| values.get(i)).unwrap_or(&unfollowed)
        };
        // A method of `std`'s container keeps its array: what leaves is an element.
        let own_array = |e: ExprId| -> Option<Ty> {
            let method = matches!(callee, Callee::Method { .. } | Callee::BaseMethod { .. });
            (method && !program_callee).then(|| self.body.ty(e).peeled_refs().clone())
        };
        let mut result = Vec::new();
        // A constructor's argument it makes a field of the value (T-0671), as `in a@home`. A
        // copy carries none of the regions of what it copies, only its own site's
        // ([`Self::passed`]), which is the one the value now holds (T-0727).
        for (i, v) in values.iter().enumerate() {
            if self.ctor_keeps(callee, i) {
                let kept = self.passed(args[i], v.clone());
                result.extend(kept.all_owned());
            }
        }
        // What a constructor of the program's own takes out of a place it is lent `&mut` is in
        // the value it makes, and no clause says it: its `self` is no input (D-0097).
        if program_callee && matches!(callee, Callee::Ctor { .. }) {
            let out = self.body.ty(expression);
            if crate::storing::owns(self.table, out) {
                for (a, v) in args.iter().zip(values) {
                    if matches!(self.body.ty(*a), Ty::Ref { mutable: true, .. }) {
                        result.extend(self.regions_held(*a, v, None, Some(out)));
                    }
                }
            }
        }
        for path in &sig.ret_home {
            let Some(a) = arg_of(&path.root.name) else { continue };
            let i = args.iter().position(|x| *x == a);
            let by_value =
                !matches!(self.body.ty(a), Ty::Ref { .. } | Ty::Ptr { .. } | Ty::Slice { .. })
                    && Some(a) != recv;
            if by_value {
                if let Some(v) = i.and_then(|i| values.get(i)) {
                    result.extend(v.all_owned());
                }
            } else {
                let out = self.body.ty(expression);
                result.extend(self.regions_held(a, value_of(a), own_array(a).as_ref(), Some(out)));
            }
        }
        for send in &sig.sends {
            let (Some(what), Some(to)) = (arg_of(&send.what.root.name), arg_of(&send.to.root.name))
            else {
                // A send to a static: whatever it carries outlives every region.
                if let Some(what) = arg_of(&send.what.root.name) {
                    let by_ref = matches!(self.body.ty(what), Ty::Ref { .. } | Ty::Ptr { .. })
                        || Some(what) == recv;
                    if by_ref {
                        let array = own_array(what);
                        let owned = self.regions_held(what, value_of(what), array.as_ref(), None);
                        let span = self.body.expr(expression).span;
                        self.refuse(&owned, Refusal::Passed(expression), span);
                    }
                }
                continue;
            };
            let to_place = match self.body.expr(to).kind {
                hir::ExprKind::Ref { place, .. } => place,
                _ => to,
            };
            // A by-value argument is followed where it is passed; what a lent container
            // holds is followed here.
            let by_ref =
                matches!(self.body.ty(what), Ty::Ref { .. } | Ty::Ptr { .. }) || Some(what) == recv;
            if !by_ref {
                continue;
            }
            let owned = self.regions_held(what, value_of(what), own_array(what).as_ref(), None);
            if owned.is_empty() {
                continue;
            }
            match self.local_root(to_place) {
                Some(container) => self.region_keep(container, owned, expression),
                None => {
                    let span = self.body.expr(expression).span;
                    self.refuse(&owned, Refusal::Passed(expression), span);
                }
            }
        }
        // What a place the callee is lent holds, and may leave in the call for somewhere no
        // clause names (T-0997).
        let lent = recv.map(|r| (r, None)).into_iter();
        for (e, input) in lent.chain(args.iter().enumerate().map(|(i, a)| (*a, Some(i)))) {
            let by_ref = input.is_none() || matches!(self.body.ty(e), Ty::Ref { .. });
            if by_ref && self.leaves_in_call(callee, args, input) {
                let owned = self.regions_held(e, value_of(e), None, None);
                let span = self.body.expr(expression).span;
                self.refuse(&owned, Refusal::Passed(expression), span);
            }
        }
        if let Some(r) = &mut self.regions {
            r.result = result;
        }
    }

    /// The regions of what may leave a place by a call's clause: `e`, of value `value`, is the
    /// argument or receiver the clause names. A local's own regions hold everything in it, but
    /// for a container made empty here ([`Regions::empty`]), whose array alone is there: its
    /// elements are in what was stored into it, or, where a callee may have built into it
    /// ([`Regions::built_into`]), there too. The array leaves only within a value that may hold
    /// the container, `take(&mut xs)`, and never by a method of the container itself: `array` is
    /// the type of such a method's receiver or argument, and `out` that of the call's result.
    fn regions_held(
        &self,
        e: ExprId,
        value: &Value,
        array: Option<&Ty>,
        out: Option<&Ty>,
    ) -> Vec<usize> {
        let Some(regions) = &self.regions else { return Vec::new() };
        let mut held = Vec::new();
        for container in self.containers_of(e, value) {
            let Some(v) = self.state.get(&container) else { continue };
            let built = regions.built_into.contains(&container);
            for s in v.all_owned() {
                let made = self.body.exprs.get(regions.sites[s].0 .0 as usize).map(|c| &c.ty);
                let leaves = built
                    || regions.stored.contains(&(container, s))
                    || !regions.empty.contains(&s)
                    || made.is_none_or(|made| {
                        array != Some(made) && out.is_none_or(|o| may_hold(self.table, o, made))
                    });
                if leaves && !held.contains(&s) {
                    held.push(s);
                }
            }
        }
        held
    }

    /// The locals a call's argument or receiver `e`, of value `value`, is in or refers into: the
    /// local it is a path of, and every one it views, through a `&mut` in a local, a pattern's
    /// `&mut e`, a method's `&mut` result. A clause read at the call is about those, as much as
    /// about a container lent directly (T-0202, T-0784). One the walk lost track of may refer
    /// into any.
    fn containers_of(&self, e: ExprId, value: &Value) -> Vec<LocalId> {
        let place = match self.body.expr(e).kind {
            hir::ExprKind::Ref { place, .. } => place,
            _ => e,
        };
        let mut out: Vec<LocalId> = self.local_root(place).into_iter().collect();
        if value.unknown {
            out.extend(self.state.keys().filter(|l| !out.contains(l)).collect::<Vec<_>>());
            return out;
        }
        for o in value.origins() {
            let t = o.target.local;
            if static_of(t).is_none() && !out.contains(&t) {
                out.push(t);
            }
        }
        out
    }

    /// The inputs a call's receiver is under, when the callee's `sends` hands its argument
    /// `arg` to its receiver (D-0097): where a value in one of their homes belongs. For a
    /// function, the inputs under the argument given for the parameter its `sends` hands
    /// `arg` to, as `replace(x, v)`'s `sends v to x` (T-0566).
    fn home_sent_roots(&self, callee: &Callee, args: &[ExprId], arg: usize) -> Vec<LocalId> {
        if let Callee::Fn { sym, .. } = callee {
            let Some(ItemSig::Fn(sig)) = self.table.get(*sym) else { return Vec::new() };
            let Some(param) = sig.params.get(arg).map(|p| p.name.as_str()) else {
                return Vec::new();
            };
            let to = sig.sends.iter().find(|s| {
                s.what.root.name == param && s.what.steps.is_empty() && s.to.steps.is_empty()
            });
            let j = to.and_then(|to| sig.params.iter().position(|p| p.name == to.to.root.name));
            return match j.and_then(|j| args.get(j)) {
                Some(given) => self.input_roots(*given),
                None => Vec::new(),
            };
        }
        let (Callee::Method { recv, owner, name, .. }
        | Callee::BaseMethod { recv, owner, name, .. }) = callee
        else {
            return Vec::new();
        };
        let sends =
            self.table.methods_sig(*owner).and_then(|s| s.methods.get(name)).is_some_and(|sig| {
                let param = sig.params.get(arg).map(|p| p.name.as_str());
                sig.sends.iter().any(|s| {
                    Some(s.what.root.name.as_str()) == param
                        && s.what.steps.is_empty()
                        && s.to.root.name == "self"
                })
            });
        if !sends {
            return Vec::new();
        }
        self.input_roots(*recv)
    }

    /// `value` less the home sites of `roots`: what goes into its own home is not refused.
    fn without_home(&self, roots: &[LocalId], value: &Value) -> Value {
        let Some(regions) = &self.regions else { return value.clone() };
        let mut kept = value.clone();
        kept.owned.retain(|s| match regions.home_input.get(*s).copied().flatten() {
            Some(input) => !roots.contains(&input),
            None => true,
        });
        kept
    }

    /// The body's module, in a walk that relies on `Staying`.
    fn walk_module(&self) -> Option<ModuleId> {
        self.regions
            .as_ref()
            .and_then(|r| r.module)
            .or_else(|| self.homes.as_ref().and_then(|h| h.module))
    }

    /// `target = value` in the homes walk (D-0097): what `value`'s memory is in goes under
    /// whatever input `target` is a path of, or into the local it is a path of.
    fn homes_assign(&mut self, target: ExprId, op: hir::AssignOp, value: &Value, span: Span) {
        if self.homes.is_none() {
            return;
        }
        let owned = value.all_owned();
        if !self.input_roots(target).is_empty() {
            self.homes_give(&owned, target, span);
            return;
        }
        let whole = op == hir::AssignOp::Assign
            && matches!(self.body.expr(target).kind, hir::ExprKind::Local(_));
        if let Some(local) = self.local_root(target) {
            let v = self.state.entry(local).or_default();
            if whole {
                v.owned = owned;
            } else {
                for s in owned {
                    if !v.owned.contains(&s) {
                        v.owned.push(s);
                    }
                }
            }
        }
    }

    fn self_local(&self) -> Option<LocalId> {
        self.body.params.iter().copied().find(|p| self.body.local(*p).name == "self")
    }

    /// What a view struct's constructor keeps in a field of `self` from its parameters,
    /// recorded for the report to hold to their `into @t` (spec §6.7, D-0155). The field is
    /// the one under `self` the target is in: `m_list` for `m_list = list`.
    fn kept_in_field(&mut self, target: ExprId, value: &Value, span: Span) {
        let BodyOwner::Ctor { owner, .. } = self.body.owner else { return };
        if !self.table.is_view_struct(owner) || !crate::placement::self_field(self.body, target) {
            return;
        }
        let mut e = target;
        let mut field = None;
        while let hir::ExprKind::Field { base, index } = self.body.expr(e).kind {
            field = match self.body.ty(base).peeled() {
                Ty::Named { sym, .. } => self
                    .table
                    .struct_sig(*sym)
                    .and_then(|s| s.fields.get(index))
                    .map(|f| f.name.clone()),
                _ => None,
            };
            e = base;
        }
        let Some(field) = field else { return };
        let Some(me) = self.self_local() else { return };
        let inputs: Vec<LocalId> = self.body.params.iter().copied().filter(|p| *p != me).collect();
        for origin in &value.views {
            let Some(param) = inputs.iter().position(|l| *l == origin.target.local) else {
                continue;
            };
            let owned = origin.broad
                || origin.payload.is_some()
                || origin.target.steps.iter().any(|s| !matches!(s, Step::Field(_)));
            let kept = Kept { span, param, field: field.clone(), owned };
            if !self.result.kept.contains(&kept) {
                self.result.kept.push(kept);
            }
        }
    }

    /// The local a place is a field path of, by value all the way: none through a
    /// reference, a pointer or an index, and none for `self`, a parameter or a static.
    fn local_root(&self, e: ExprId) -> Option<LocalId> {
        match self.body.expr(e).kind {
            hir::ExprKind::Local(local) => {
                let l = self.body.local(local);
                let own = l.name != "self"
                    && !self.body.params.contains(&local)
                    && !matches!(l.ty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. });
                own.then_some(local)
            }
            hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. } => {
                if matches!(self.body.ty(base), Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. })
                {
                    return None;
                }
                self.local_root(base)
            }
            _ => None,
        }
    }

    /// `block`'s region is released: anything outside it still holding the region — a
    /// local of an enclosing block, a value being evaluated, the block's own value — would
    /// be used or dropped after its memory is gone.
    /// The region of `block` ends: refuse every site of it that a binding from outside the
    /// block, one of the first `held` values being evaluated, or `value`, still owns.
    fn region_end(&mut self, block: BlockId, frame: usize, value: Option<&Value>, held: usize) {
        let Some(regions) = &self.regions else { return };
        // A result placement is the caller's, and outlives every block of the body.
        let mine: Vec<usize> = (0..regions.sites.len())
            .filter(|s| regions.sites[*s].1 == block && !regions.results[*s] && !regions.params[*s])
            .collect();
        let mut found = Vec::new();
        let mut take = |v: &Value| {
            for site in v.all_owned() {
                if mine.contains(&site) && !found.contains(&site) {
                    found.push(site);
                }
            }
        };
        for (local, v) in &self.state {
            // A binding made inside the block dies with it.
            if regions.frames.get(local).is_some_and(|f| *f >= frame) {
                continue;
            }
            take(v);
        }
        for v in self.held.iter().take(held) {
            take(v);
        }
        if let Some(v) = value {
            take(v);
        }
        let span = self.body.block(block).span;
        self.refuse(&found, Refusal::Outlives(block), span);
    }

    /// Whether `subject` is a method call made, through any chain of methods, on a value no
    /// place holds that owns memory: `format!(…).split_whitespace()`. What it hands out is in
    /// that temporary, which lives until the statement ends (spec §6.5).
    fn over_temporary(&self, subject: ExprId) -> bool {
        // Down the receivers, through the `&` and `*` a method call takes, to the first value
        // that is not a method call's result.
        let mut e = subject;
        let mut called = false;
        for _ in 0..16 {
            let node = self.body.expr(e);
            match &node.kind {
                hir::ExprKind::Call { callee: Callee::Method { recv, .. }, .. } => {
                    called = true;
                    e = *recv;
                }
                hir::ExprKind::Ref { place: inner, .. } | hir::ExprKind::Deref(inner) => e = *inner,
                hir::ExprKind::Call { .. }
                | hir::ExprKind::Intrinsic { .. }
                | hir::ExprKind::Formatted { .. } => {
                    return called && self.table.needs_drop(node.ty.peeled_refs());
                }
                _ => return false,
            }
        }
        false
    }

    /// Whether every root of a call's `in` that did not bind is an input holding nothing that
    /// dies, a literal say, and at least one root did bind: the result is then in those.
    fn static_roots_only_unbound(
        &self,
        signature: &Signature,
        scope: &super::Scope,
        recv: Option<&Value>,
        args: &[Value],
    ) -> bool {
        let quiet = |v: Option<&Value>| {
            v.is_some_and(|v| v.exact && !v.unknown && v.held_views().is_empty())
        };
        let bound = |v: Option<&Value>| {
            v.is_some_and(|v| !v.unknown && !(v.places.is_empty() && v.views.is_empty()))
        };
        let mut any_bound = false;
        for root in result_roots(signature, scope) {
            let input = match root {
                dz_check::ties::Root::SelfValue => recv,
                dz_check::ties::Root::Param(i) => args.get(i),
                dz_check::ties::Root::Static(_) => continue,
            };
            if bound(input) {
                any_bound = true;
            } else if !quiet(input) {
                return false;
            }
        }
        any_bound
    }

    /// Whether a call's result, with no `in`, can only be in inputs that hold no view of
    /// anything that dies: each view input it may be in is exact, a literal or a `const`.
    fn static_inputs(&self, signature: &Signature, recv: Option<&Value>, args: &[Value]) -> bool {
        // Every view input, not only those an `in` names: stricter, and the same answer
        // for the calls this is for.
        let quiet = |v: &Value| v.exact && !v.unknown && v.held_views().is_empty();
        let mut any = false;
        if signature.sig.takes_self.is_some() {
            match recv {
                Some(v) if quiet(v) => any = true,
                _ => return false,
            }
        }
        for (i, param) in signature.sig.params.iter().enumerate() {
            if dz_check::ties::view_input(self.table, &param.ty) {
                match args.get(i) {
                    Some(v) if quiet(v) => any = true,
                    _ => return false,
                }
            }
        }
        any
    }

    /// A give-up in safe code: outside `unsafe`, and not at a call to C or C++, which §1.1
    /// leaves to the code that vouches for it. Safe code the walk cannot follow is refused,
    /// since it may read freed memory (spec §6.7, T-0275).
    fn refusable(&mut self, span: Span, reason: &'static str) {
        if self.unsafe_depth == 0 && !self.foreign {
            let item = Incomplete { span, reason };
            if !self.result.unfollowed.contains(&item) {
                self.result.unfollowed.push(item);
            }
        }
    }

    fn unchecked(&mut self, span: Span, reason: &'static str) {
        self.guards_meet(None, KillKind::Call);
        self.refusable(span, reason);
        let item = Incomplete { span, reason };
        if !self.result.unchecked.contains(&item) {
            self.result.unchecked.push(item);
        }
    }

    fn incomplete(&mut self, span: Span, reason: &'static str) {
        self.guards_meet(None, KillKind::Call);
        self.refusable(span, reason);
        let item = Incomplete { span, reason };
        if !self.result.incomplete.contains(&item) {
            self.result.incomplete.push(item);
        }
    }

    fn read(&mut self, value: &Value, span: Span) {
        if self.reported.contains(&span) {
            return;
        }
        if let Some(origin) = value.origins().into_iter().find(|o| o.dead.is_some()) {
            // `observe(&c.r)` reads `c` first; the argument around it is the same mistake.
            let killed = origin.dead.as_ref().unwrap();
            // Nor is a second use of what one kill ended: `t` read twice after the push that
            // freed its text is one mistake, reported at its first use, as Rust reports a
            // borrow once; a loop's element and the loop's next pass are one too (T-0396). A
            // drop that reads it is reported apart: there the mistake does something.
            if self.result.invalid_uses.iter().any(|u| {
                &u.killed == killed
                    && (u.span.start >= span.start && u.span.end <= span.end
                        || u.tie == origin.tie && !u.by_drop && !self.dropping)
            }) {
                return;
            }
            self.result.invalid_uses.push(InvalidUse {
                span,
                tie: origin.tie.clone(),
                next_pass: false,
                by_drop: false,
                unsaid: origin.unsaid.map(|i| self.unsaid[i as usize].clone()),
                killed: origin.dead.clone().unwrap(),
            });
            self.reported.insert(span);
        }
    }

    /// `local` is dropped at `span`. When its type has a `drop` and holds views, the drop
    /// may read them, so they are used here although no line shows it: Rust's drop check
    /// (spec §6.7, T-0127). A type with no `drop` of its own, such as an iterator, loses
    /// nothing.
    fn drop_reads(&mut self, local: LocalId, span: Span) {
        let ty = &self.body.local(local).ty;
        if !self.table.needs_drop(ty) || !super::contains_views(ty, self.table) {
            return;
        }
        // A list of views frees only its array: it reads what it holds only through their
        // own drops, and a `&str` has none (T-0313, Rust's `may_dangle`).
        if !drop_reads_views(self.table, ty) {
            return;
        }
        let Some(value) = self.state.get(&local).cloned() else { return };
        let before = self.result.invalid_uses.len();
        self.dropping = true;
        self.read(&value, span);
        self.dropping = false;
        for u in &mut self.result.invalid_uses[before..] {
            u.by_drop = true;
        }
    }

    /// The value a guarded `Box` holds, as views of its `@value`, when `init` is the guard
    /// of a `Box` named by a place: `h.node`, a local, or one through a reference. `None`
    /// for anything else, whose target stays a view of its guard. A place expression is
    /// walked again here, which reads but changes nothing.
    /// The places of the `Rc` a guard is taken on, `init` being its `h.guard()`, when the
    /// handle is a place the walk can name without running anything (a local, a field, a
    /// tuple's part, through references) and it knows where that is. `None` keeps the guard:
    /// a temporary `Rc`, one in an element, a `Weak` or another handle (T-0002).
    fn rc_handle(&mut self, init: ExprId) -> Option<Vec<Place>> {
        let hir::ExprKind::Call { callee: Callee::Method { recv, .. }, .. } =
            &self.body.expr(init).kind
        else {
            return None;
        };
        let recv = *recv;
        let rc = self.res.lookup(self.res.prelude, "Rc");
        if !matches!(self.body.ty(recv).peeled_refs(), Ty::Named { sym, .. } if Some(*sym) == rc) {
            return None;
        }
        fn place(body: &Body, e: ExprId) -> bool {
            match body.expr(e).kind {
                hir::ExprKind::Local(_) => true,
                hir::ExprKind::Field { base, .. }
                | hir::ExprKind::TupleIndex { base, .. }
                | hir::ExprKind::Deref(base) => place(body, base),
                _ => false,
            }
        }
        if !place(self.body, recv) {
            return None;
        }
        let value = self.expr(recv);
        if value.unknown {
            return None;
        }
        let places: Vec<Place> = self
            .targets(recv, &value)
            .into_iter()
            .map(|o| self.canonical(o).target)
            .filter(|p| super::static_of(p.local).is_none())
            .collect();
        (!places.is_empty()).then_some(places)
    }

    /// A kill of `place`, or a loss of track, while guards on `Rc`s are watched: a guard
    /// whose handle the kill may replace, or every one for a loss of track, must stay.
    ///
    /// Only a place at or above the handle's counts, `a.texture` or `a`: what is under it is
    /// in the value, `t.width` of `if let &mut t = a.texture`, or in the handle's own private
    /// fields, and writing there leaves the handle, and its count, where they are. A drop is
    /// not counted: one at a scope's end drops what that scope declared, which holds the
    /// handle only if something moved it there, a kill of its own; one at a `return`,
    /// `break` or `continue` leaves the code that could use the reference (T-0002).
    fn guards_meet(&mut self, place: Option<&Place>, kind: KillKind) {
        if self.guard_watch.is_empty() || kind == KillKind::Drop {
            return;
        }
        let place = place.map(|p| self.canonical(Origin::at(p.clone())).target);
        for w in &self.guard_watch {
            let meets = match &place {
                Some(p) => w.handle.iter().any(|h| p.covers(h)),
                None => true,
            };
            if meets {
                self.guards_kept.insert(w.guard);
            }
        }
    }

    /// [`Self::guards_meet`] for memory a write or a `&mut` reaches: `origins`, or anything
    /// at all when where it is was lost.
    fn guards_meet_origins(&mut self, origins: &[Origin], unknown: bool) {
        if self.guard_watch.is_empty() {
            return;
        }
        if unknown {
            self.guards_meet(None, KillKind::Assign);
        }
        for o in origins {
            self.guards_meet(Some(&o.target), KillKind::Assign);
        }
    }

    fn box_handle(&mut self, init: ExprId) -> Option<Vec<Origin>> {
        let hir::ExprKind::Call { callee: Callee::Method { recv, .. }, .. } =
            &self.body.expr(init).kind
        else {
            return None;
        };
        let recv = *recv;
        let boxed = self.res.lookup(self.res.prelude, "Box");
        if !matches!(self.body.ty(recv).peeled_refs(), Ty::Named { sym, .. } if Some(*sym) == boxed)
        {
            return None;
        }
        fn place(body: &Body, e: ExprId) -> bool {
            match body.expr(e).kind {
                hir::ExprKind::Local(_) => true,
                hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. } => {
                    place(body, base)
                }
                _ => false,
            }
        }
        if !place(self.body, recv) {
            return None;
        }
        let value = self.expr(recv);
        let ptr = Step::Field(super::canonical_field(self.table, boxed?, "m_ptr"));
        let views: Vec<Origin> = self
            .targets(recv, &value)
            .into_iter()
            .map(|o| {
                if o.anywhere() {
                    return o;
                }
                // As `&xs[i]` is: the value, `@value`, kept valid by the allocation, which
                // a write, `null` or a move of the box ends (spec §6.7).
                let origin = Origin {
                    target: o.target.followed_by(&[ptr.clone(), Step::Storage, Step::Elements]),
                    tie: o.target.followed_by(&[ptr.clone(), Step::Storage]),
                    broad: false,
                    payload: None,
                    dead: o.dead,
                    unsaid: None,
                };
                self.canonical(origin)
            })
            .collect();
        (!views.is_empty()).then_some(views)
    }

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

    /// Whether killing `place` can free or move memory, or change a variant: an allocation
    /// behind a tie, or a value that owns one. Killing an `i32` field changes nothing a
    /// view can lose (D-0094 point 1). A place whose type cannot be followed counts as one.
    fn owns_memory(&self, place: &Place) -> bool {
        let mut ty = super::root_ty(self.body, self.table, place.local);
        for step in &place.steps {
            match step {
                // What a tie names is what views point into, whatever type it is kept as: a
                // `String`'s `@text` is two words, which may say where the text is.
                Step::Field(name) if super::is_tied(self.table, &ty, name) => return true,
                // `field_of` looks through references and pointers to the struct.
                Step::Field(name) => match super::part_of(self.table, &ty, name) {
                    Some(t) => ty = t,
                    None => return true,
                },
                Step::Elements | Step::Element(_) | Step::Storage | Step::Part(_) => return true,
            }
        }
        match ty.peeled_refs() {
            Ty::Ptr { .. } | Ty::OwnPtr { .. } => true,
            t => moves_memory(t, self.table),
        }
    }

    fn kill(&mut self, place: Place, span: Span, kind: KillKind) {
        self.kill_spelt(place, 0, None, span, kind);
    }

    /// [`Self::kill`], ending as well what `also` reaches: the same place spelt as this
    /// frame's ties name it (T-0207). The kill is recorded, and reported, as `place`. What is
    /// killed is `layers` payloads into it ([`Origin::ended_within`]).
    fn kill_spelt(
        &mut self,
        place: Place,
        layers: u32,
        also: Option<&Place>,
        span: Span,
        kind: KillKind,
    ) {
        if kind == KillKind::Call {
            for viewed in self.viewed_through(&place, 0) {
                self.kill_spelt(viewed, 0, None, span, kind);
            }
        }
        if let Some((local, at)) = self.returning {
            // The caller's copy holds the same memory: this would free it, or leave it with two
            // owners. Its drop is left out, being the caller's.
            let given = (local, at, span);
            // Through a reference to it as well: `defer r.push_str(…)`, `r` a `&mut` of it.
            let reached = [Some(&place), also].into_iter().flatten().any(|p| {
                p.local == local || self.canonical(Origin::at(p.clone())).target.local == local
            });
            if reached
                && kind != KillKind::Drop
                && self.owns_memory(&place)
                && !self.result.given_away.contains(&given)
            {
                self.result.given_away.push(given);
            }
        }
        self.guards_meet(Some(&place), kind);
        if let Some(also) = also {
            self.guards_meet(Some(also), kind);
        }
        let killed = BodyKill { place, span, kind };
        let reach = killed.kind.reach();
        let statics = self.statics_a_parameter_may_be(&killed.place);
        for value in self.state.values_mut().chain(&mut self.held) {
            for origin in value.origins_mut() {
                let ended = origin.ended_within(&killed.place, layers, reach)
                    || also.is_some_and(|p| origin.ended_within(p, layers, reach))
                    || statics.iter().any(|s| origin.ended_by(s, reach));
                if origin.dead.is_none() && ended {
                    origin.dead = Some(killed.clone());
                }
            }
        }
        // A static changed inside `unsafe` is vouched for there, as before statics could be
        // named (D-0046): it ends this body's references but is no kill a clause must name.
        let vouched = self.unsafe_depth > 0 && super::static_of(killed.place.local).is_some();
        if !vouched && !self.result.kills.contains(&killed) {
            self.result.kills.push(killed);
        }
    }

    /// The statics this body views that a kill through a `&mut` parameter may reach. A
    /// caller keeps its arguments apart from each other (D-0094 point 1), but not from a
    /// static the body reads by name, which no signature lists: `grow_and_read(&mut
    /// SCORES.list)` hands the body `SCORES.list` as `xs`, and its push through `xs` frees
    /// what its `&SCORES.list[0]` points into (T-0469). So a kill through such a parameter
    /// ends what this body views in any static that may hold a value of the parameter's
    /// type, as a kill of the static whole with the same reach would: a superset of
    /// wherever in it the parameter may point.
    fn statics_a_parameter_may_be(&self, place: &Place) -> Vec<Place> {
        let local = place.local;
        if local.index() >= self.body.locals.len() || !self.body.params.contains(&local) {
            return Vec::new();
        }
        let ty = &self.body.local(local).ty;
        if !super::mutable_input(ty) || !self.owns_memory(place) {
            return Vec::new();
        }
        let Some(target) = pointee(ty) else { return Vec::new() };
        let mut viewed: Vec<SymbolId> = Vec::new();
        for value in self.state.values().chain(&self.held) {
            for origin in value.places.iter().chain(&value.views) {
                if let Some(sym) = static_of(origin.tie.local) {
                    if !viewed.contains(&sym) {
                        viewed.push(sym);
                    }
                }
            }
        }
        viewed
            .into_iter()
            .filter(|sym| may_hold(self.table, &super::static_ty(self.table, *sym), target))
            .map(|sym| Place::local(super::static_local(sym)))
            .collect()
    }

    /// Where a call ends memory when what it names goes through a view's field: a clause
    /// says `w.items`, and the memory is the list `w` was given, which is what the caller's
    /// other views point into (spec §6.7). Through a `&` or `&mut` field the rest of the
    /// path follows into it; through a slice or a view held as a value, the whole variable
    /// it views ends, since what the rest would name in it is not known.
    fn viewed_through(&self, place: &Place, depth: usize) -> Vec<Place> {
        let Some(held) = self.state.get(&place.local) else { return Vec::new() };
        let mut ty = super::root_ty(self.body, self.table, place.local);
        for (i, step) in place.steps.iter().enumerate() {
            // A path into an optional's payload is filed straight under the optional.
            while let Ty::Optional(inner) = ty.peeled_refs() {
                ty = (**inner).clone();
            }
            ty = match step {
                Step::Field(name) => {
                    let view = match ty.peeled_refs() {
                        Ty::Named { sym, .. } => self.table.is_view_struct(*sym),
                        _ => false,
                    };
                    let Some(field) = super::part_of(self.table, &ty, name) else { break };
                    let points = matches!(field, Ty::Ref { .. } | Ty::Ptr { .. })
                        || matches!(field, Ty::Slice { .. } | Ty::Str)
                        || self.table.placed_as_view(&field);
                    if view && points {
                        let rest = &place.steps[i + 1..];
                        // What a reference field refers to; a slice is filed under its
                        // list's storage and its elements elsewhere, so has no one type.
                        let referent = match &field {
                            Ty::Ref { inner, .. } => Some(inner.peeled_refs().clone()),
                            _ => None,
                        };
                        let mut out = Vec::new();
                        for origin in &held.held_views() {
                            if origin.target.local == place.local {
                                continue;
                            }
                            let local = origin.target.local;
                            let from = super::root_ty(self.body, self.table, local);
                            let whole = origin.target.steps.is_empty();
                            // `let x = w`, or `w` held in an optional or a tuple: `x` holds
                            // what `w` views, so what ends through `x.items` ends through
                            // `w.items`.
                            let holds = whole && self.table.placed_as_view(from.peeled_refs());
                            let mut found = Vec::new();
                            if holds {
                                found.push(Place { local, steps: place.steps.clone() });
                            }
                            // The memory itself, which the rest of the path goes on into.
                            if !holds || referent.as_ref() == Some(from.peeled_refs()) {
                                let mut viewed = origin.target.clone();
                                match referent {
                                    Some(_) => viewed = viewed.followed_by(rest),
                                    None => viewed = Place::local(local),
                                }
                                found.push(viewed);
                            }
                            for viewed in found {
                                if depth < 8 {
                                    out.extend(self.viewed_through(&viewed, depth + 1));
                                }
                                out.push(viewed);
                            }
                        }
                        return out;
                    }
                    field
                }
                Step::Elements | Step::Element(_) => match ty.peeled_refs() {
                    Ty::Array { elem, .. } => (**elem).clone(),
                    _ => break,
                },
                // Whichever field it is, what it views is some of what the struct does.
                Step::Part(super::Index::Walked) => {
                    if !self.table.placed_as_view(ty.peeled_refs()) {
                        break;
                    }
                    let mut out = Vec::new();
                    for origin in &held.views {
                        let viewed = Place::local(origin.target.local);
                        if viewed.local != place.local && depth < 8 {
                            out.extend(self.viewed_through(&viewed, depth + 1));
                            out.push(viewed);
                        }
                    }
                    return out;
                }
                Step::Storage | Step::Part(_) => continue,
            };
        }
        Vec::new()
    }

    /// Whether `local` is a struct that is a view only through its arguments, a
    /// `List<&str>`, which holds the views it is given (T-0313).
    fn is_view_holder(&self, local: LocalId) -> bool {
        // A static or a loop's iterator stands under a made-up local, which is no holder.
        if local.index() >= self.body.locals.len() {
            return false;
        }
        match self.body.local(local).ty.peeled_refs() {
            Ty::Named { sym, args } => self.table.view_by_args(*sym, args),
            _ => false,
        }
    }

    /// Whether `local` keeps in itself, or in what it refers to, the views written into it: a
    /// view struct, an array of views, a `&mut &str` (spec §6.7, T-0911).
    fn keeps_views(&self, local: LocalId) -> bool {
        if local.index() >= self.body.locals.len() {
            return false;
        }
        match &self.body.local(local).ty {
            Ty::Ref { inner, .. } => self.is_view(inner),
            ty => self.is_view(ty),
        }
    }

    /// Whether a value of `ty` is a view, or holds one.
    fn is_view(&self, ty: &Ty) -> bool {
        let raw = matches!(ty, Ty::Ptr { .. } | Ty::OwnPtr { .. });
        !raw && (super::points(ty) || self.table.placed_as_view(ty) || self.holds_views(ty))
    }

    /// The locals a receiver or a `&mut` argument is, or is a part of, that keep the views
    /// handed to it.
    fn kept_by(&self, value: &Value) -> Vec<LocalId> {
        let mut out = Vec::new();
        let at = if value.places.is_empty() { &value.views } else { &value.places };
        for origin in at {
            let l = origin.target.local;
            if self.keeps_views(l) && !out.contains(&l) {
                out.push(l);
            }
        }
        for origin in value.places.iter().chain(&value.views) {
            let l = origin.target.local;
            if self.is_view_holder(l) && !out.contains(&l) {
                out.push(l);
            }
        }
        out
    }

    /// The view holders a receiver's value is, by the locals its places start at.
    fn view_holders(&self, value: &Value) -> Vec<LocalId> {
        let mut out = Vec::new();
        for origin in value.places.iter().chain(&value.views) {
            let l = origin.target.local;
            if self.is_view_holder(l) && !out.contains(&l) {
                out.push(l);
            }
        }
        out
    }

    /// `value`, a view or something holding some, is stored in a part of a local, `h.text = s`,
    /// `row[0] = s` or `r.text = s` through a `&mut`: the local holds what it views from now on
    /// (T-0911). Beside what its other parts hold, which are not told apart, unless `target` is
    /// the one part of it that can hold any.
    fn stored_in_part(&mut self, target: ExprId, places: &[Origin], value: &Value, span: Span) {
        // A constructor's fields are its struct's to say (`kept_in_field`).
        if matches!(self.body.owner, BodyOwner::Ctor { .. })
            && crate::placement::self_field(self.body, target)
        {
            return;
        }
        if let Some(only) = self.only_view_part(target) {
            if let Some(held) = self.state.get_mut(&only) {
                held.views.clear();
            }
        }
        let mut holders: Vec<LocalId> = Vec::new();
        for origin in places {
            let l = origin.target.local;
            if self.keeps_views(l) && !holders.contains(&l) {
                holders.push(l);
            }
        }
        for h in holders {
            if value.unknown || !value.exact {
                self.not_exact(h);
            }
            self.hold(h, &value.held_views(), span);
        }
    }

    /// The local `target` is a field path of, by value, where no other part of it can hold a
    /// view: what is written there replaces all the local held.
    fn only_view_part(&self, target: ExprId) -> Option<LocalId> {
        let hir::ExprKind::Field { base, index } = self.body.expr(target).kind else {
            let hir::ExprKind::Local(local) = self.body.expr(target).kind else { return None };
            let own = !matches!(self.body.ty(target), Ty::Ref { .. });
            return (own && !self.body.params.contains(&local)).then_some(local);
        };
        let Ty::Named { sym, args } = self.body.ty(base) else { return None };
        let fields = &self.table.struct_sig(*sym)?.fields;
        let tys = self.table.field_types(*sym, args, fields);
        let alone = tys.iter().enumerate().all(|(i, t)| i == index || !self.holds_views(t));
        if alone {
            self.only_view_part(base)
        } else {
            None
        }
    }

    /// `holder` holds `views` from now on. Into a parameter's, from
    /// another parameter, that is the body's to say with `sends` (T-0313): a caller follows
    /// what its list holds by that clause alone.
    fn hold(&mut self, holder: LocalId, views: &[Origin], span: Span) {
        // A parameter's container is the caller's: what it holds is the caller's to follow,
        // by this body's `sends`, which is all that is recorded here. A view of the body's
        // own memory could not outlive the call, so it is refused at once.
        if self.body.params.contains(&holder) {
            for origin in views {
                let from = origin.target.local;
                if from == holder || from.index() >= self.body.locals.len() {
                    continue;
                }
                if !self.body.params.contains(&from) {
                    if !self.result.view_escapes.iter().any(|(f, _, s)| *f == from && *s == span) {
                        self.result.view_escapes.push((from, holder, span));
                    }
                } else if !self.result.view_sends.iter().any(|(f, t, _)| *f == from && *t == holder)
                {
                    self.result.view_sends.push((from, holder, span));
                }
            }
            return;
        }
        fn add(held: &mut Value, views: &[Origin]) {
            for origin in views {
                if !held.views.contains(origin) {
                    held.views.push(origin.clone());
                    held.exact = false;
                }
            }
            // Which part of a tuple took it is not followed here.
            held.parts.iter_mut().for_each(|p| add(p, views));
        }
        add(self.state.entry(holder).or_default(), views);
    }

    /// Whether `place` is an element read through a container's indexing, `xs[i]`: a
    /// reference to it points into the container, and what the element views is the
    /// container's to answer for, not the reference's (T-0313).
    fn element_of_container(&self, place: ExprId) -> bool {
        match &self.body.expr(place).kind {
            hir::ExprKind::Deref(inner) => {
                matches!(self.body.expr(*inner).kind, hir::ExprKind::Call { .. })
            }
            _ => false,
        }
    }

    /// The containers of views whose elements `element` names, where a binding of `ty` is a
    /// copy of one: `ty` is what the container was given, `&str` from a `List<&str>`.
    fn copied_from_holders(&self, element: &[Origin], ty: &Ty) -> Vec<LocalId> {
        let mut out = Vec::new();
        for origin in element {
            let l = origin.target.local;
            if !self.is_view_holder(l) || out.contains(&l) {
                continue;
            }
            if let Ty::Named { args, .. } = self.body.local(l).ty.peeled_refs() {
                if args.iter().any(|a| a == ty) {
                    out.push(l);
                }
            }
        }
        out
    }

    /// Something whose views are not all known was put in `holder`, which then holds more than
    /// nothing that dies.
    fn not_exact(&mut self, holder: LocalId) {
        if let Some(held) = self.state.get_mut(&holder) {
            held.exact = false;
        }
    }

    /// What `holders` hold: every view handed to them.
    fn held_views(&self, holders: &[LocalId]) -> Vec<Origin> {
        let mut views: Vec<Origin> = Vec::new();
        for h in holders {
            for origin in self.state.get(h).map_or(&[][..], |v| &v.views[..]) {
                if !views.contains(origin) {
                    views.push(origin.clone());
                }
            }
        }
        views
    }

    fn bind(&mut self, local: LocalId, value: Value) {
        self.forget_index(local);
        let owned = value.owned.clone();
        self.bind_views(local, value);
        if let Some(regions) = &mut self.regions {
            // A binding lives in the frame it is made in: a `let`'s block, or the one around
            // an `if let`, a `for` or a formatting macro.
            if !self.body.params.contains(&local) {
                let frame = self.scopes.len().saturating_sub(1);
                regions.frames.entry(local).or_insert(frame);
            }
        }
        if self.regions.is_some() || self.homes.is_some() {
            // Whatever its type: a `List<i32>` holds no view, but it may hold a region, or
            // be in an input's home.
            if !owned.is_empty() {
                self.state.entry(local).or_default().owned = owned;
            } else if let Some(v) = self.state.get_mut(&local) {
                v.owned.clear();
            }
        }
    }

    /// `local` is bound again, to what may be another value, so an element indexed by it
    /// (`xs[i + 1]`) is no longer known apart from one indexed by the new value: each index
    /// it named becomes any element, `[*]` (spec §6.7). Only a local that is not `mut` keys an
    /// index, so binding it is the one way it changes.
    fn forget_index(&mut self, local: LocalId) {
        let forget = |value: &mut Value| {
            for o in value.origins_mut() {
                o.target.forget_index(local);
                o.tie.forget_index(local);
                if let Some(p) = &mut o.payload {
                    p.whole.forget_index(local);
                }
                if let Some(d) = &mut o.dead {
                    d.place.forget_index(local);
                }
            }
        };
        self.state.values_mut().for_each(forget);
        self.held.iter_mut().for_each(forget);
        for frame in &mut self.loops {
            for (state, held) in frame.breaks.iter_mut().chain(frame.continues.iter_mut()) {
                state.values_mut().for_each(forget);
                held.iter_mut().for_each(forget);
            }
        }
    }

    fn bind_views(&mut self, local: LocalId, value: Value) {
        if super::points(&self.body.local(local).ty) {
            self.state.insert(local, Value { places: Vec::new(), ..value });
        } else if !value.parts.is_empty() {
            // A tuple, or an optional holding one, keeps each part's views apart.
            if value.unknown {
                self.unchecked(
                    self.body.local(local).span,
                    "aggregate view bindings are not modeled yet",
                );
            }
            self.state.insert(local, value.held());
        } else if !value.unknown
            && !value.views.is_empty()
            && self.holds_views(&self.body.local(local).ty)
        {
            // A struct holding a view a call returned (`xs.iter()`'s `SliceIter`) is in
            // that call's tie, so reading the local after a kill of it is a use (§6.7).
            self.state.insert(local, value.held());
        } else if value.exact && !value.unknown {
            // A literal, `none` or an aggregate of them: it holds exactly the views it lists,
            // none, and reading it later is as exact.
            self.state.insert(local, value.held());
        } else {
            if self.holds_views(&self.body.local(local).ty) {
                self.unchecked(
                    self.body.local(local).span,
                    "aggregate view bindings are not modeled yet",
                );
            }
            self.state.remove(&local);
        }
    }

    /// Whether a value of `ty` may hold a view, as the body is checked: a plain type
    /// parameter is never one, only a `view` one (D-0093), so `let acc = start` with `start:
    /// T` holds none.
    fn holds_views(&self, ty: &Ty) -> bool {
        dz_check::ties::holds_view(self.table, ty, false)
    }

    /// Whether `value`, the value of `id`, holds every view it may: none is lost. It lists
    /// some, or is known to hold none, or its type cannot hold one, or it is a local whose
    /// binding was followed (a binding that was not is reported where it is made).
    fn followed(&self, id: ExprId, value: &Value) -> bool {
        !value.unknown
            && (value.exact
                || !value.held_views().is_empty()
                || !self.holds_views(self.body.ty(id))
                || matches!(self.body.expr(id).kind, hir::ExprKind::Local(l)
                    if self.state.contains_key(&l) || self.body.params.contains(&l)))
    }

    /// A struct, union payload or array built of `parts`, each with its value: it holds
    /// every view they hold, and is exact when each part was followed.
    fn aggregate(&mut self, ty: &Ty, parts: Vec<(ExprId, Value)>, span: Span) -> Value {
        let mut owned = Vec::new();
        let mut views = Vec::new();
        let mut lost = false;
        for (e, value) in parts {
            let value = self.passed(e, value);
            lost |= !self.followed(e, &value);
            for site in value.all_owned() {
                if !owned.contains(&site) {
                    owned.push(site);
                }
            }
            for o in value.held_views() {
                if !views.contains(&o) {
                    views.push(o);
                }
            }
        }
        if !self.holds_views(ty) {
            // Nothing in it is a view: `[m_floor, m_cube]` of plain structs.
            return Value { owned, exact: true, ..Value::default() };
        }
        if lost {
            self.unchecked(span, "aggregate view provenance is not modeled yet");
        }
        let exact = !lost && views.is_empty();
        Value { owned, views, unknown: lost, exact, ..Value::default() }
    }

    fn block(&mut self, block: BlockId) -> Value {
        let marked = self.body.unsafe_blocks.contains(&block);
        // `unsafe` may write a handle through a pointer the walk does not follow (T-0002).
        if marked {
            self.guards_meet(None, KillKind::Assign);
        }
        self.unsafe_depth += u32::from(marked);
        let value = self.block_inner(block);
        if marked {
            self.end_moves_out(self.unsafe_depth);
        }
        self.unsafe_depth -= u32::from(marked);
        value
    }

    /// `move_out(m_data[i])` inside `unsafe`: the slot's own bytes are gone at once, so a
    /// view into the array ends, but the element still owns what it owned, and only where it
    /// goes says whether that dies. Put back into a slot of the same container, or of a raw
    /// array the body allocated (`move_to`'s `fresh`), it is the same memory, owned by the
    /// same container: `swap`, `shift_up` and growing move elements and kill no `self[*]`,
    /// as spec §6.7 says a view into an inner list survives them. Anywhere else, dropped,
    /// returned or put into another input's slot (`append`), it is killed when the block
    /// ends (T-0456). False where the place is not an element's slot: the caller kills it.
    fn move_element_out(&mut self, places: &[Origin], span: Span) -> bool {
        let slot = |o: &Origin| {
            o.tie != o.target
                && o.tie.local == o.target.local
                && o.target.steps.iter().any(|s| matches!(s, Step::Elements | Step::Element(_)))
        };
        if self.unsafe_depth == 0 || places.is_empty() || !places.iter().all(slot) {
            return false;
        }
        for origin in places {
            self.kill(origin.tie.clone(), span, KillKind::Drop);
            self.moved_out.push((origin.target.clone(), span, self.unsafe_depth));
        }
        true
    }

    /// `construct(dst, …)` of an element `move_out` took: one taken from `dst`'s container,
    /// or any taken when `dst` is a slot of a raw array this body holds in a local of its
    /// own, `fresh[i]`, is no longer killed.
    fn put_element_back(&mut self, dst: ExprId, places: &[Origin]) {
        if self.moved_out.is_empty() {
            return;
        }
        let own_array = match self.body.expr(dst).kind {
            hir::ExprKind::Index { base, .. } => match self.body.expr(base).kind {
                hir::ExprKind::Local(l) => {
                    !self.body.params.contains(&l)
                        && matches!(self.body.local(l).ty, Ty::Ptr { .. })
                }
                _ => false,
            },
            _ => false,
        };
        let at = if own_array {
            Some(0)
        } else {
            places
                .iter()
                .find_map(|o| self.moved_out.iter().position(|(p, _, _)| p.local == o.target.local))
        };
        if let Some(i) = at {
            self.moved_out.remove(i);
        }
    }

    /// The elements taken in an `unsafe` block at `depth` or deeper and never put back:
    /// what they own is killed, at the `move_out` that took each.
    fn end_moves_out(&mut self, depth: u32) {
        let mut ended = Vec::new();
        self.moved_out.retain(|(p, span, d)| {
            if *d >= depth {
                ended.push((p.clone(), *span));
            }
            *d < depth
        });
        for (place, span) in ended {
            self.kill(place, span, KillKind::Drop);
        }
    }

    /// Whether `value`, a pointer, has a tie a caller can trust: a view of a place, or what
    /// a safe call returned with `in`. A pointer parameter, a pointer field with no tie, a
    /// cast and C's pointers are untied (spec §5.2, §6.7, T-0114).
    fn tied_pointer(&self, value: &Value) -> bool {
        value.vouched
            || !value.unknown
                && !value.views.is_empty()
                && value.views.iter().all(|o| {
                    !(o.target.steps.is_empty()
                        && self.body.params.contains(&o.target.local)
                        && super::or_pointer(&self.body.local(o.target.local).ty))
                })
    }

    /// An expression written `unsafe { … }`, whose value the programmer vouches for.
    fn vouched(&self, e: ExprId) -> bool {
        matches!(self.body.expr(e).kind, hir::ExprKind::Block(b) if self.body.unsafe_blocks.contains(&b))
    }

    fn block_inner(&mut self, block: BlockId) -> Value {
        let frame = self.scopes.len();
        let held = self.held.len();
        if let Some(regions) = &mut self.regions {
            if regions.sites.iter().any(|(_, b)| *b == block) {
                regions.active.insert(block, frame);
                regions.active_held.insert(block, held);
            }
        }
        let value = self.block_scope(block);
        // The region is released after everything in the block has dropped (spec §14.6).
        if self.regions.as_ref().is_some_and(|r| r.active.contains_key(&block)) {
            self.region_end(block, frame, Some(&value), self.held.len());
            if let Some(regions) = &mut self.regions {
                regions.active.remove(&block);
                regions.active_held.remove(&block);
            }
        }
        value
    }

    fn block_scope(&mut self, block: BlockId) -> Value {
        self.scopes.push(Vec::new());
        let mut value = Value::default();
        let stmts = self.body.block(block).stmts.clone();
        let taken = self.value_blocks.contains(&block);
        // A constant's or a default's own block gives its value, with nothing to mark it.
        let given = block == self.body.root && dz_check::lift::is_value(&self.body.owner);
        for (i, &stmt) in stmts.iter().enumerate() {
            if !self.live {
                break;
            }
            value = match self.body.stmt(stmt).kind {
                hir::StmtKind::Expr(e)
                    if taken
                        && i + 1 == stmts.len()
                        && !matches!(self.body.ty(e), Ty::Void | Ty::Never) =>
                {
                    let value = self.on_its_own(e);
                    self.passed(e, value)
                }
                // What a call hands back that nothing takes is dropped as its statement ends,
                // the last statement of a function too: the block does not hand it on (T-0919).
                hir::StmtKind::Expr(_) if !taken && !given => {
                    self.stmt(stmt);
                    Value::default()
                }
                _ => self.stmt(stmt),
            };
        }
        // The guards taken in this block end with it, before its drops (T-0002).
        if self.drops.is_some() {
            self.guards_dropped(self.body.block(block).span, &mut value);
        }
        let depth = self.scopes.len();
        self.guard_watch.retain(|w| w.depth < depth);
        let exits = self.scopes.pop().unwrap();
        for exit in exits.into_iter().rev() {
            match exit {
                // Drops can end a view returned by the block. This includes a local
                // declared inside a nested block and referenced by a binding outside it.
                Exit::Drop(local) => {
                    self.drop_reads(local, self.body.local(local).span);
                    self.local_dropped(local, self.body.block(block).span, &mut value);
                    self.kill(Place::local(local), self.body.block(block).span, KillKind::Drop);
                    self.state.remove(&local);
                    // The block's value is copied or moved out before its locals drop, so a
                    // local it was read from is not where it lives: `{ let q = 4  q }` is a
                    // temporary, as `&{ … }` of it is a reference to one. A view into the
                    // local still dies with it, below.
                    value.places.retain(|o| !o.ended_by(&Place::local(local), Reach::All));
                    for origin in value.origins_mut() {
                        if origin.dead.is_none()
                            && origin.ended_by(&Place::local(local), Reach::All)
                        {
                            origin.dead = Some(BodyKill {
                                place: Place::local(local),
                                span: self.body.block(block).span,
                                kind: KillKind::Drop,
                            });
                        }
                    }
                }
                // A diverging edge still executes its defers, so liveness is restored for
                // this statement alone.
                Exit::Defer(stmt) => {
                    let live = std::mem::replace(&mut self.live, true);
                    self.deferred(stmt);
                    self.live = live;
                }
            }
        }
        value
    }

    /// A deferred statement, run as its block ends, in a scope of its own: a temporary it
    /// holds is gone when it is done.
    fn deferred(&mut self, stmt: StmtId) {
        self.scopes.push(Vec::new());
        self.stmt(stmt);
        for exit in self.scopes.pop().unwrap_or_default().into_iter().rev() {
            if let Exit::Drop(local) = exit {
                let span = self.body.stmt(stmt).span;
                self.local_dropped(local, span, &mut Value::default());
                self.kill(Place::local(local), span, KillKind::Drop);
            }
        }
    }

    fn stmt(&mut self, id: StmtId) -> Value {
        let outer = std::mem::replace(&mut self.held_scope, self.scopes.len().saturating_sub(1));
        let made = std::mem::take(&mut self.made);
        let own_block = std::mem::replace(&mut self.own_block, false);
        let mut value = self.stmt_inner(id);
        self.held_scope = outer;
        self.made_end(self.body.stmt(id).span, &mut value);
        self.made = made;
        self.own_block = own_block;
        if self.live {
            // What each pass of a loop runs is where the pass begins ([`Self::loop_body`]).
            if !matches!(self.body.stmt(id).kind, hir::StmtKind::For { .. }) {
                self.stmt_writes(id, &mut value);
            }
            let tys = self.drops.as_ref().map(|d| d.at_end(self.body, id)).unwrap_or_default();
            self.dropped(&tys, self.body.stmt(id).span, &mut value);
        }
        value
    }

    /// What the statement `id` writes by what it runs with no call written.
    fn stmt_writes(&mut self, id: StmtId, value: &mut Value) {
        if self.shared.is_empty() && self.passes.is_empty() {
            return;
        }
        let w = self.assumed.writes.as_ref();
        let w = w.map(|w| w.stmt_of(self.table, self.res, self.body, id)).unwrap_or_default();
        let at = match &self.body.stmt(id).kind {
            hir::StmtKind::For { subject, .. } => self.body.expr(*subject).span,
            _ => self.body.stmt(id).span,
        };
        self.writes_end(w, at, value);
    }

    fn stmt_inner(&mut self, id: StmtId) -> Value {
        let node = self.body.stmt(id).clone();
        match node.kind {
            hir::StmtKind::Let { local, init } => {
                let value = init.map(|e| self.expr(e)).unwrap_or_default();
                let value = match init {
                    Some(e) => self.passed(e, value),
                    None => value,
                };
                if let Some(local) = local {
                    if let Some(e) = init.filter(|_| !self.body.local(local).mutable) {
                        if let hir::ExprKind::Closure { .. } = self.body.expr(e).kind {
                            self.closure_locals.insert(local, e);
                        }
                    }
                    self.bind(local, value);
                    self.scopes.last_mut().unwrap().push(Exit::Drop(local));
                }
            }
            hir::StmtKind::LetTuple { locals, init } => {
                // Each name takes its own part's views, as `t.0` would.
                let value = self.expr(init);
                let value = self.passed(init, value);
                let known = !value.parts.is_empty();
                // A tuple a call returns is in the call's tie as a whole (§6.7), so each
                // part that can hold a view may point anywhere the whole does.
                let whole = !known && !value.unknown && !value.views.is_empty();
                // One that holds exactly no view, as a call given only literals returns, is a
                // whole that points at nothing that dies, and so is each part (T-0531). An
                // empty value the walk lost track of is not `exact`, and is unknown (T-0275).
                let nothing = !known && !value.unknown && value.views.is_empty() && value.exact;
                if !known
                    && !whole
                    && !nothing
                    && super::contains_views(self.body.ty(init), self.table)
                {
                    self.unchecked(node.span, "tuple view destructuring is not modeled yet");
                }
                for (i, local) in locals.into_iter().enumerate() {
                    if let Some(local) = local {
                        let part = if known {
                            value.part(i)
                        } else if whole {
                            Value { views: value.views.clone(), ..Value::default() }
                        } else if nothing {
                            Value { exact: true, ..Value::default() }
                        } else {
                            Value { unknown: true, ..Value::default() }
                        };
                        // A region held by the tuple as a whole may be any part's.
                        let mut part = part;
                        for site in &value.owned {
                            if !part.owned.contains(site) {
                                part.owned.push(*site);
                            }
                        }
                        self.bind(local, part);
                        self.scopes.last_mut().unwrap().push(Exit::Drop(local));
                    }
                }
            }
            hir::StmtKind::Assign { target, op, value: value_expr, bind } => {
                // The emitter evaluates the RHS before the destination.
                let value = self.expr(value_expr);
                let value = self.passed(value_expr, value);
                self.kept_in_field(target, &value, node.span);
                // A constructor binding a reference field: nothing was there to kill, and the
                // struct being built is in what the constructor's elided result names
                // (§6.7).
                if bind {
                    self.lost(&value.all_owned(), "a reference field", node.span);
                    return Value::default();
                }
                self.region_assign(target, op, &value, node.span);
                self.homes_assign(target, op, &value, node.span);
                let ty = self.body.ty(target);
                // What is written: through a reference it is what that refers to. A `&T`
                // that is an element of an array or a part of a tuple, the only one that is
                // assigned, is itself replaced, as a `&str` is (§5.2, T-0916).
                let written = match ty {
                    Ty::Ref { mutable: true, inner } => &**inner,
                    _ => ty,
                };
                // Writing a local replaces any `Rc` in it, which the ties check counts as no
                // kill, since guards are what keep a view of its value valid (T-0002).
                if let hir::ExprKind::Local(local) = self.body.expr(target).kind {
                    if !matches!(ty, Ty::Ref { .. }) {
                        self.guards_meet(Some(&Place::local(local)), KillKind::Assign);
                    }
                }
                if op == hir::AssignOp::Assign {
                    if let hir::ExprKind::Local(local) = self.body.expr(target).kind {
                        if super::points(ty) && !matches!(ty, Ty::Ref { .. }) {
                            // Pointer/slice/str assignment retargets the local; assigning
                            // to a reference writes the referent instead.
                            self.bind(local, value);
                            return Value::default();
                        }
                        if !super::points(ty) && super::contains_views(ty, self.table) {
                            // A struct or tuple holding views takes the new value's; the
                            // old ones are read only by the old value's `drop`, and what
                            // the old value owned dies.
                            self.drop_reads(local, node.span);
                            if moves_memory(ty, self.table) {
                                self.kill(Place::local(local), node.span, KillKind::Assign);
                            }
                            self.bind(local, value);
                            return Value::default();
                        }
                    }
                    // So does assigning one of a local tuple's parts: `t.0 = b.first()`.
                    if super::points(ty) && !matches!(ty, Ty::Ref { mutable: true, .. }) {
                        if let Some((local, path)) = self.tuple_path(target) {
                            let part = self.state.get_mut(&local).and_then(|value| {
                                path.iter().try_fold(value, |v, &i| v.parts.get_mut(i))
                            });
                            if let Some(part) = part {
                                *part = value.held();
                                return Value::default();
                            }
                        }
                    }
                }
                let destination = self.expr(target);
                self.guards_meet_origins(&destination.places, destination.unknown);
                if op == hir::AssignOp::Assign && self.is_view(written) {
                    if !self.followed(value_expr, &value) {
                        self.unchecked(node.span, "what this view points into is not known");
                    }
                    self.stored_in_part(target, &destination.places, &value, node.span);
                }
                if op == hir::AssignOp::Assign {
                    if matches!(self.body.expr(target).kind, hir::ExprKind::Field { .. })
                        && matches!(ty, Ty::Ptr { .. } | Ty::OwnPtr { .. })
                    {
                        // A tied pointer field now names other memory. Only a tied one
                        // has views; an untied one stays unchecked (§6.7).
                        for origin in &destination.views {
                            self.kill(origin.target.clone(), node.span, KillKind::Assign);
                        }
                    } else if moves_memory(written, self.table) {
                        // The slot itself stays where it is: a view of it, or of another
                        // element, survives, and only what the old value owned dies.
                        for place in &destination.places {
                            let (target, layers) = (place.target.clone(), place.layers());
                            self.kill_spelt(target, layers, None, node.span, KillKind::Assign);
                        }
                        if destination.places.is_empty() {
                            self.incomplete(node.span, "assignment through unknown storage");
                        }
                    }
                }
            }
            // A block's value, `default { name.clone() }`, is taken by value as a `let`'s
            // is: a copy there builds in its own placement (T-0334).
            hir::StmtKind::Expr(e) => {
                self.discarded = Some(e);
                let value = self.expr(e);
                return self.passed(e, value);
            }
            hir::StmtKind::While { cond, body, label, .. } => {
                self.loop_body(Some(cond), body, label.map(|l| l.id), &[], None);
            }
            hir::StmtKind::For { bindings, subject, body, label, parallel, .. } => {
                let span = self.body.stmt(id).span;
                // A container is walked through the `iter()` its loop calls, whose result
                // is a struct holding a view. Its elements are the container's `[*]`
                // (§6.7), so they and the iterator are followed from the container itself.
                let walked = self.iterated_container(subject);
                let mut followed = walked.is_some();
                let mut static_subject = false;
                // A container no place holds, `for &s in make()`, which owns its elements and
                // is dropped when the loop ends (spec §6.5).
                let mut temporary = false;
                // The regions, or the homes, of what the loop takes its elements out of: each
                // is where the array was (T-1068).
                let mut taken = Vec::new();
                let (element, iterator) = match walked {
                    Some(container) => {
                        let mut value = self.expr(container);
                        // What the `iter()` it calls writes through an `Rc` (T-0943).
                        if let (hir::ExprKind::Call { callee, args }, Some(writes)) =
                            (&self.body.expr(subject).kind, self.assumed.writes.clone())
                        {
                            let w = writes.call(self.table, self.res, self.body, callee, args);
                            self.writes_end(w, self.body.expr(subject).span, &mut value);
                        }
                        let element = self.iterated_origins(container, &value, span);
                        // Whether or not it holds a view: a `List<String>` holds none, and
                        // still frees its elements when dropped.
                        temporary = element.is_empty()
                            && value.places.is_empty()
                            && self.table.needs_drop(self.body.ty(container).peeled_refs());
                        // What `iter()` made is the loop's, and what it hands out may be in it.
                        let mut own = Value::default();
                        self.made_here(subject, &mut own);
                        let mut element = element;
                        element.extend(own.places);
                        let iterator = Value { views: element.clone(), ..Value::default() };
                        (element, iterator)
                    }
                    None => {
                        let outer = std::mem::replace(&mut self.own_block, true);
                        let value = self.expr(subject);
                        self.own_block = outer;
                        taken = value.all_owned();
                        // `for &mut h in rows` over an array lends its own elements, which
                        // are written there, not what they view.
                        let lent = matches!(self.body.ty(subject), Ty::Array { .. })
                            && bindings.iter().flatten().any(|l| {
                                matches!(self.body.local(*l).ty, Ty::Ref { mutable: true, .. })
                            });
                        let viewed = if lent { None } else { self.iterated_view(subject, &value) };
                        // The elements of an array of views, or of one made here, are followed
                        // as what they view, so a name that refers to one is read through to
                        // there: there is no place between.
                        if (viewed.is_some() || value.places.is_empty())
                            && matches!(self.body.ty(subject), Ty::Array { .. })
                        {
                            let refs = bindings.iter().flatten();
                            self.stands_for_views.extend(
                                refs.filter(|l| matches!(self.body.local(**l).ty, Ty::Ref { .. })),
                            );
                        }
                        match viewed {
                            // A view struct's `Iterate` (T-0206): what `get` hands back is
                            // in what the struct views, named whole at `[*]` as an iterable
                            // type's elements are, so any kill under it ends both a binding
                            // and the loop's next pass.
                            Some(viewed) => {
                                followed = true;
                                // Over static text alone: its elements hold nothing that dies.
                                static_subject = viewed.is_empty();
                                let element: Vec<Origin> = viewed
                                    .iter()
                                    .map(|o| {
                                        if o.anywhere() {
                                            o.clone()
                                        } else {
                                            Origin {
                                                target: o.target.followed_by(&[Step::Elements]),
                                                // In the memory the struct's view is tied to, not
                                                // at the place it points: `c` from `row.split(" ")`,
                                                // `row` itself taken from `line.split(",")`, is in
                                                // `line`, and a kill of `line@text` must reach it as
                                                // it reaches `row` (T-0321).
                                                tie: o.tie.clone(),
                                                broad: true,
                                                payload: None,
                                                dead: o.dead.clone(),
                                                unsaid: None,
                                            }
                                        }
                                    })
                                    .collect();
                                let iterator = Value { views: element.clone(), ..Value::default() };
                                (element, iterator)
                            }
                            None => {
                                // An array of literals, a `const` table, or an iterator over
                                // static text holds nothing that dies: its elements are
                                // followed, holding no view.
                                // Static only if it owns nothing: an iterator that owns its
                                // items, though it holds no view, frees them when dropped.
                                let owns =
                                    self.table.needs_drop(self.body.ty(subject).peeled_refs());
                                static_subject = value.exact && !value.unknown && !owns;
                                followed |= static_subject;
                                let mut element = self.index_origins(subject, &value, span);
                                // An array made here is in no place, and its elements point
                                // where its views do.
                                if element.is_empty()
                                    && matches!(self.body.ty(subject), Ty::Array { .. })
                                {
                                    element = value.held_views();
                                }
                                // An iterator over a temporary that owns its memory,
                                // `format!(…).split_whitespace()`, or a temporary iterator that
                                // owns its items: as a temporary container's elements, they die
                                // with the loop.
                                let owning_temporary = owns && value.places.is_empty();
                                if element.is_empty()
                                    && !static_subject
                                    && (owning_temporary || self.over_temporary(subject))
                                {
                                    temporary = true;
                                    followed = true;
                                }
                                let iterator = Value {
                                    views: self.targets(subject, &value),
                                    unknown: value.unknown,
                                    ..Value::default()
                                };
                                (element, iterator)
                            }
                        }
                    }
                };
                let fresh = bindings
                    .iter()
                    .copied()
                    .flatten()
                    .map(|local| {
                        // A view struct or a `view T` element is in the same memory as a
                        // reference to one would be (D-0093).
                        let ty = &self.body.local(local).ty;
                        let mut value = if temporary && (super::points(ty) || self.holds_views(ty))
                        {
                            // Into the temporary, which nothing else names: the binding stands
                            // for it, so a view of it kept past the pass, returned say, is one
                            // of a local that dies (spec §6.5).
                            Value {
                                views: vec![Origin::at(Place::local(local))],
                                ..Value::default()
                            }
                        } else if super::points(ty) || self.holds_views(ty) {
                            // An element of a static table, a literal array or static
                            // text's words: nothing that dies. Not a temporary container's,
                            // which dies with the loop.
                            let exact = static_subject && element.is_empty();
                            // An element copied out of a container of views, `for w in words`
                            // binding a `&str`: it points where the container's views do, not
                            // into its array (T-0313).
                            let copied = self.copied_from_holders(&element, ty);
                            if !copied.is_empty() {
                                let views = self.held_views(&copied);
                                Value { views, ..Value::default() }
                            } else {
                                Value { views: element.clone(), exact, ..Value::default() }
                            }
                        } else {
                            Value::default()
                        };
                        if crate::storing::owns(self.table, ty) {
                            value.owned = taken.clone();
                        }
                        (local, value)
                    })
                    .collect::<Vec<_>>();
                // `parallel for &mut e`: every element is written on some other thread, and
                // grown there if it may own memory, so what it is in is lent (spec §22.6,
                // §22.12): on the heap if it is this body's, in `lends` if a parameter's.
                if parallel {
                    self.thread_local_lent(&element, self.body.expr(subject).span);
                    let writes_growing = bindings.iter().flatten().any(|l| {
                        matches!(&self.body.local(*l).ty,
                            Ty::Ref { mutable: true, inner } if may_grow(self.table, inner))
                    });
                    if writes_growing {
                        let at = self.body.expr(subject).span;
                        for o in element.clone() {
                            let target = self.canonical(o).target;
                            self.lend_to_thread(target.local, at);
                            self.lend_place(target.local, leading_fields(&target.steps), at);
                        }
                    }
                    let writes = bindings
                        .iter()
                        .flatten()
                        .any(|l| matches!(&self.body.local(*l).ty, Ty::Ref { mutable: true, .. }));
                    if writes {
                        let at = self.body.expr(subject).span;
                        for o in element.clone() {
                            let local = self.canonical(o).target.local;
                            self.written_on_thread(local, at);
                        }
                    }
                }
                // The parts of a container's element all point into it, and an iterator's
                // into what the iterator views, since `get`'s result is in `self` (§6.7): a
                // tuple's parts are where a single binding would be. Only an element not
                // followed at all is lost, and only where a binding can hold a view: an
                // owned iterator's `i32`s point nowhere.
                let viewing = bindings.iter().flatten().any(|l| {
                    let ty = &self.body.local(*l).ty;
                    super::points(ty) || self.holds_views(ty)
                });
                if viewing && !followed && element.is_empty() {
                    // Any binding, `&u` as much as `(i, &u)`: what the loop runs over was
                    // not followed, so neither is where its elements point (T-0448).
                    self.unchecked(
                        node.span,
                        "a loop's element, from a value whose views are not followed",
                    );
                }
                if parallel {
                    let first = bindings.iter().flatten().map(|l| l.index()).min();
                    let first_local = first.unwrap_or_else(|| self.next_local());
                    let subject_root = self.place_root(subject);
                    self.passes.push(PassFrame {
                        first_local,
                        handles: Vec::new(),
                        subject_root,
                        subject: self.body.expr(subject).span,
                        reads: Vec::new(),
                    });
                }
                self.loop_body(
                    None,
                    body,
                    label.map(|l| l.id),
                    &fresh,
                    Some((self.body.expr(subject).span, iterator, id)),
                );
                if parallel {
                    let mut frame = self.passes.pop().expect("pushed above");
                    let reads = std::mem::take(&mut frame.reads);
                    self.pass_alias_reads(&bindings, &element, reads, self.body.expr(subject).span);
                    self.pass_handle_reads(
                        &bindings,
                        &element,
                        frame,
                        self.body.expr(subject).span,
                    );
                }
            }
            hir::StmtKind::Defer(stmt) => self.scopes.last_mut().unwrap().push(Exit::Defer(stmt)),
            // Walked one call after another, each call's kills before the next call's
            // arguments: every argument is evaluated before any call starts, but a place one
            // call kills is one it writes, which no other call may reach (spec §22.3), so
            // the order cannot show.
            // A call's result is bound to the local it is written into as a `let` binds one:
            // a view it returns is tied as its signature says, and the `let` after the block
            // takes it from there (T-0267).
            hir::StmtKind::Parallel { calls, results } => {
                let mut reached = Vec::new();
                for (i, call) in calls.into_iter().enumerate() {
                    let saved = self.parallel.replace((call, Vec::new()));
                    let value = self.expr(call);
                    let found = std::mem::replace(&mut self.parallel, saved);
                    reached.push((call, found.map(|(_, f)| f).unwrap_or_default()));
                    if let Some(result) = results.get(i).copied().flatten() {
                        let value = self.passed(call, value);
                        self.bind(result, value);
                        self.scopes.last_mut().unwrap().push(Exit::Drop(result));
                    }
                }
                if self.regions.is_none() && self.homes.is_none() {
                    self.parallel_conflicts(&reached);
                }
            }
            hir::StmtKind::Item(_) | hir::StmtKind::Error => {}
        }
        Value::default()
    }

    fn kill_places(&mut self, places: &[Origin], span: Span, kind: KillKind) {
        for place in places {
            self.kill(place.target.clone(), span, kind);
            if place.tie != place.target && place.tie.local == place.target.local {
                // Replacing a slot ends its inline references as well as what the
                // old element owned. Reallocating the array alone still ends only
                // the address tie; the two effects must not be conflated.
                self.kill(place.tie.clone(), span, kind);
            }
        }
    }

    fn unwind(&mut self, depth: usize) {
        // Capture jumps after exited scopes drop. Taking the work prevents defers
        // from running twice as the enclosing structured blocks return.
        for index in (depth..self.scopes.len()).rev() {
            let exits = std::mem::take(&mut self.scopes[index]);
            for exit in exits.into_iter().rev() {
                match exit {
                    Exit::Drop(local) => {
                        self.drop_reads(local, self.body.local(local).span);
                        let span = self.body.local(local).span;
                        self.local_dropped(local, span, &mut Value::default());
                        self.kill(Place::local(local), span, KillKind::Drop);
                        self.state.remove(&local);
                    }
                    Exit::Defer(stmt) => self.deferred(stmt),
                }
            }
            // A jump out of a region's block releases the region too, after its drops and
            // defers: the region is declared first in its block, so it ends last.
            let released = self
                .regions
                .as_ref()
                .and_then(|r| r.active.iter().find(|(_, f)| **f == index).map(|(b, _)| *b));
            if let Some(block) = released {
                // `n.push(x or return 0)`: the receiver held for the call the jump abandons
                // dies with the jump, and is not something that outlives the region. What
                // was held before the block began is still live (T-0138).
                let held = self
                    .regions
                    .as_ref()
                    .and_then(|r| r.active_held.get(&block).copied())
                    .unwrap_or(self.held.len());
                self.region_end(block, index, None, held);
            }
        }
    }

    fn expr(&mut self, id: ExprId) -> Value {
        let mut value = self.expr_inner(id);
        if self.live {
            self.made_here(id, &mut value);
            if self.homes.as_ref().is_some_and(|h| h.left.is_some())
                && matches!(self.body.expr(id).kind, hir::ExprKind::Call { .. })
                && super::points(self.body.ty(id))
                && !value.unknown
            {
                let into = value.views.iter().chain(&value.places);
                let into = into.map(|o| self.canonical(o.clone()).target.local).collect();
                self.homes.as_mut().unwrap().returned_into.insert(id, into);
            }
            if !self.shared.is_empty() || !self.passes.is_empty() {
                let w = self.assumed.writes.as_ref();
                let w = w.map(|w| w.expr_of(self.table, self.res, self.body, id));
                self.writes_end(w.unwrap_or_default(), self.body.expr(id).span, &mut value);
            }
            if let Some(tys) = self.drops.as_ref().and_then(|d| d.after.get(&id)).cloned() {
                self.dropped(&tys, self.body.expr(id).span, &mut value);
            }
        }
        value
    }

    fn expr_inner(&mut self, id: ExprId) -> Value {
        if !self.live {
            return Value::default();
        }
        if self.discarded.take() != Some(id) {
            self.takes_value_of(id);
        }
        let node = self.body.expr(id).clone();
        let mut value = match node.kind {
            hir::ExprKind::Local(local) => {
                let mut value = self.state.get(&local).cloned().unwrap_or_default();
                self.pass_read(local, &value, node.span);
                if let Some(places) = self.elements.get(&local) {
                    value.places = places.clone();
                } else if matches!(node.ty, Ty::Ref { .. })
                    || self.body.local(local).name == "self"
                {
                    value.places = value.views.clone();
                } else {
                    value.places = vec![Origin::at(Place::local(local))];
                }
                self.read(&value, node.span);
                value
            }
            hir::ExprKind::Ref { place, mutable, .. } => {
                let value = self.expr(place);
                // Lent as `&mut`, a container may have an element taken out where the walk
                // cannot see it, so what was stored into it is lost (T-0145): unless it is
                // lent to a call whose clauses say all that leaves (D-0097).
                let kept = self.regions.as_ref().is_some_and(|r| r.lend_kept.contains(&id));
                if mutable && !kept {
                    self.lend(place, node.span);
                }
                // A reference to a temporary view struct has no place to point at; it
                // stands for what the temporary views, which is all a result given it may
                // be in (spec §6.7, D-0093).
                let place_ty = self.body.ty(place);
                let pointee_views = super::points(place_ty) || self.table.placed_as_view(place_ty);
                if pointee_views {
                    self.pointees.insert(id, value.views.clone());
                }
                let held = match self.body.held.iter().any(|(e, _)| *e == id) {
                    true => value.held_views(),
                    false => Vec::new(),
                };
                let views = if value.places.is_empty() && self.table.placed_as_view(place_ty) {
                    value.views
                } else if !mutable
                    && self.table.placed_as_view(place_ty)
                    && !self.element_of_container(place)
                {
                    // `&look`, a view struct or a slice in a local: whoever is given it reaches
                    // what it views, as well as the local itself, so a call killing `xs`
                    // cannot be given `&look` of `Look(&xs)` beside `&mut xs` (§6.7, T-0276).
                    let mut views = value.places;
                    for origin in value.views {
                        if !views.contains(&origin) {
                            views.push(origin);
                        }
                    }
                    views
                } else {
                    value.places
                };
                // A temporary `&` holds, `&make()`, dies as its block ends, as a local
                // declared there would: a view of it kept past that is dangling (T-0767).
                let mut views = views;
                views.extend(self.temporary_holding(id, &held));
                // Any other reference to a value that holds no view is a formatting macro's
                // argument, whose value lasts as long as its statement does and is never kept
                // (spec §6.5, §12.9).
                let exact =
                    views.is_empty() && !value.unknown && (value.exact || self.in_object(place));
                Value { views, unknown: value.unknown, exact, ..Value::default() }
            }
            hir::ExprKind::Deref(inner) => {
                let value = self.expr(inner);
                // `*&x` is `x`, and when `x` is itself a view, what it views is what the
                // result views: `f(&mut xs, &xs[0..1])` gives `f` a slice into `xs@items`
                // (spec §6.7, T-0276).
                let mut views = self.pointees.remove(&inner).unwrap_or_default();
                // A view read out of a list of views points where what the list holds does
                // (T-0313): `parts[0]` of a `List<&str>` into the text, not the list.
                if views.is_empty() {
                    let holders: Vec<LocalId> = value
                        .views
                        .iter()
                        .map(|o| o.target.local)
                        .filter(|l| self.is_view_holder(*l))
                        .collect();
                    views = self.held_views(&holders);
                }
                // And out of an array of views, by a reference to one: `for &x in [s.as_str()]`.
                let through = matches!(self.body.expr(inner).kind, hir::ExprKind::Local(l)
                    if self.stands_for_views.contains(&l));
                if through && self.is_view(&node.ty) {
                    views = value.views.clone();
                }
                if views.is_empty() && self.is_view(&node.ty) {
                    let element = |o: &&Origin| {
                        o.target.steps.iter().any(|s| matches!(s, Step::Element(_) | Step::Elements))
                    };
                    for held in value.views.iter().filter(element).filter_map(|o| self.kept_in(o)) {
                        for o in held {
                            if !views.contains(&o) {
                                views.push(o);
                            }
                        }
                    }
                }
                Value { places: value.views, views, unknown: value.unknown, ..Value::default() }
            }
            hir::ExprKind::Field { base, index } => self.field(base, index),
            hir::ExprKind::TupleIndex { .. } => {
                let value = self.tuple_part(id);
                self.read(&value, node.span);
                value
            }
            hir::ExprKind::Index { base, index } => {
                let value = self.expr(base);
                let at = self.expr(index);
                self.sink(index, &at, Refusal::Unfollowed("used as an index"));
                let places = if matches!(self.body.expr(index).kind, hir::ExprKind::FieldIndex(_))
                {
                    let part = Step::Part(super::Index::Walked);
                    let whole = self.targets(base, &value);
                    whole.iter().map(|o| self.canonical(o.field(part.clone()))).collect()
                } else {
                    let key = self.index_key(index);
                    self.index_origins_at(base, &value, key, node.span)
                };
                // A view read out of an array points where the array's do, not into it.
                let mut views: Vec<Origin> = Vec::new();
                for held in places.iter().filter_map(|o| self.kept_in(o)).flatten() {
                    if !views.contains(&held) {
                        views.push(held);
                    }
                }
                // An array made where it is indexed, `[s.as_str(), "c"][0]`, is in no place, and
                // the element points where the array's do all the same.
                if places.is_empty() && matches!(self.body.ty(base), Ty::Array { .. }) {
                    views = value.held_views();
                }
                if matches!(node.ty, Ty::Ref { .. })
                    || (!views.is_empty() && !self.is_view(&node.ty))
                {
                    views.clear();
                }
                Value { places, views, unknown: value.unknown, ..Value::default() }
            }
            hir::ExprKind::SliceRange { base, start, end } => {
                let value = self.expr(base);
                for end in [start, end].into_iter().flatten() {
                    self.expr(end);
                }
                let mut views = self.targets(base, &value);
                views.extend(self.temporary_holding(id, &value.held_views()));
                let exact = views.is_empty() && !value.unknown && self.in_object(base);
                Value { views, unknown: value.unknown, exact, ..Value::default() }
            }
            hir::ExprKind::DataPtr(base) => {
                let value = self.expr(base);
                Value {
                    views: self.targets(base, &value),
                    unknown: value.unknown,
                    ..Value::default()
                }
            }
            hir::ExprKind::Len(base) => {
                self.expr(base);
                Value::default()
            }
            // A pack's tuple passed on as its elements: what it holds is what they hold
            // (spec §8.7).
            hir::ExprKind::Spread { base: inner, .. } => self.expr(inner),
            // A pattern over a pack: its tuple, then the pattern, whose value is what the
            // expansion holds.
            hir::ExprKind::Expand { over, elem, pattern, .. } => {
                // Each tuple walked: a pattern that takes the element took the tuple, and has
                // nothing in place.
                for (o, el) in over.iter().zip(&elem) {
                    let moved = matches!(self.body.expr(*o).kind, hir::ExprKind::Move(_));
                    let tuple = self.expr(*o);
                    if !moved {
                        self.elements.insert(*el, tuple.places.clone());
                        self.state.insert(*el, tuple);
                    }
                }
                let value = self.expr(pattern);
                for el in &elem {
                    self.elements.remove(el);
                    self.state.remove(el);
                }
                value
            }
            hir::ExprKind::Move(inner) => {
                let mut value = self.expr(inner);
                // What a call of a `parallel` block is given by value: the place it was moved
                // out of, which it writes (spec §22.3).
                if self.parallel.is_some() {
                    let from = match self.body.expr(inner).kind {
                        hir::ExprKind::Local(local) => vec![Origin::at(Place::local(local))],
                        _ => value.places.clone(),
                    };
                    self.moved_from.insert(id, from);
                }
                if let hir::ExprKind::Local(local) = self.body.expr(inner).kind {
                    self.kill(Place::local(local), node.span, KillKind::Move);
                    // Moved out, it is not dropped here: its views went with the value.
                    self.state.remove(&local);
                } else {
                    self.kill_places(&value.places, node.span, KillKind::Move);
                    // A part of a value nothing holds, `make().name`, has no place to end.
                    if value.places.is_empty() && self.body.part_of_temporary(inner).is_none() {
                        self.incomplete(node.span, "a move out of unknown storage");
                    }
                }
                // The moved value's owned storage gets a new home. Views into its
                // source are dead; preserving move-destination provenance is a later
                // placement concern. Moving a reference still copies its provenance.
                value.places.clear();
                value
            }
            hir::ExprKind::Call { callee, args } => {
                let mut value = self.call(&callee, &args, id);
                for site in std::mem::take(&mut self.contents) {
                    if !value.owned.contains(&site) {
                        value.owned.push(site);
                    }
                }
                self.region_site(id, value)
            }
            hir::ExprKind::Block(block) => self.block(block),
            hir::ExprKind::If { cond, then, else_branch } => {
                self.expr(cond);
                if !self.live {
                    return Value::default();
                }
                self.branches(&[Some(then), else_branch])
            }
            hir::ExprKind::IfLet { binding, operand, then, else_branch } => {
                let value = self.expr(operand);
                if !self.live {
                    return Value::default();
                }
                // The same conversion as `or`, in every binding form: `&v` and `&mut v` refer
                // to the pointee, and `v` reads through the pointer (spec §5.2, T-0126).
                if super::or_pointer(self.body.ty(operand))
                    && self.unsafe_depth == 0
                    && !self.vouched(operand)
                    && !self.tied_pointer(&value)
                {
                    let at = self.body.expr(operand).span;
                    self.result.untied_conversions.push((at, at));
                }
                // `if let &v = opt` refers to the payload where it lives (§9); `if let v`
                // copies it out, and `if let &v = ptr` is the pointee, as the value is.
                let bound = match self.body.ty(operand).peeled_refs() {
                    Ty::Optional(inner)
                        if matches!(self.body.local(binding).ty, Ty::Ref { .. })
                            && self.body.local(binding).ty != **inner =>
                    {
                        self.payload_ref(operand, &value)
                    }
                    _ => self.unwrapped(operand, value, node.span),
                };
                let bound = self.passed(operand, bound);
                self.bind(binding, bound);
                let mut value = self.branches(&[Some(then), else_branch]);
                self.local_dropped(binding, node.span, &mut value);
                // A guarded `if let` is a C++ block of its own, so its guard, and the
                // reference it keeps valid, end with it (T-0002).
                self.guard_watch.retain(|w| w.guard != operand);
                value
            }
            hir::ExprKind::Switch { subject, arms, default } => {
                let value = self.expr(subject);
                if !self.live {
                    return Value::default();
                }
                let skips = self.body.switch_may_skip(subject, &arms, default);
                let mut blocks = Vec::new();
                for arm in arms {
                    if let Some(binding) = arm.binding {
                        // `case Circle(&c)` refers to the payload; `case Circle(c)` is a
                        // copy, whose own views `bind` cannot follow yet.
                        let bound = if matches!(self.body.local(binding).ty, Ty::Ref { .. }) {
                            self.payload_ref(subject, &value)
                        } else {
                            Value { unknown: value.unknown, ..Value::default() }
                        };
                        self.bind(binding, bound);
                    }
                    blocks.push(Some(arm.body));
                }
                if let Some(default) = default {
                    blocks.push(Some(default));
                }
                // No arm has to match: what follows is reached with nothing done (T-0786).
                if skips {
                    blocks.push(None);
                }
                self.branches(&blocks)
            }
            hir::ExprKind::Or { operand, clause } => {
                let value = self.expr(operand);
                if !self.live {
                    return Value::default();
                }
                // Only a tied pointer becomes a reference safely; an untied one is the
                // programmer's word, in `unsafe` (spec §5.2, D-0093 point 11).
                if super::or_pointer(self.body.ty(operand))
                    && self.unsafe_depth == 0
                    && !self.vouched(operand)
                    && !self.tied_pointer(&value)
                {
                    self.result.untied_conversions.push((self.body.expr(operand).span, node.span));
                }
                let mut value = self.unwrapped(operand, value, node.span);
                let entry = self.state.clone();
                let held_entry = self.held.clone();
                let scope_entry = self.scopes.clone();
                // A failed call's error is built where its result is (T-0617), and `{ e -> … }`
                // binds that memory. `or return` hands the error on with its message copied
                // into the result placement when the call was placed anywhere else, so the
                // call is checked as its value is used.
                let error = matches!(self.body.ty(operand), Ty::Fallible(_));
                let fallback = match clause {
                    hir::OrClause::Value(e) => self.on_its_own(e),
                    hir::OrClause::Block { binding, body } => {
                        if let Some(binding) = binding {
                            let owned = if error { value.owned.clone() } else { Vec::new() };
                            self.bind(binding, Value { owned, ..Value::default() });
                        }
                        self.block(body)
                    }
                    hir::OrClause::Ignore | hir::OrClause::Unreachable => Value::default(),
                };
                // A value that owns nothing carries none of the error's memory on.
                if let Ty::Fallible(inner) = self.body.ty(operand) {
                    if !crate::placement::keeps_allocator(self.table, self.res, inner) {
                        value.owned.clear();
                    }
                }
                if self.live {
                    merge_value(&mut value, &fallback);
                    merge_state(&mut self.state, &entry);
                    merge_held(&mut self.held, &held_entry);
                } else {
                    self.state = entry;
                    self.held = held_entry;
                    self.scopes = scope_entry;
                    self.live = true;
                }
                value
            }
            hir::ExprKind::Return(value) => {
                let held_start = self.held.len();
                // A local returned as it is moves to the caller there (spec §6.4).
                let given = value.and_then(|v| match self.body.expr(v).kind {
                    hir::ExprKind::Local(l) if !self.body.is_clone(v) => Some(l),
                    _ => None,
                });
                let given = given.filter(|l| {
                    let ty = &self.body.local(*l).ty;
                    !matches!(ty, Ty::Ref { .. }) && !self.table.plain(ty)
                });
                if let Some(returned_id) = value {
                    let returned_ty = self.body.ty(returned_id).clone();
                    let value = self.expr(returned_id);
                    // `return x` moves a local, copyable or not, so a local returned is
                    // never a copy here, but for one returned as `x.clone()` (T-0895).
                    let moved = !self.body.is_clone(returned_id)
                        && matches!(self.body.expr(returned_id).kind, hir::ExprKind::Local(_));
                    let kept = if moved {
                        value.all_owned()
                    } else {
                        self.passed(returned_id, value.clone()).all_owned()
                    };
                    // What is in the result placement is where the caller wants it.
                    let kept: Vec<usize> = match &self.regions {
                        Some(r) => kept.into_iter().filter(|s| !r.results[*s]).collect(),
                        None => kept,
                    };
                    self.refuse(&kept, Refusal::Returned, node.span);
                    if let Some(h) = &mut self.homes {
                        h.returned.extend(kept.iter().map(|s| (*s, node.span)));
                    }
                    // A tuple hands out the views in its parts as well.
                    let returned = value.held_views();
                    // Scope-exit kills are applied below; returning a view of a local
                    // must be diagnosed before that local disappears from the state.
                    for origin in &returned {
                        // A static outlives every call; a view of one is checked against
                        // the result's `in` below, as any other (spec §6.7).
                        if super::static_of(origin.target.local).is_some() {
                            continue;
                        }
                        let local = self.body.local(origin.target.local);
                        let caller_owned = self.body.params.contains(&origin.target.local)
                            && (super::points(&local.ty)
                                || local.name == "self"
                                || self.table.placed_as_view(&local.ty));
                        if !caller_owned {
                            let killed = BodyKill {
                                place: Place::local(origin.target.local),
                                span: node.span,
                                kind: KillKind::Drop,
                            };
                            if self.reported.insert(node.span) {
                                self.result.invalid_uses.push(InvalidUse {
                                    span: node.span,
                                    tie: origin.tie.clone(),
                                    next_pass: false,
                                    by_drop: false,
                                    unsaid: None,
                                    killed,
                                });
                            }
                        }
                    }
                    if !self.reported.contains(&node.span) {
                        match &self.expected_return {
                            ReturnTie::Explicit(_) | ReturnTie::Elided(_) => {
                                let expected = self.expected_return.places();
                                let exact = |i: usize| self.expected_exact.get(i) == Some(&true);
                                // A result in a view struct whole is in what it views, so
                                // its own storage is not covered by it (D-0093).
                                let covered = |p: &Place| {
                                    expected.iter().enumerate().any(|(i, e)| {
                                        !exact(i)
                                            && e.contains(p)
                                            && !(e.steps.is_empty()
                                                && self.own_storage(p, &returned_ty))
                                    })
                                };
                                // A place held to its own bytes covers a view inside them,
                                // and not one in what it owns behind a pointer, nor in a
                                // part of it whose bytes change under a kill of that part (a
                                // payload, a short string's text), nor one that may be
                                // anywhere under somewhere (T-0460).
                                let own = |e: &Place, p: &Place| {
                                    e.contains(p) && !p.past(e).contains(&Step::Storage)
                                };
                                // A view anywhere under a place fits only when that place is
                                // the one named and owns nothing, so anywhere in it is in its
                                // own bytes: a short string's text, `in s.name@text`.
                                let fits = |o: &Origin| {
                                    expected.iter().enumerate().any(|(i, e)| {
                                        if !exact(i) {
                                            return false;
                                        }
                                        if o.anywhere() {
                                            return o.target.covers(e)
                                                && e.covers(&o.target)
                                                && self.expected_plain.get(i) == Some(&true);
                                        }
                                        // Or what holds it: a view inside an element dies with
                                        // the storage the element is in too, which is above.
                                        let tied = own(e, &o.tie)
                                            || (own(e, &o.target)
                                                && o.tie.local == e.local
                                                && o.tie.steps.last() == Some(&Step::Storage)
                                                && !e.covers(&o.tie));
                                        tied && o.payload.as_ref().is_none_or(|p| p.whole.covers(e))
                                    })
                                };
                                // Spelt as the ties that name them, as the signature's
                                // `in` is: `self.m_books[*]` is `self[*]` (§6.7).
                                let views: Vec<Origin> =
                                    value.views.iter().map(|o| self.canonical(o.clone())).collect();
                                // Each view held to its own bytes must fit them itself: the
                                // element a short string's text is in does not excuse the text.
                                // But an element itself, read through a call, is at once at the
                                // element and tied to the array it is in: it is in the array's
                                // own bytes when that tie fits. A part of it, its text, is not.
                                let element = |o: &Origin| {
                                    o.tie == o.target
                                        && matches!(
                                            o.target.steps.last(),
                                            Some(Step::Element(_) | Step::Elements)
                                        )
                                        && views.iter().any(|other| {
                                            other.target == o.target
                                                && other.tie.steps.last() == Some(&Step::Storage)
                                                && fits(other)
                                        })
                                };
                                if let Some(origin) = views.iter().find(|o| {
                                    !fits(o)
                                        && !element(o)
                                        && !views.iter().any(|other| {
                                            other.target == o.target
                                                && (covered(&other.tie) || covered(&other.target))
                                        })
                                }) {
                                    self.result.invalid_returns.push(InvalidReturn {
                                        span: node.span,
                                        expected: expected.to_vec(),
                                        expected_anywhere: self.expected_anywhere.clone(),
                                        actual: origin.tie.clone(),
                                        anywhere: origin.anywhere(),
                                    });
                                    self.reported.insert(node.span);
                                }
                                for o in &views {
                                    if !self.result.returned.contains(&o.tie) {
                                        self.result.returned.push(o.tie.clone());
                                    }
                                    if o.broad && !self.result.returned_anywhere.contains(&o.tie) {
                                        self.result.returned_anywhere.push(o.tie.clone());
                                    }
                                    if let Some(called) = o.unsaid.map(|i| &self.unsaid[i as usize])
                                    {
                                        if !self.result.returned_unsaid.contains(called) {
                                            self.result.returned_unsaid.push(called.clone());
                                        }
                                    }
                                }
                                if value.unknown {
                                    // A pointer whose tie is unknown, returned under one,
                                    // would make it look tied to the caller: an untied one
                                    // laundered into a safe `or` (T-0114).
                                    let untied = super::or_pointer(&returned_ty)
                                        && self.unsafe_depth == 0
                                        && !self.vouched(returned_id);
                                    if untied {
                                        let at = self.body.expr(returned_id).span;
                                        self.result.untied_returns.push((node.span, at));
                                    }
                                    // `return unsafe { … }` vouches for what it returns, and an
                                    // untied one is refused already (DZ0419): one error a place.
                                    let vouched = self.vouched(returned_id) || untied;
                                    self.unsafe_depth += u32::from(vouched);
                                    self.unchecked(
                                        node.span,
                                        "the returned view's provenance is unknown",
                                    );
                                    self.unsafe_depth -= u32::from(vouched);
                                }
                            }
                            ReturnTie::Unknown if !returned.is_empty() => self.unchecked(
                                node.span,
                                "the returned view has no unambiguous declared tie",
                            ),
                            _ => {}
                        }
                    }
                    // A result returned by value moves out before the locals drop; only
                    // its views must survive the drops and defers that follow.
                    self.held.push(value.held());
                }
                let outer = std::mem::replace(&mut self.returning, given.map(|l| (l, node.span)));
                self.unwind(0);
                self.returning = outer;
                for value in self.held.split_off(held_start) {
                    self.read(&value, node.span);
                }
                self.live = false;
                Value::default()
            }
            hir::ExprKind::Break(label) | hir::ExprKind::Continue(label) => {
                let target = label
                    .and_then(|label| self.loops.iter().rposition(|l| l.label == Some(label)))
                    .or_else(|| self.loops.len().checked_sub(1));
                if let Some(target) = target {
                    let depth = self.loops[target].scope_depth;
                    self.unwind(depth);
                    let state = self.state.clone();
                    if matches!(node.kind, hir::ExprKind::Break(_)) {
                        self.loops[target].breaks.push((state, self.held.clone()));
                    } else {
                        self.loops[target].continues.push((state, self.held.clone()));
                    }
                }
                self.live = false;
                Value::default()
            }
            hir::ExprKind::Guarded { guard, init: init_expr, value } => {
                if let Some(rc) = self.rc_guard_writes.get(&id).cloned() {
                    self.pass_writes_handle(rc, self.body.expr(id).span, false);
                }
                let handle = self.box_handle(init_expr);
                // A guard on an `Rc` is watched for the rest of its block: if nothing there
                // kills the handle's place, the handle's own count is enough (T-0002).
                self.guards_seen.insert(id);
                match self.rc_handle(init_expr) {
                    Some(places) => self.guard_watch.push(GuardWatch {
                        guard: id,
                        handle: places,
                        depth: self.scopes.len(),
                    }),
                    None => {
                        self.guards_kept.insert(id);
                    }
                }
                let init = self.expr(init_expr);
                if self.drops.is_some() {
                    self.guards_open.push((guard, self.scopes.len(), self.written.len()));
                }
                self.sink(init_expr, &init, Refusal::Unfollowed("held by a guard"));
                self.bind(guard, init.without_owned());
                let mut target = self.expr(value);
                if let Some(views) = handle {
                    // A `Box`'s value is in the box (D-0094 point 3): writing, emptying or
                    // moving the box ends it, as assigning a `String` ends its text.
                    target.views = views;
                    target.unknown = false;
                } else if let Some(root) = self.shared_root(guard) {
                    // Any two `Rc<T>`s may share one value, so every one's is one place: the
                    // value, `@value`, kept by its allocation, as a `Box`'s is (D-0094 point
                    // 3). Taken as the guard's `ptr()`, a call's result with no `in`, it was
                    // anywhere in the guard, so a kill of one field, `n.name.push_str(…)`,
                    // ended every view into the value (T-0395).
                    // Where the handle's birthplaces are known, each one's value is an element
                    // of its own under the root, apart from every other's (T-0543).
                    let value_steps: Vec<Step> = match self.births() {
                        Some(b) => {
                            let born = b.local(self.body, guard);
                            self.shared_births.entry(root).or_default().union(&born);
                            born.iter().map(birth_step).collect()
                        }
                        None => vec![Step::Elements],
                    };
                    // A path from the guard is a path into its value: under each birthplace's
                    // element where they are known, under the root where they are not.
                    let births_known = self.births().is_some();
                    let mut views = Vec::new();
                    for origin in std::mem::take(&mut target.views) {
                        if origin.target.local == guard && origin.anywhere() {
                            let at = Place::local(root);
                            for step in &value_steps {
                                let mut o = origin.clone();
                                o.tie = at.followed_by(&[Step::Storage]);
                                o.target = at.followed_by(&[Step::Storage, step.clone()]);
                                o.broad = false;
                                views.push(o);
                            }
                            continue;
                        }
                        if births_known
                            && (origin.target.local == guard || origin.tie.local == guard)
                        {
                            let under = |p: &Place, step: &Step| {
                                if p.local != guard {
                                    return p.clone();
                                }
                                let at = Place::local(root).followed_by(&[Step::Storage, step.clone()]);
                                at.followed_by(&p.steps)
                            };
                            for step in &value_steps {
                                let mut o = origin.clone();
                                o.target = under(&origin.target, step);
                                o.tie = under(&origin.tie, step);
                                views.push(o);
                            }
                            continue;
                        }
                        let mut o = origin;
                        if o.target.local == guard {
                            o.target.local = root;
                        }
                        if o.tie.local == guard {
                            o.tie.local = root;
                        }
                        views.push(o);
                    }
                    target.views = views;
                }
                target
            }
            hir::ExprKind::Formatted { args, params, body } => {
                for (arg, param) in args.into_iter().zip(params) {
                    let value = self.expr(arg);
                    // The macro's body is a C++ lambda its arguments are passed to by value.
                    self.sink(arg, &value, Refusal::Passed(id));
                    self.bind(param, value.without_owned());
                }
                self.block(body)
            }
            hir::ExprKind::Unary { operand, .. } => {
                let value = self.expr(operand);
                self.sink(operand, &value, Refusal::Unfollowed("used by an operator"));
                Value::default()
            }
            hir::ExprKind::Cast { operand, explicit } => {
                let value = self.expr(operand);
                // The checker dropping `mut`, or a `str` read as its bytes, is the same
                // memory. A pointer made by a cast is unchecked, as §6.7 says: written
                // `as`, it is `unsafe`, and it is how a body keeps the old allocation
                // while it moves the elements out of it.
                let same = pointee(&node.ty).is_some_and(|to| {
                    pointee(self.body.ty(operand)).is_some_and(|from| from == to)
                });
                let made = explicit && matches!(node.ty, Ty::Ptr { .. } | Ty::OwnPtr { .. });
                // A number made from what a reference refers to is a copy of it, no view:
                // `xs[i] as usize`, where `xs[i]` is `index`'s `&T` (§11.2).
                if matches!(node.ty, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char) {
                    return Value::default();
                }
                if super::points(&node.ty) && (!same || made) {
                    Value { unknown: true, ..Value::default() }
                } else {
                    value
                }
            }
            hir::ExprKind::Binary { op, lhs, rhs } => {
                let left = self.expr(lhs);
                // What is compared is read and dropped, and goes nowhere.
                let compared = self.homes.is_some() && node.ty == Ty::Bool;
                if !compared { self.sink(lhs, &left, Refusal::Unfollowed("used by an operator")); }
                if !self.live {
                    return Value::default();
                }
                if matches!(op, hir::BinaryOp::And | hir::BinaryOp::Or) {
                    let entry = self.state.clone();
                    let held_entry = self.held.clone();
                    let scope_entry = self.scopes.clone();
                    let right = self.on_its_own(rhs);
                    if !compared { self.sink(rhs, &right, Refusal::Unfollowed("used by an operator")); }
                    if self.live {
                        merge_state(&mut self.state, &entry);
                        merge_held(&mut self.held, &held_entry);
                    } else {
                        self.state = entry;
                        self.held = held_entry;
                        self.scopes = scope_entry;
                        self.live = true;
                    }
                } else {
                    let right = self.expr(rhs);
                    if !compared { self.sink(rhs, &right, Refusal::Unfollowed("used by an operator")); }
                }
                Value::default()
            }
            hir::ExprKind::Range { start, end, .. } => {
                for e in [start, end].into_iter().flatten() {
                    let value = self.expr(e);
                    self.sink(e, &value, Refusal::Unfollowed("used by an operator"));
                }
                Value::default()
            }
            hir::ExprKind::StructLit { fields, .. }
            | hir::ExprKind::UnionVariant { payload: fields, .. } => {
                // The struct holds what is moved into it, region and all, and the views in
                // it: `Pair{ a: &b, b: &c }` is in `b` and `c`.
                let mut parts = Vec::new();
                for e in fields.into_iter().flatten() {
                    let value = self.expr(e);
                    parts.push((e, value));
                }
                // A literal whose omitted fields' defaults allocate is a site of its own,
                // as a call is: the defaults are built in its placement (T-0398).
                let value = self.aggregate(&node.ty, parts, node.span);
                self.region_site(id, value)
            }
            hir::ExprKind::Tuple(parts) => {
                // Each part is held while the next is evaluated, as a call's arguments
                // are, so a kill in a later part ends a view in an earlier one.
                let held_start = self.held.len();
                let mut exact = true;
                for e in parts {
                    let value = self.expr(e);
                    let value = self.passed(e, value);
                    exact &= self.followed(e, &value) && value.held_views().is_empty();
                    self.held.push(value.held());
                }
                let parts = self.held.split_off(held_start);
                if !self.live {
                    return Value::default();
                }
                Value { parts, exact, ..Value::default() }
            }
            // A closure is in every view its captures are, taken as one (spec §7.8).
            hir::ExprKind::Closure { env, index } => {
                let mut values = Vec::new();
                for e in env {
                    let value = self.expr(e);
                    values.push((e, value));
                }
                if self.asks_threads() {
                    let parent = Box::new(self.body.owner.clone());
                    let target = Target::Body(BodyOwner::Closure { parent, index });
                    for (i, (_, v)) in values.iter().enumerate() {
                        self.given(&target, At::Capture(i), &v.held_views(), node.span);
                    }
                }
                self.closure_envs.insert(id, values.clone());
                self.aggregate(&node.ty, values, node.span)
            }
            hir::ExprKind::ArrayLit(parts) => {
                // An array is in every view its elements hold, taken as one: a kill of what
                // any element views ends the whole array.
                let mut values = Vec::new();
                for e in parts {
                    let value = self.expr(e);
                    values.push((e, value));
                }
                self.aggregate(&node.ty, values, node.span)
            }
            // A constant array computed where it is used is a temporary there, and what a
            // slice of it views (T-0769). Any other constant is a value no view is in.
            hir::ExprKind::Const(_) | hir::ExprKind::AssocConst { .. } => match self.temporary(id) {
                Some(at) => Value { places: vec![at], ..Value::default() },
                None => Value {
                    exact: matches!(node.kind, hir::ExprKind::Const(_))
                        || matches!(node.ty, Ty::Slice { mutable: false, .. } | Ty::ConstSlice(_))
                        || self.in_object(id),
                    ..Value::default()
                },
            },
            hir::ExprKind::Int(_)
            | hir::ExprKind::Float(_)
            | hir::ExprKind::Bool(_)
            | hir::ExprKind::Char(_)
            | hir::ExprKind::Str(_)
            | hir::ExprKind::Null
            | hir::ExprKind::NoneOpt
            // `typeof<T>()`: an index into the compiler's static table (spec §13.1).
            | hir::ExprKind::Reflect { .. }
            // `#for`'s condition, its field as an index, and the field's name, which is a
            // literal (spec §13.6).
            | hir::ExprKind::Fields { .. }
            | hir::ExprKind::FieldIndex(_)
            | hir::ExprKind::FieldName(_)
            // A function or method named as a value captures nothing, so it views nothing:
            // `xs.filter(standing)`'s result is in `xs` alone (spec §7.8, T-0448).
            | hir::ExprKind::FnItem { .. }
            | hir::ExprKind::MethodItem { .. } => Value { exact: true, ..Value::default() },
            hir::ExprKind::Builtin { name, args } | hir::ExprKind::Intrinsic { name, args } => {
                // `error(…)` fails with the `Error` the checker built: its value is that
                // error's, which the `return` it is in hands to the caller (T-0617).
                if let ("error", [value_expr]) = (name.as_str(), args.as_slice()) {
                    let value = self.expr(*value_expr);
                    return self.passed(*value_expr, value);
                }
                // In the homes walk, `construct(dst, value)` stores `value`'s memory under
                // `dst`, as an assignment does, and `move_out(src)`'s value is in what `src`
                // is under: how `std`'s containers keep and hand back an element (D-0097).
                if self.homes.is_some() {
                    match (name.as_str(), args.as_slice()) {
                        ("construct", [dst, value_expr]) => {
                            let value = self.expr(*value_expr);
                            let owned = self.passed(*value_expr, value).all_owned();
                            self.expr(*dst);
                            self.homes_give(&owned, *dst, node.span);
                            return Value::default();
                        }
                        ("move_out", [src]) => {
                            let place = self.expr(*src);
                            self.kill_places(&place.places, node.span, KillKind::Drop);
                            let owned = self.homes_under(*src);
                            return Value { owned, ..Value::default() };
                        }
                        _ => {}
                    }
                }
                let mut first = Value::default();
                let dst = args.first().copied();
                for (i, arg) in args.into_iter().enumerate() {
                    let value = self.expr(arg);
                    // `construct(dst, …)`, `destroy(dst)` and `move_out(dst)` act on `dst`
                    // in place; anything else given to a builtin may be kept by it.
                    let in_place =
                        i == 0 && matches!(name.as_str(), "construct" | "destroy" | "move_out");
                    if !in_place {
                        self.sink(arg, &value, Refusal::Passed(id));
                    }
                    if i == 0 && name == "move_out" && self.move_element_out(&value.places, node.span) {
                    } else if i == 0 && matches!(name.as_str(), "destroy" | "move_out") {
                        self.kill_places(&value.places, node.span, KillKind::Drop);
                        if value.places.is_empty() {
                            self.incomplete(node.span, "destruction through unknown storage");
                        }
                    }
                    if i == 0 {
                        first = value;
                    }
                }
                if let ("construct", Some(dst)) = (name.as_str(), dst) {
                    self.put_element_back(dst, &first.places);
                }
                // `str::from_utf8(bytes)` is the bytes, as text: it views what they view.
                if name == "str_from_utf8" {
                    return Value {
                        views: first.held_views(),
                        unknown: first.unknown,
                        ..Value::default()
                    };
                }
                // A type's description is static storage the compiler writes, for the whole
                // run (spec §13.1): nothing a body does ends it.
                if name == "dz_type_row" {
                    return Value { exact: true, ..Value::default() };
                }
                Value { unknown: super::points(&node.ty), ..Value::default() }
            }
            // A static is one place for the whole program, which a clause may name, so a
            // reference into it is checked like one into a parameter (§6.7, D-0094 point 7).
            // What a static holds that points elsewhere is not followed: it was stored with
            // nothing to say where.
            hir::ExprKind::Static(sym) => Value {
                places: vec![Origin::at(Place::local(super::static_local(sym)))],
                unknown: super::points(&node.ty) || super::contains_views(&node.ty, self.table),
                ..Value::default()
            },
            hir::ExprKind::DefaultArg(_) => {
                Value { unknown: super::points(&node.ty), ..Value::default() }
            }
            _ => Value::default(),
        };
        if matches!(node.ty, Ty::Never) {
            self.live = false;
        }
        if self.arrays_viewed.contains(&id) {
            for at in std::mem::take(&mut value.places) {
                if !value.views.contains(&at) {
                    value.views.push(at);
                }
            }
        }
        // A place expression of reference type denotes the pointee as well.
        if matches!(node.ty, Ty::Ref { .. }) && value.places.is_empty() {
            value.places = value.views.clone();
        }
        // A tuple whose parts were not followed (a parameter's, a field's) holds views
        // from anywhere, which a merge with one whose parts are known must not lose. One a
        // call returned is in the call's tie as a whole, and its views say so.
        let tuple = match &node.ty {
            Ty::Optional(inner) => matches!(**inner, Ty::Tuple(_)),
            ty => matches!(ty, Ty::Tuple(_)),
        };
        if tuple
            && value.parts.is_empty()
            && value.views.is_empty()
            && !value.exact
            && self.holds_views(&node.ty)
        {
            value.unknown = true;
        }
        // Exact means nothing a view of the value reaches can die: so never a value that owns
        // memory, a `String` say, which holds no view and frees its text when dropped.
        // A view struct with a `drop` needs one and owns nothing it views.
        if value.exact
            && self.table.needs_drop(node.ty.peeled_refs())
            && !super::points(&node.ty)
            && !self.table.placed_as_view(node.ty.peeled_refs())
        {
            value.exact = false;
        }
        value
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
/// variant may change. A plain value is overwritten in place (spec §6.7). An untied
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
                Some(ItemSig::Struct(s)) => {
                    s.drop.is_some()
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
/// Rust's `may_dangle`).
fn drop_reads_views(table: &TypeTable, ty: &Ty) -> bool {
    match ty {
        Ty::Named { sym, args } if table.view_by_args(*sym, args) => {
            args.iter().any(|a| table.needs_drop(a) && drop_reads_views(table, a))
        }
        _ => table.needs_drop(ty),
    }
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
pub(super) struct Signature {
    pub(super) sig: FnSig,
    module: ModuleId,
    pub(super) name: String,
    self_ty: Option<Ty>,
    pub(super) owner: Option<SymbolId>,
    /// With `owner` and `name`, the body a call of it runs.
    pub(super) which: Which,
    /// The canonical paths of `sig`'s clauses.
    known: super::Known,
}

impl Signature {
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

/// Whether no Dazzle code calls `body`: `main`, a `#[test]` or a `#[bench]`. Nothing outside
/// it holds a reference into a static, so what it kills there needs no clause (§6.7).
fn entry_point(body: &Body, table: &TypeTable, res: &Resolution) -> bool {
    let BodyOwner::Fn(sym) = body.owner else { return false };
    res.symbol(sym).name == "main" || table.tests.contains(&sym) || table.benches.contains(&sym)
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
fn sliced_args(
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

pub(super) fn call_signature(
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
                if table.is_view_struct(*owner) {
                    sig.to_mut().ret = body.ty(expression).clone();
                }
                sig
            },
            *owner,
            None,
            res.symbol(*owner).name.clone(),
            Vec::new(),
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
    })
}

/// Whether a kill rooted at a view taken by value ends memory it views rather than its own:
/// its path goes on through a field that points. The view moved, dropped or rebound whole
/// does not. A type this cannot look into, a `view` parameter's or a tuple's, may.
fn ends_viewed(body: &hir::Body, table: &TypeTable, kill: &BodyKill) -> bool {
    if kill.place.steps.is_empty() {
        return kill.kind == KillKind::Call;
    }
    let mut ty = super::root_ty(body, table, kill.place.local);
    for step in &kill.place.steps {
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
                Ty::Array { elem, .. } => (**elem).clone(),
                Ty::Named { .. } => return false,
                _ => return true,
            },
            Step::Part(super::Index::Walked) => return table.placed_as_view(&ty),
            Step::Storage | Step::Part(_) => return false,
        };
    }
    false
}

/// The step under an `Rc` root that stands for the value of the handles made at birthplace
/// `b` (T-0543): an element of its own, which no other birthplace's is.
fn birth_step(b: u32) -> Step {
    Step::Element(Index::Literal(i128::from(b)))
}
