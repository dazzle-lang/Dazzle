//! C's types, each numbered once, and how a struct is laid out: as every C compiler here lays
//! it out, since the runtime, compiled by one of them, shares them.

use std::rc::Rc;

use crate::token::{FastMap, IntKind, Sym};

/// A type, by its number in [`Types`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Ty(u32);

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Void,
    Bool,
    /// Bytes, and whether it is signed.
    Int(u8, bool),
    F32,
    F64,
    Ptr(Ty),
    Array(Ty, u64),
    /// A struct or a union, by its number in [`Types::structs`].
    Struct(u32),
    Fn(Rc<FnTy>),
}

#[derive(PartialEq, Eq, Hash, Debug)]
pub struct FnTy {
    pub ret: Ty,
    pub params: Vec<Ty>,
    pub variadic: bool,
}

#[derive(Clone, Debug)]
pub struct Field {
    pub name: Sym,
    pub ty: Ty,
    pub at: u64,
    pub bits: Bits,
}

/// A field as a struct is written.
pub struct Written {
    /// None for a struct with no name, whose fields are its own, or for bits that fill a gap.
    pub name: Option<Sym>,
    pub ty: Ty,
    pub align: u64,
    pub bits: Option<u64>,
}

/// Which bits of the integer at its place a bit field is. A `count` of 0 is any other field.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Bits {
    pub from: u8,
    pub count: u8,
}

#[derive(Clone, Debug)]
pub struct Struct {
    pub name: Rc<str>,
    pub fields: Vec<Field>,
    pub size: u64,
    pub align: u64,
    pub is_union: bool,
    pub defined: bool,
}

pub struct Types {
    kinds: Vec<Kind>,
    numbers: FastMap<Kind, Ty>,
    pub structs: Vec<Struct>,
}

impl Ty {
    pub const VOID: Ty = Ty(0);
    pub const BOOL: Ty = Ty(1);
    pub const I8: Ty = Ty(2);
    pub const U8: Ty = Ty(3);
    pub const I16: Ty = Ty(4);
    pub const U16: Ty = Ty(5);
    pub const I32: Ty = Ty(6);
    pub const U32: Ty = Ty(7);
    pub const I64: Ty = Ty(8);
    pub const U64: Ty = Ty(9);
    pub const F32: Ty = Ty(10);
    pub const F64: Ty = Ty(11);
    pub const VOID_PTR: Ty = Ty(12);

    pub fn of_literal(k: IntKind) -> Ty {
        match k {
            IntKind::Int => Ty::I32,
            IntKind::Uint => Ty::U32,
            IntKind::Long => Ty::I64,
            IntKind::Ulong => Ty::U64,
        }
    }
}

impl Default for Types {
    fn default() -> Self {
        let mut t = Types { kinds: Vec::new(), numbers: FastMap::default(), structs: Vec::new() };
        // In the order of the constants above.
        let first = [Kind::Void, Kind::Bool]
            .into_iter()
            .chain([1, 2, 4, 8].into_iter().flat_map(|n| [Kind::Int(n, true), Kind::Int(n, false)]))
            .chain([Kind::F32, Kind::F64, Kind::Ptr(Ty::VOID)]);
        for k in first {
            t.of(k);
        }
        t
    }
}

impl Types {
    pub fn of(&mut self, k: Kind) -> Ty {
        if let Some(&t) = self.numbers.get(&k) {
            return t;
        }
        let t = Ty(self.kinds.len() as u32);
        self.kinds.push(k.clone());
        self.numbers.insert(k, t);
        t
    }

    pub fn kind(&self, t: Ty) -> &Kind {
        &self.kinds[t.0 as usize]
    }

    pub fn ptr(&mut self, to: Ty) -> Ty {
        self.of(Kind::Ptr(to))
    }

    /// A struct declared and not yet defined.
    pub fn declare(&mut self, name: Rc<str>, is_union: bool) -> Ty {
        let n = self.structs.len() as u32;
        self.structs.push(Struct {
            name,
            fields: Vec::new(),
            size: 0,
            align: 1,
            is_union,
            defined: false,
        });
        self.of(Kind::Struct(n))
    }

    /// Gives struct `n` its fields, each a name, a type and the alignment written on it.
    pub fn define(&mut self, n: u32, fields: Vec<Written>, pack: u64, windows: bool) {
        let is_union = self.structs[n as usize].is_union;
        let (mut size, mut align) = (0u64, 1u64);
        let mut out = Vec::with_capacity(fields.len());
        // The integer the last bit field is in, where, and how many of its bits are taken. On
        // Windows the next one is in it where it is of the same size and fits; elsewhere bits
        // follow bits, and one starts another integer only where it would cross into it.
        let mut open: Option<(u64, u64, u64)> = None;
        for f in fields {
            let (s, a) = self.size_align(f.ty);
            let a = a.min(pack).max(f.align);
            let Some(count) = f.bits else {
                open = None;
                let at = if is_union { 0 } else { size.next_multiple_of(a) };
                match (f.name, self.kind(f.ty)) {
                    (Some(name), _) => {
                        out.push(Field { name, ty: f.ty, at, bits: Bits::default() });
                    }
                    // What a struct with no name holds is held by the one it is in.
                    (None, Kind::Struct(n)) => {
                        let inside = &self.structs[*n as usize].fields;
                        out.extend(inside.iter().map(|x| Field { at: at + x.at, ..x.clone() }));
                    }
                    _ => {}
                }
                size = size.max(at + s);
                align = align.max(a);
                continue;
            };
            let (at, from) = match open {
                _ if is_union => (0, 0),
                Some((at, bytes, used)) if windows && bytes == s && used + count <= 8 * s => {
                    (at, used)
                }
                _ if windows => (size.next_multiple_of(a), 0),
                _ => {
                    let bit = open.map_or(size * 8, |(at, _, used)| at * 8 + used);
                    let unit = 8 * s;
                    let bit = match bit % unit + count <= unit {
                        true => bit,
                        false => bit.next_multiple_of(unit),
                    };
                    (bit / unit * s, bit % unit)
                }
            };
            open = Some((at, s, from + count));
            if let Some(name) = f.name {
                let bits = Bits { from: from as u8, count: count as u8 };
                out.push(Field { name, ty: f.ty, at, bits });
            }
            // On Windows the whole integer is the struct's; elsewhere only the bytes of the bits.
            size = size.max(if windows { at + s } else { at + (from + count).div_ceil(8) });
            align = align.max(a);
        }
        let s = &mut self.structs[n as usize];
        s.size = size.next_multiple_of(align);
        s.align = align;
        s.fields = out;
        s.defined = true;
    }

    /// A type's size and alignment. A struct's are only right once it is defined, which
    /// `Program::complete` sees to.
    pub fn size_align(&self, t: Ty) -> (u64, u64) {
        match self.kind(t) {
            Kind::Void | Kind::Bool | Kind::Fn(_) => (1, 1),
            Kind::Int(n, _) => (u64::from(*n), u64::from(*n)),
            Kind::F32 => (4, 4),
            Kind::F64 | Kind::Ptr(_) => (8, 8),
            Kind::Array(e, n) => {
                let (s, a) = self.size_align(*e);
                (s * n, a)
            }
            Kind::Struct(n) => {
                let s = &self.structs[*n as usize];
                (s.size, s.align)
            }
        }
    }

    pub fn size(&self, t: Ty) -> u64 {
        self.size_align(t).0
    }

    /// Held in memory rather than in a register.
    pub fn is_aggregate(&self, t: Ty) -> bool {
        matches!(self.kind(t), Kind::Struct(_) | Kind::Array(..))
    }

    pub fn is_float(&self, t: Ty) -> bool {
        matches!(self.kind(t), Kind::F32 | Kind::F64)
    }

    pub fn pointee(&self, t: Ty) -> Option<Ty> {
        match self.kind(t) {
            Kind::Ptr(t) | Kind::Array(t, _) => Some(*t),
            _ => None,
        }
    }

    /// The function a call through a value of type `t` calls.
    pub fn callee(&self, t: Ty) -> Option<Rc<FnTy>> {
        match self.kind(t) {
            Kind::Fn(f) => Some(f.clone()),
            Kind::Ptr(p) => match self.kind(*p) {
                Kind::Fn(f) => Some(f.clone()),
                _ => None,
            },
            _ => None,
        }
    }

    /// What an operand of `t` is worked on as: nothing narrower than `int` (C11 6.3.1.1).
    pub fn promoted(&self, t: Ty) -> Ty {
        match self.kind(t) {
            Kind::Bool => Ty::I32,
            Kind::Int(n, _) if *n < 4 => Ty::I32,
            _ => t,
        }
    }

    /// The type two arithmetic operands are worked on as (C11 6.3.1.8).
    pub fn common(&self, a: Ty, b: Ty) -> Ty {
        if a == Ty::F64 || b == Ty::F64 {
            return Ty::F64;
        }
        if a == Ty::F32 || b == Ty::F32 {
            return Ty::F32;
        }
        let (a, b) = (self.promoted(a), self.promoted(b));
        match (self.kind(a), self.kind(b)) {
            (Kind::Int(x, _), Kind::Int(y, _)) if x > y => a,
            (Kind::Int(x, _), Kind::Int(y, _)) if x < y => b,
            (Kind::Int(_, false), _) => a,
            _ => b,
        }
    }

    pub fn is_signed(&self, t: Ty) -> bool {
        matches!(self.kind(t), Kind::Int(_, true))
    }

    /// The type as an error names it.
    pub fn say(&self, t: Ty) -> String {
        match self.kind(t) {
            Kind::Void => "void".into(),
            Kind::Bool => "bool".into(),
            Kind::Int(n, s) => format!("{}int{}_t", if *s { "" } else { "u" }, u32::from(*n) * 8),
            Kind::F32 => "float".into(),
            Kind::F64 => "double".into(),
            Kind::Ptr(t) => format!("{}*", self.say(*t)),
            Kind::Array(t, n) => format!("{}[{n}]", self.say(*t)),
            Kind::Struct(n) => self.structs[*n as usize].name.to_string(),
            Kind::Fn(_) => "a function".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `struct { int8_t c; uint32_t x : 4; uint32_t y : 30; uint8_t z : 3; }` as MSVC and as GCC
    /// for Linux lay it out: where each is, and the size.
    #[test]
    fn bits_go_where_each_system_puts_them() {
        let laid = |windows: bool| {
            let mut types = Types::default();
            let t = types.declare("s".into(), false);
            let Kind::Struct(n) = *types.kind(t) else { panic!("not a struct") };
            let u32_ = types.of(Kind::Int(4, false));
            let u8_ = types.of(Kind::Int(1, false));
            let field = |name, ty, bits| Written { name: Some(name), ty, align: 1, bits };
            let fields = vec![
                field(1, Ty::I8, None),
                field(2, u32_, Some(4)),
                field(3, u32_, Some(30)),
                field(4, u8_, Some(3)),
            ];
            types.define(n, fields, u64::MAX, windows);
            let s = &types.structs[n as usize];
            let at: Vec<_> = s.fields.iter().map(|f| (f.at, f.bits.from, f.bits.count)).collect();
            (at, s.size)
        };
        assert_eq!(laid(true), (vec![(0, 0, 0), (4, 0, 4), (8, 0, 30), (12, 0, 3)], 16));
        assert_eq!(laid(false), (vec![(0, 0, 0), (0, 8, 4), (4, 0, 30), (8, 0, 3)], 12));
    }
}
