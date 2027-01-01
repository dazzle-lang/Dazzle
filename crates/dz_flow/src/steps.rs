//! A body as a graph of simple instructions, for the reference checker (T-1390).
//!
//! The HIR says what was written; this says what runs, one small step at a time, with nothing
//! left out: every temporary has a name, every value that ends is ended by an instruction on each
//! way out, and a call no line shows (a loop's `next`, a default, a clone) is a call here. What
//! the C does is the truth of it (`dz_c`'s `lower/`), which is followed in the order things run.
//!
//! - [`Steps`] is one body: its [`Name`]s, its [`Block`]s, and where it starts.
//! - A [`Path`] is a place: a name and every [`Step`] to it, the memory each one enters included.
//! - An [`Instr`] is an [`Op`] and where in the source it came from.
//!
//! The files: `lower.rs` starts a body and holds what every other uses; `scopes.rs` ends what a
//! scope, a statement or a jump leaves; `values.rs` is each kind of expression; `places.rs` turns
//! one into a path; `calls.rs`, `coerce.rs`, `control.rs`, `loops.rs`, `stmts.rs` and
//! `literals.rs` are what they say; `packs.rs` is a pack's parts; `settle.rs` decides what each end does once every
//! move is known; `tidy.rs` drops what nothing reaches; `check.rs` says what must hold of the
//! result, and `print.rs` how it reads.
//!
//! What it leaves out, on purpose, since no reference can tell:
//!
//! - code no path reaches, after a `return` say;
//! - a read of a local that nothing else changes, where it is an index
//!   ([`Element::Name`] says which);
//! - the end of the storage of a name that nothing borrows, no path is indexed by, and that owns
//!   nothing.

mod calls;
pub mod check;
mod coerce;
mod control;
mod literals;
mod loops;
mod lower;
mod packs;
mod places;
pub mod print;
mod scopes;
mod settle;
mod stmts;
mod tidy;
pub mod ties;
mod types;
mod values;

use std::sync::Arc;

use dz_check::TypeTable;
use dz_hir::ty::Ty;
use dz_hir::{Body, BodyOwner, ExprId, Hir, LocalId, StmtId, TupleEnd};
use dz_resolve::{Resolution, SymbolId};
use dz_span::Span;

pub use types::step_type;

macro_rules! id {
    ($name:ident, $doc:literal) => {
        #[doc = $doc]
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
        pub struct $name(pub u32);
        impl $name {
            pub fn index(self) -> usize {
                self.0 as usize
            }
        }
    };
}

id!(NameId, "A name of one [`Steps`].");
id!(BlockId, "A block of one [`Steps`].");

/// One body, lowered. A closure's is one of its own, whose captures are its first parameters,
/// each a reference; so is a parameter's default.
#[derive(Clone, Debug)]
pub struct Steps {
    pub owner: BodyOwner,
    pub part: Part,
    pub names: Vec<Name>,
    pub blocks: Vec<Block>,
    pub entry: BlockId,
    /// Its parameters, in order, `self` first; a constructor's `self` is none, since it is a
    /// local the body builds and returns.
    pub params: Vec<NameId>,
    /// Each [`Step::Unknown`] and each value nothing describes, and why.
    pub unknown: Vec<(&'static str, Span)>,
}

/// Which of a [`Body`]'s expressions a [`Steps`] is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Body,
    /// The default of the parameter at this place, computed in a function of its own.
    ParamDefault(usize),
}

#[derive(Clone, Debug)]
pub struct Name {
    pub kind: NameKind,
    pub ty: Ty,
    pub span: Span,
    /// Whether the value it holds is dropped when it ends.
    pub owns: bool,
    /// Whether anything borrows its own storage, or a path is indexed by it: only such a name,
    /// or one that owns, has its end told.
    pub kept: bool,
    /// Whether a `return` moves it out with `defer`s still to run, which may read it where it
    /// was: what is returned is a copy of its bits, and nothing has ended (spec §10.5).
    pub handed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum NameKind {
    /// A `let`, a pattern's binding, or a constructor's `self`.
    Local(LocalId),
    /// `self` is one of type `&Self` or `&mut Self`, whatever the HIR's local says.
    Param(LocalId),
    Static(SymbolId),
    /// A constant that is one object for the whole program (`dz_check::storage`).
    Const(ExprId),
    /// A value known as the program is built, and that refers to nothing which ends: a number,
    /// a text's literal, `none`, a function. It has no instruction of its own.
    Literal(Option<i128>),
    /// Made here, and taken by the one instruction that uses it as an operand.
    Temp,
    /// Where a closure written here keeps what it captured: in the function's own frame, or in the
    /// pass's of a `parallel for`, whichever block it is written in, so it goes as that does.
    Captures,
}

/// A place: a root, and every step from it. No two spellings name one place, but through a
/// reference, whose own memory is not known here.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Path {
    pub root: NameId,
    pub steps: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    /// A struct's field, a base's among them, or a field of a union's payload.
    Field(Arc<str>),
    /// A member of a C union, or of an anonymous union in a C struct: it shares its memory with
    /// the others.
    Overlaid(Arc<str>),
    /// The field a `#for` is at, of the type it is there: any of them.
    AnyField(FieldTy),
    /// Part `n` of a tuple.
    Part(usize),
    /// A run of a tuple's parts, before a pack's length is known.
    Parts(End, End),
    /// Any one part of a pack, which a pattern is at.
    AnyPart,
    Element(Element),
    /// Some run of a sequence's elements, `xs[a..b]`: what a slice of an array views.
    Range,
    /// What a union's variant holds.
    Payload(usize),
    /// What a `T?` holds.
    Some,
    /// What a call that may fail gave.
    Ok,
    Error,
    /// Through a reference or a slice, into memory that is another place's.
    Deref,
    /// Through an `own ^T`, into the memory it owns.
    Owned,
    /// Through a `^T`, into memory nothing says the owner of.
    Raw,
    /// Somewhere at or beside the place before it. [`Steps::unknown`] says why.
    Unknown,
}

/// The type of a `#for`'s field, `f::Type`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldTy(pub Arc<Ty>);

impl std::hash::Hash for FieldTy {
    fn hash<H: std::hash::Hasher>(&self, to: &mut H) {
        if let Ty::Param(p) = &*self.0 {
            p.id.hash(to);
        }
    }
}

/// One end of a [`Step::Parts`], [`TupleEnd`] with an order for a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum End {
    Front(usize),
    Back(usize),
}

impl From<TupleEnd> for End {
    fn from(e: TupleEnd) -> End {
        match e {
            TupleEnd::Front(i) => End::Front(i),
            TupleEnd::Back(i) => End::Back(i),
        }
    }
}

/// Which element of a sequence. Two are told apart only when both are literals, or both are the
/// same name with two different numbers added.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Element {
    Literal(i128),
    /// The local `name`, which nothing changes once it is set, plus `plus`. It means this only
    /// until `name` ends: a loop's binding is another number on the next pass.
    Name {
        name: NameId,
        plus: i128,
    },
    Any,
}

#[derive(Clone, Debug, Default)]
pub struct Block {
    pub instrs: Vec<Instr>,
    pub end: Terminator,
}

#[derive(Clone, Debug)]
pub struct Instr {
    pub op: Op,
    pub span: Span,
    pub from: Origin,
    /// Whether it is in an `unsafe` block, or in the body of an `unsafe fn`.
    pub is_unsafe: bool,
    /// Of a container's `xs[i]`, a call of its `index`, which element `i` is, where that is known;
    /// of its `xs[i..]`, a call of its `cut`, the same of the first.
    pub index: Option<Element>,
}

/// The node of the HIR an instruction came from, the innermost.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Origin {
    Expr(ExprId),
    Stmt(StmtId),
    /// The body itself: what runs before its first statement and after its last.
    Body,
}

#[derive(Clone, Debug)]
pub enum Op {
    /// `to` refers to `place` from here.
    Borrow {
        to: NameId,
        place: Path,
        mutable: bool,
    },
    /// The value at `place`, copied, or moved out of it, which leaves nothing there.
    Read {
        to: NameId,
        place: Path,
        moved: bool,
    },
    /// `value` is stored at `place`, and then what was there before ends.
    Write {
        place: Path,
        value: NameId,
        old: Old,
    },
    Call {
        to: Option<NameId>,
        callee: Callee,
        args: Vec<NameId>,
        why: Why,
    },
    /// A value put together from others, each part where the step says; one with no step is a
    /// constructor's base, whose fields go to those of the same names, or, of a value that has no
    /// parts, what it is worked out of. A field not listed is at a zero.
    Make {
        to: NameId,
        what: Made,
        parts: Vec<(Option<Step>, Given)>,
    },
    /// What is at `place` ends.
    End {
        place: Path,
        how: Ending,
        maybe: bool,
    },
    /// `name` is read, and nothing keeps it: an index, a range's bound.
    Use {
        name: NameId,
    },
    /// The calls of a `parallel` block, or the passes of a `parallel for`, are between a
    /// `true` and a `false`: they run together. `passes` is whether it is a loop's.
    Parallel {
        begins: bool,
        passes: bool,
    },
}

/// One part of a [`Op::Make`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Given {
    Value(NameId),
    /// Nothing yet: a constructor's opening statement builds this field, whose default never
    /// runs.
    Later,
}

/// What a [`Op::Write`] finds where it writes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Old {
    /// Nothing: raw storage, or a place moved from.
    None,
    /// A value, which ends once the new one is stored, dropped if it owns.
    Value,
    /// A value on some of the paths here.
    Maybe,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ending {
    /// Its value is dropped, and its storage is gone after.
    Drop,
    /// What no pass of a loop, and no part of a call's list, took of it is dropped.
    DropRest,
    /// Its storage is gone, with nothing in it to drop.
    Gone,
}

/// What a [`Op::Call`] calls.
#[derive(Clone, PartialEq, Debug)]
pub enum Callee {
    /// What the program wrote: the callee of this `Call` node ([`Callee::written`]). `args` has
    /// the receiver first, a reference where the method takes one, then an argument for each
    /// parameter, the defaults it leaves out among them. The function called through a value is
    /// first too.
    Written(ExprId),
    /// A method a `for` calls of its iterator, `args`' first: `valid`, `get`, `advance`, and
    /// `passes` and `part` of a `parallel for`.
    Loop(&'static str),
    /// The copy `.clone()` makes of what `args`' only one refers to.
    Clone,
    /// The value of a constant that is computed where it is used.
    Constant(ExprId),
    /// The default of a parameter of the call `call`, which leaves it out.
    ParamDefault { call: ExprId, index: usize },
    /// A field's or a payload's default, or a constructor that takes no arguments.
    Default(BodyOwner),
    /// The default of a type whose own is not known here, or that has no body: a `T`'s, an
    /// empty container's.
    DefaultOf(Ty),
    /// A function the compiler writes itself, by its name, `memcpy`.
    Builtin(Arc<str>),
}

impl Callee {
    /// The callee as the HIR has it, where the program wrote the call.
    pub fn written<'b>(&self, body: &'b Body) -> Option<&'b dz_hir::Callee> {
        let Callee::Written(e) = self else { return None };
        match &body.expr(*e).kind {
            dz_hir::ExprKind::Call { callee, .. } => Some(callee),
            _ => None,
        }
    }
}

/// Why a call is there. A drop is no call: it is an [`Op::End`], or an [`Op::Write`]'s old value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why {
    Written,
    /// An operator the program wrote, on a type with its own.
    Operator,
    /// `xs[i]` on a container: `to` is the reference its `index` lends.
    Index,
    Loop,
    Default,
    Clone,
    /// A formatting macro's.
    Format,
    Builtin,
    /// A constant's value, computed where it is used.
    Constant,
}

/// What a [`Op::Make`] makes.
#[derive(Clone, PartialEq, Debug)]
pub enum Made {
    Struct,
    Tuple,
    /// A tuple of a pack's parts, each written after ([`Step::AnyPart`]).
    Pack,
    Array,
    Range,
    Variant(usize),
    Some,
    Ok,
    Error,
    /// The closure of this place in [`Body::closures`]; its parts are its captures, in order.
    Closure(usize),
    /// The same value as another type: a derived struct's reference as its base's, a pointer
    /// from a reference, a number as another. It refers to what its part does.
    Convert,
    /// What an operator works out of its parts, and of what they refer to: a plain value.
    Operator,
    /// A slice's length, read from the slice and not from what it views.
    Len,
    /// A number the loop keeps: this pass's.
    Count,
}

#[derive(Clone, Debug, Default)]
pub enum Terminator {
    /// Goes on in another block.
    Jump(BlockId),
    /// On a `bool`, or, with none, on something the loop counts and no name holds.
    Branch {
        on: Option<NameId>,
        yes: BlockId,
        no: BlockId,
    },
    /// On which case `on` is.
    Switch {
        on: Path,
        cases: Vec<(Case, BlockId)>,
    },
    Return(Option<NameId>),
    /// Never gets here: after a panic. Nothing is dropped.
    #[default]
    Stop,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Case {
    /// One of a union's or an enum's variants.
    Variant(usize),
    /// A constant's value.
    Value(ExprId),
    /// A `T?` holds one, a pointer is not null, a call did not fail.
    Holds,
    /// The other way about.
    Empty,
    /// Every case but those listed.
    Else,
}

/// `body`, lowered: itself, and the default of each of its parameters. A closure in it is a
/// body of its own (`Body::with_closures`).
pub fn lower_body(body: &Body, hir: &Hir, table: &TypeTable, res: &Resolution) -> Vec<Steps> {
    use dz_hir::BodyRoot as R;
    let parts = body.roots().into_iter().filter_map(|root| match root {
        R::Root(_) => Some(Part::Body),
        R::ParamDefault(i, _) => Some(Part::ParamDefault(i)),
        // Lowered with the body it opens; and each a body of its own.
        R::BaseInit(_) | R::Closure(_) | R::Lifted(_) => None,
    });
    parts.map(|part| lower(body, part, hir, table, res)).collect()
}

/// One of them.
pub fn lower(body: &Body, part: Part, hir: &Hir, table: &TypeTable, res: &Resolution) -> Steps {
    lower::run(body, part, hir, table, res)
}

impl Path {
    pub fn of(root: NameId) -> Path {
        Path { root, steps: Vec::new() }
    }

    pub fn then(mut self, step: Step) -> Path {
        self.steps.push(step);
        self
    }

    /// Whether it is in `root`'s own storage: no step leaves it.
    pub fn is_own(&self) -> bool {
        !self.steps.iter().any(|s| matches!(s, Step::Deref | Step::Owned | Step::Raw))
    }
}

impl Op {
    /// The name it gives a value to, if it does.
    pub fn to(&self) -> Option<NameId> {
        match self {
            Op::Borrow { to, .. } | Op::Read { to, .. } | Op::Make { to, .. } => Some(*to),
            Op::Call { to, .. } => *to,
            Op::Write { .. } | Op::End { .. } | Op::Use { .. } | Op::Parallel { .. } => None,
        }
    }

    /// The names it takes the values of.
    pub fn operands(&self) -> Vec<NameId> {
        match self {
            Op::Write { value, .. } => vec![*value],
            Op::Call { args, .. } => args.clone(),
            Op::Make { parts, .. } => (parts.iter())
                .filter_map(|(_, g)| match g {
                    Given::Value(n) => Some(*n),
                    Given::Later => None,
                })
                .collect(),
            Op::Use { name } => vec![*name],
            Op::Borrow { .. } | Op::Read { .. } | Op::End { .. } | Op::Parallel { .. } => {
                Vec::new()
            }
        }
    }

    /// Does `f` with each name it says.
    pub fn each_name(&self, mut f: impl FnMut(NameId)) {
        if let Some(p) = self.place() {
            f(p.root);
        }
        if let Some(to) = self.to() {
            f(to);
        }
        match self {
            Op::Write { value: n, .. } | Op::Use { name: n } => f(*n),
            Op::Call { args, .. } => args.iter().for_each(|n| f(*n)),
            Op::Make { parts, .. } => {
                for (_, given) in parts {
                    if let Given::Value(n) = given {
                        f(*n);
                    }
                }
            }
            Op::Borrow { .. } | Op::Read { .. } | Op::End { .. } | Op::Parallel { .. } => {}
        }
    }

    pub fn place(&self) -> Option<&Path> {
        match self {
            Op::Borrow { place, .. }
            | Op::Read { place, .. }
            | Op::Write { place, .. }
            | Op::End { place, .. } => Some(place),
            Op::Call { .. } | Op::Make { .. } | Op::Use { .. } | Op::Parallel { .. } => None,
        }
    }
}

impl Terminator {
    /// Does `f` with each name it says.
    pub fn each_name(&self, mut f: impl FnMut(NameId)) {
        match self {
            Terminator::Branch { on: Some(n), .. } | Terminator::Return(Some(n)) => f(*n),
            Terminator::Switch { on, .. } => f(on.root),
            Terminator::Jump(_)
            | Terminator::Branch { on: None, .. }
            | Terminator::Return(None)
            | Terminator::Stop => {}
        }
    }

    pub fn targets(&self) -> Vec<BlockId> {
        match self {
            Terminator::Jump(b) => vec![*b],
            Terminator::Branch { yes, no, .. } => vec![*yes, *no],
            Terminator::Switch { cases, .. } => cases.iter().map(|(_, b)| *b).collect(),
            Terminator::Return(_) | Terminator::Stop => Vec::new(),
        }
    }
}
