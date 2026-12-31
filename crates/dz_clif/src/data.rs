//! What is known while compiling: constants, and where each value of an initialiser goes.

use crate::ast::{Body, Expr, Init, Place, E};
use crate::program::{Entity, Owner, Program};
use crate::token::{Op, Sym};
use crate::types::{Bits, Kind, Ty};
use crate::Refused;

/// What an address in a table points into.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Target {
    Name(Sym),
    Text(u32),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Const {
    Int(u64),
    F32(f32),
    F64(f64),
    Addr(Target, i64),
}

/// `v`'s low bytes, as a `ty` holds them, widened to 64 bits by its sign.
fn wrapped(prog: &Program<'_>, v: u64, ty: Ty) -> u64 {
    match prog.types.kind(ty) {
        Kind::Bool => u64::from(v != 0),
        Kind::Int(n, signed) if *n < 8 => {
            let gone = 64 - u32::from(*n) * 8;
            if *signed {
                (((v << gone) as i64) >> gone) as u64
            } else {
                (v << gone) >> gone
            }
        }
        _ => v,
    }
}

fn unknown() -> Refused {
    Refused::new("a constant it cannot work out")
}

pub fn cast(prog: &Program<'_>, c: Const, from: Ty, to: Ty) -> Result<Const, Refused> {
    let signed = prog.types.is_signed(from);
    Ok(match (c, prog.types.kind(to)) {
        (Const::Addr(..), Kind::Ptr(_) | Kind::Int(8, _)) => c,
        (Const::Int(v), Kind::Bool | Kind::Int(..) | Kind::Ptr(_)) => {
            Const::Int(wrapped(prog, v, to))
        }
        (Const::Int(v), Kind::F32) if signed => Const::F32(v as i64 as f32),
        (Const::Int(v), Kind::F32) => Const::F32(v as f32),
        (Const::Int(v), Kind::F64) if signed => Const::F64(v as i64 as f64),
        (Const::Int(v), Kind::F64) => Const::F64(v as f64),
        (Const::F32(v), Kind::F32) => Const::F32(v),
        (Const::F32(v), Kind::F64) => Const::F64(f64::from(v)),
        (Const::F64(v), Kind::F32) => Const::F32(v as f32),
        (Const::F64(v), Kind::F64) => Const::F64(v),
        _ => return Err(unknown()),
    })
}

/// The value of a constant expression, and its type.
pub fn constant(prog: &mut Program<'_>, body: &Body, e: E) -> Result<(Const, Ty), Refused> {
    let ty = prog.type_of(body, e)?;
    let c = match body.expr(e) {
        Expr::Int(v, _) => Const::Int(*v),
        Expr::F32(v) => Const::F32(*v),
        Expr::F64(v) => Const::F64(*v),
        Expr::Text(_) | Expr::Name(_) => {
            // An array or a function, as its address; a scalar's value is not a constant.
            if prog.types.is_aggregate(ty) || matches!(prog.types.kind(ty), Kind::Fn(_)) {
                let (t, at, _) = place(prog, body, e)?;
                let ty = prog.decayed(ty).ok_or_else(unknown)?;
                return Ok((Const::Addr(t, at), ty));
            }
            return Err(unknown());
        }
        Expr::Addr(b) => {
            let (t, at, _) = place(prog, body, *b)?;
            Const::Addr(t, at)
        }
        Expr::Cast(to, b) => {
            let (v, from) = constant(prog, body, *b)?;
            cast(prog, v, from, *to)?
        }
        Expr::Neg(b) => match constant(prog, body, *b)? {
            (Const::Int(v), _) => Const::Int(wrapped(prog, v.wrapping_neg(), ty)),
            (Const::F32(v), _) => Const::F32(-v),
            (Const::F64(v), _) => Const::F64(-v),
            _ => return Err(unknown()),
        },
        Expr::Not(b) => match constant(prog, body, *b)? {
            (Const::Int(v), _) => Const::Int(wrapped(prog, !v, ty)),
            _ => return Err(unknown()),
        },
        Expr::IsZero(b) => match constant(prog, body, *b)? {
            (Const::Int(v), _) => Const::Int(u64::from(v == 0)),
            _ => return Err(unknown()),
        },
        Expr::Bin(op, a, b) => {
            let ((x, xt), (y, yt)) = (constant(prog, body, *a)?, constant(prog, body, *b)?);
            let common = match op {
                Op::Shl | Op::Shr => prog.types.promoted(xt),
                _ => prog.types.common(xt, yt),
            };
            let x = cast(prog, x, xt, common)?;
            let y = match op {
                Op::Shl | Op::Shr => y,
                _ => cast(prog, y, yt, common)?,
            };
            match (x, y) {
                (Const::Int(x), Const::Int(y)) => {
                    let signed = prog.types.is_signed(common);
                    let v = ints(*op, x, y, signed).ok_or_else(unknown)?;
                    Const::Int(wrapped(prog, v, ty))
                }
                (Const::F64(x), Const::F64(y)) => Const::F64(match op {
                    Op::Add => x + y,
                    Op::Sub => x - y,
                    Op::Mul => x * y,
                    Op::Div => x / y,
                    _ => return Err(unknown()),
                }),
                (Const::F32(x), Const::F32(y)) => Const::F32(match op {
                    Op::Add => x + y,
                    Op::Sub => x - y,
                    Op::Mul => x * y,
                    Op::Div => x / y,
                    _ => return Err(unknown()),
                }),
                _ => return Err(unknown()),
            }
        }
        Expr::Cond(c, a, b) => {
            let Const::Int(c) = constant(prog, body, *c)?.0 else { return Err(unknown()) };
            let (v, from) = constant(prog, body, if c != 0 { *a } else { *b })?;
            cast(prog, v, from, ty)?
        }
        _ => return Err(unknown()),
    };
    Ok((c, ty))
}

fn ints(op: Op, x: u64, y: u64, signed: bool) -> Option<u64> {
    let (sx, sy) = (x as i64, y as i64);
    let less = if signed { sx < sy } else { x < y };
    Some(match op {
        Op::Add => x.wrapping_add(y),
        Op::Sub => x.wrapping_sub(y),
        Op::Mul => x.wrapping_mul(y),
        Op::Div if signed => sx.checked_div(sy)? as u64,
        Op::Div => x.checked_div(y)?,
        Op::Rem if signed => sx.checked_rem(sy)? as u64,
        Op::Rem => x.checked_rem(y)?,
        Op::Shl => x.checked_shl(u32::try_from(y).ok()?)?,
        Op::Shr if signed => sx.checked_shr(u32::try_from(y).ok()?)? as u64,
        Op::Shr => x.checked_shr(u32::try_from(y).ok()?)?,
        Op::And => x & y,
        Op::Or => x | y,
        Op::Xor => x ^ y,
        Op::AndAnd => u64::from(x != 0 && y != 0),
        Op::OrOr => u64::from(x != 0 || y != 0),
        Op::Eq => u64::from(x == y),
        Op::Ne => u64::from(x != y),
        Op::Lt => u64::from(less),
        Op::Le => u64::from(less || x == y),
        Op::Gt => u64::from(!less && x != y),
        Op::Ge => u64::from(!less),
    })
}

pub fn integer(prog: &mut Program<'_>, body: &Body, e: E) -> Result<u64, Refused> {
    match constant(prog, body, e)?.0 {
        Const::Int(v) => Ok(v),
        _ => Err(unknown()),
    }
}

/// Where a constant place is: a global, or a part of one.
fn place(prog: &mut Program<'_>, body: &Body, e: E) -> Result<(Target, i64, Ty), Refused> {
    let ty = prog.type_of(body, e)?;
    Ok(match body.expr(e) {
        Expr::Text(s) => (Target::Text(*s), 0, ty),
        Expr::Name(n) => {
            if let Entity::Global(g) = prog.entity(*n)? {
                if g.thread_local || g.owner != Owner::Program {
                    return Err(unknown());
                }
            }
            (Target::Name(*n), 0, ty)
        }
        Expr::Field(b, f) => {
            let (t, at, of) = place(prog, body, *b)?;
            let (o, ty) = prog.field(of, *f)?;
            (t, at + o as i64, ty)
        }
        Expr::Index(b, i) => {
            let i = integer(prog, body, *i)?;
            let (t, at, _) = place(prog, body, *b)?;
            let (size, _) = prog.size_align(ty)?;
            (t, at + (i * size) as i64, ty)
        }
        _ => return Err(unknown()),
    })
}

/// A value of an initialiser: where in the whole it goes, as what, and which expression it is.
#[derive(Clone, Copy)]
pub struct Leaf {
    pub at: u64,
    pub ty: Ty,
    pub e: E,
    pub bits: Bits,
}

/// Takes `init`, of a `ty` at `at`, apart into its values, and says whether they are all of
/// it: what no value is written for is zeros (C11 6.7.9).
pub fn plan(
    prog: &mut Program<'_>,
    body: &Body,
    ty: Ty,
    at: u64,
    init: &Init,
    out: &mut Vec<Leaf>,
) -> Result<bool, Refused> {
    prog.complete(ty)?;
    match init {
        Init::One(e) => {
            out.push(Leaf { at, ty, e: *e, bits: Bits::default() });
            Ok(true)
        }
        Init::List(items) if !prog.types.is_aggregate(ty) => match &items[..] {
            [(places, one)] if places.is_empty() => plan(prog, body, ty, at, one, out),
            _ => Err(Refused::new("a list for one value")),
        },
        Init::List(items) => {
            let mut next = 0;
            let whole = members(prog, body, ty, at, items, &mut next, true, out)?;
            if next != items.len() {
                return Err(Refused::new("more values than what they are for holds"));
            }
            Ok(whole)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn members(
    prog: &mut Program<'_>,
    body: &Body,
    ty: Ty,
    at: u64,
    items: &[(Vec<Place>, Init)],
    next: &mut usize,
    braced: bool,
    out: &mut Vec<Leaf>,
) -> Result<bool, Refused> {
    prog.complete(ty)?;
    let (count, is_union) = match prog.types.kind(ty) {
        Kind::Array(_, n) => (*n, false),
        Kind::Struct(n) => {
            let s = &prog.types.structs[*n as usize];
            (s.fields.len() as u64, s.is_union)
        }
        _ => return Err(unknown()),
    };
    let member = |prog: &Program<'_>, i: u64| -> (u64, Ty, Bits) {
        match prog.types.kind(ty) {
            Kind::Array(of, _) => (i * prog.types.size(*of), *of, Bits::default()),
            Kind::Struct(n) => {
                let f = &prog.types.structs[*n as usize].fields[i as usize];
                (f.at, f.ty, f.bits)
            }
            _ => (0, ty, Bits::default()),
        }
    };
    let (mut i, mut done, mut whole) = (0, 0, true);
    while let Some((places, init)) = items.get(*next) {
        let mut inside: &[Place] = &[];
        if let Some((first, rest)) = places.split_first() {
            // A designator is about the braces it is in.
            if !braced {
                break;
            }
            i = match (first, prog.types.kind(ty)) {
                (Place::Index(i), Kind::Array(..)) => *i,
                (Place::Field(f), Kind::Struct(n)) => {
                    let s = &prog.types.structs[*n as usize];
                    s.fields.iter().position(|x| x.name == *f).ok_or_else(unknown)? as u64
                }
                _ => return Err(unknown()),
            };
            inside = rest;
        }
        if i >= count {
            break;
        }
        let (o, mut t, mut bits) = member(prog, i);
        let mut o = at + o;
        i = if is_union { count } else { i + 1 };
        done += 1;
        if !inside.is_empty() {
            for p in inside {
                match p {
                    Place::Field(f) => {
                        let (x, ty, b) = prog.field_bits(t, *f)?;
                        (o, t, bits) = (o + x, ty, b);
                    }
                    Place::Index(n) => {
                        let of = prog.pointed(t)?;
                        (o, t) = (o + n * prog.size_align(of)?.0, of);
                    }
                }
            }
            whole = false;
        }
        match init {
            Init::One(e) if prog.types.is_aggregate(t) => {
                let is = prog.type_of(body, *e)?;
                let text = matches!(body.expr(*e), Expr::Text(_))
                    && matches!(prog.types.kind(t), Kind::Array(..));
                if is == t || text {
                    out.push(Leaf { at: o, ty: t, e: *e, bits });
                    *next += 1;
                } else {
                    // The braces of a member may be left out: it takes the values it needs.
                    whole &= members(prog, body, t, o, items, next, false, out)?;
                }
            }
            Init::One(e) if bits.count > 0 => {
                // The bits of the integer beside it have to be something already.
                out.push(Leaf { at: o, ty: t, e: *e, bits });
                whole = false;
                *next += 1;
            }
            _ => {
                whole &= plan(prog, body, t, o, init, out)?;
                *next += 1;
            }
        }
        if is_union {
            whole &= prog.types.size(t) == prog.types.size(ty);
            break;
        }
    }
    Ok(whole && (is_union && done == 1 || done == count))
}
