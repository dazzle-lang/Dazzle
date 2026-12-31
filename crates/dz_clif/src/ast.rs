//! A function's body as read: names of its own are locals by number, and every other name is a
//! function or a global of the program's.

use crate::token::{Op, Sym};
use crate::types::Ty;

/// An expression, by its place in [`Body::exprs`].
pub type E = u32;

#[derive(Clone, Debug)]
pub enum Expr {
    Int(u64, Ty),
    F32(f32),
    F64(f64),
    /// A string literal, by its number in `Names::texts`.
    Text(u32),
    Local(u32),
    /// A function or a global.
    Name(Sym),
    Field(E, Sym),
    Arrow(E, Sym),
    Index(E, E),
    Deref(E),
    Addr(E),
    Neg(E),
    /// `~e`.
    Not(E),
    /// `!e`.
    IsZero(E),
    Bin(Op, E, E),
    Assign(E, E),
    AssignOp(Op, E, E),
    /// `++e` and its like: what is added, and whether the value is the one before.
    Step {
        of: E,
        by: i64,
        after: bool,
    },
    Cast(Ty, E),
    Call(E, Vec<E>),
    Compound(Ty, Init),
    Cond(E, E, E),
    Comma(E, E),
}

#[derive(Clone, Debug)]
pub enum Init {
    One(E),
    List(Vec<(Vec<Place>, Init)>),
}

/// Where in an aggregate a designator, `.f` or `[3]`, says its value goes.
#[derive(Clone, Copy, Debug)]
pub enum Place {
    Field(Sym),
    Index(u64),
}

#[derive(Clone, Debug)]
pub enum Stmt {
    /// What follows is of this line (`Token::line`).
    At(u32),
    Decl(u32, Option<Init>),
    Expr(E),
    If(E, Vec<Stmt>, Vec<Stmt>),
    /// `for (; cond; step)`, `while` with no step.
    Loop {
        cond: Option<E>,
        step: Option<E>,
        body: Vec<Stmt>,
    },
    DoWhile(Vec<Stmt>, E),
    Break,
    Continue,
    Goto(Sym),
    Label(Sym),
    Return(Option<E>),
    Block(Vec<Stmt>),
    Switch(E, Vec<Stmt>),
    Case(E),
    Default,
}

#[derive(Clone, Debug)]
pub struct Local {
    pub name: Option<Sym>,
    pub ty: Ty,
    /// Its address is taken, so it is kept in memory.
    pub addressed: bool,
    /// The alignment written on it, or 0.
    pub align: u64,
}

#[derive(Default, Debug)]
pub struct Body {
    pub exprs: Vec<Expr>,
    pub locals: Vec<Local>,
    /// How many of the locals are the parameters.
    pub params: usize,
    /// The line its head is on, or 0.
    pub line: u32,
    pub stmts: Vec<Stmt>,
}

impl Body {
    pub fn expr(&self, e: E) -> &Expr {
        &self.exprs[e as usize]
    }
}
