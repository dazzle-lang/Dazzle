//! The words of the C `dz_c` writes: names, numbers, texts and marks, with each name numbered
//! once so that the rest compares numbers.

use std::collections::HashMap;
use std::rc::Rc;

use crate::Refused;

/// A name, by its number in [`Names`].
pub type Sym = u32;

/// FNV-1a: the names are short, and never an attacker's.
#[derive(Clone, Copy)]
pub struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Fnv(0xCBF2_9CE4_8422_2325)
    }
}

impl std::hash::Hasher for Fnv {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0 ^ u64::from(*b)).wrapping_mul(0x0100_0000_01B3);
        }
    }
    fn write_u32(&mut self, n: u32) {
        self.0 = (self.0 ^ u64::from(n)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 ^= self.0 >> 32;
    }
}

pub type FastMap<K, V> = HashMap<K, V, std::hash::BuildHasherDefault<Fnv>>;

#[derive(Default)]
pub struct Names {
    numbers: FastMap<Rc<str>, Sym>,
    names: Vec<Rc<str>>,
    /// The string literals read, by number ([`Tok::Str`]).
    pub texts: Vec<Rc<[u8]>>,
}

impl Names {
    pub fn sym(&mut self, name: &str) -> Sym {
        if let Some(&s) = self.numbers.get(name) {
            return s;
        }
        let s = self.names.len() as Sym;
        let name: Rc<str> = name.into();
        self.names.push(name.clone());
        self.numbers.insert(name, s);
        s
    }

    /// The number of `name`, if anything has said it.
    pub fn find(&self, name: &str) -> Option<Sym> {
        self.numbers.get(name).copied()
    }

    pub fn name(&self, s: Sym) -> &Rc<str> {
        &self.names[s as usize]
    }
}

/// The type an integer literal has by its suffix and size (C11 6.4.4.1), where `long` is as
/// wide as `int`: only the width and the sign are ever asked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IntKind {
    Int,
    Uint,
    Long,
    Ulong,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum P {
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Semi,
    Comma,
    Dot,
    Arrow,
    Ellipsis,
    Question,
    Colon,
    Hash,
    HashHash,
    Tilde,
    Bang,
    PlusPlus,
    MinusMinus,
    Assign,
    /// A binary operator, and with `=` after it.
    Op(Op),
    OpAssign(Op),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Shl,
    Shr,
    And,
    Or,
    Xor,
    AndAnd,
    OrOr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tok {
    Name(Sym),
    Int(u64, IntKind),
    F64(f64),
    F32(f32),
    /// A string literal, by its number in [`Names::texts`].
    Str(u32),
    P(P),
}

#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub tok: Tok,
    /// The first of its line, which a directive's `#` is.
    pub first: bool,
}

/// Every token of `text`, its comments and joined lines gone. `#line` directives are skipped.
pub fn lex(text: &str, names: &mut Names, out: &mut Vec<Token>) -> Result<(), Refused> {
    let b = text.as_bytes();
    let at = |i: usize| b.get(i).copied().unwrap_or(0);
    let mut i = 0;
    let mut first = true;
    while i < b.len() {
        let c = b[i];
        let start = i;
        let tok = match c {
            b'\n' => {
                first = true;
                i += 1;
                continue;
            }
            b' ' | b'\t' | b'\r' => {
                i += 1;
                continue;
            }
            b'\\' if at(i + 1) == b'\n' => {
                i += 2;
                continue;
            }
            b'\\' if at(i + 1) == b'\r' && at(i + 2) == b'\n' => {
                i += 3;
                continue;
            }
            b'/' if at(i + 1) == b'/' => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            b'/' if at(i + 1) == b'*' => {
                i += 2;
                while i < b.len() && !(b[i] == b'*' && at(i + 1) == b'/') {
                    i += 1;
                }
                i += 2;
                continue;
            }
            b'#' if first && text[i..].starts_with("#line ") => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                while matches!(at(i), b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_') {
                    i += 1;
                }
                Tok::Name(names.sym(&text[start..i]))
            }
            b'0'..=b'9' => number(text, &mut i)?,
            b'.' if at(i + 1).is_ascii_digit() => number(text, &mut i)?,
            b'"' => {
                let bytes = quoted(b, &mut i, b'"')?;
                names.texts.push(bytes.into());
                Tok::Str(names.texts.len() as u32 - 1)
            }
            b'\'' => {
                let bytes = quoted(b, &mut i, b'\'')?;
                let [one] = bytes[..] else {
                    return Err(Refused::new("a character literal of several characters"));
                };
                Tok::Int(one as i8 as i64 as u64, IntKind::Int)
            }
            _ => Tok::P(mark(b, &mut i)?),
        };
        out.push(Token { tok, first });
        first = false;
    }
    Ok(())
}

fn mark(b: &[u8], i: &mut usize) -> Result<P, Refused> {
    use Op::*;
    let rest = &b[*i..];
    let three = rest.get(..3).unwrap_or(b"");
    let two = rest.get(..2).unwrap_or(b"");
    let (p, n) = match (three, two, rest[0]) {
        (b"<<=", ..) => (P::OpAssign(Shl), 3),
        (b">>=", ..) => (P::OpAssign(Shr), 3),
        (b"...", ..) => (P::Ellipsis, 3),
        (_, b"->", _) => (P::Arrow, 2),
        (_, b"++", _) => (P::PlusPlus, 2),
        (_, b"--", _) => (P::MinusMinus, 2),
        (_, b"<<", _) => (P::Op(Shl), 2),
        (_, b">>", _) => (P::Op(Shr), 2),
        (_, b"<=", _) => (P::Op(Le), 2),
        (_, b">=", _) => (P::Op(Ge), 2),
        (_, b"==", _) => (P::Op(Eq), 2),
        (_, b"!=", _) => (P::Op(Ne), 2),
        (_, b"&&", _) => (P::Op(AndAnd), 2),
        (_, b"||", _) => (P::Op(OrOr), 2),
        (_, b"+=", _) => (P::OpAssign(Add), 2),
        (_, b"-=", _) => (P::OpAssign(Sub), 2),
        (_, b"*=", _) => (P::OpAssign(Mul), 2),
        (_, b"/=", _) => (P::OpAssign(Div), 2),
        (_, b"%=", _) => (P::OpAssign(Rem), 2),
        (_, b"&=", _) => (P::OpAssign(And), 2),
        (_, b"|=", _) => (P::OpAssign(Or), 2),
        (_, b"^=", _) => (P::OpAssign(Xor), 2),
        (_, b"##", _) => (P::HashHash, 2),
        (_, _, c) => {
            let p = match c {
                b'(' => P::LParen,
                b')' => P::RParen,
                b'{' => P::LBrace,
                b'}' => P::RBrace,
                b'[' => P::LBracket,
                b']' => P::RBracket,
                b';' => P::Semi,
                b',' => P::Comma,
                b'.' => P::Dot,
                b'?' => P::Question,
                b':' => P::Colon,
                b'#' => P::Hash,
                b'~' => P::Tilde,
                b'!' => P::Bang,
                b'=' => P::Assign,
                b'+' => P::Op(Add),
                b'-' => P::Op(Sub),
                b'*' => P::Op(Mul),
                b'/' => P::Op(Div),
                b'%' => P::Op(Rem),
                b'&' => P::Op(And),
                b'|' => P::Op(Or),
                b'^' => P::Op(Xor),
                b'<' => P::Op(Lt),
                b'>' => P::Op(Gt),
                other => {
                    return Err(Refused::new(format!("the character `{}`", other as char)));
                }
            };
            (p, 1)
        }
    };
    *i += n;
    Ok(p)
}

fn number(text: &str, i: &mut usize) -> Result<Tok, Refused> {
    let b = text.as_bytes();
    let start = *i;
    let at = |i: usize| b.get(i).copied().unwrap_or(0);
    let bad = |end: usize| Refused::new(format!("the number `{}`", &text[start..end]));
    let hex = at(start) == b'0' && matches!(at(start + 1), b'x' | b'X');
    if hex {
        *i += 2;
        while at(*i).is_ascii_hexdigit() {
            *i += 1;
        }
    } else {
        while at(*i).is_ascii_digit() {
            *i += 1;
        }
    }
    let float = !hex && matches!(at(*i), b'.' | b'e' | b'E');
    if float {
        if at(*i) == b'.' {
            *i += 1;
            while at(*i).is_ascii_digit() {
                *i += 1;
            }
        }
        if matches!(at(*i), b'e' | b'E') {
            *i += 1;
            if matches!(at(*i), b'+' | b'-') {
                *i += 1;
            }
            while at(*i).is_ascii_digit() {
                *i += 1;
            }
        }
        let digits = &text[start..*i];
        let tok = if matches!(at(*i), b'f' | b'F') {
            // Rounded once, from the text, as C does: not through a `double`.
            let v = digits.parse().map_err(|_| bad(*i))?;
            *i += 1;
            Tok::F32(v)
        } else {
            Tok::F64(digits.parse().map_err(|_| bad(*i))?)
        };
        if at(*i).is_ascii_alphanumeric() || at(*i) == b'.' {
            return Err(bad(*i + 1));
        }
        return Ok(tok);
    }
    let digits = &text[start..*i];
    let octal = !hex && digits.len() > 1 && digits.starts_with('0');
    let value = if hex {
        u64::from_str_radix(&digits[2..], 16)
    } else if octal {
        u64::from_str_radix(&digits[1..], 8)
    } else {
        digits.parse()
    }
    .map_err(|_| bad(*i))?;
    let suffix = *i;
    while matches!(at(*i), b'u' | b'U' | b'l' | b'L') {
        *i += 1;
    }
    let suffix = text[suffix..*i].to_ascii_lowercase();
    if at(*i).is_ascii_alphanumeric() || at(*i) == b'.' {
        return Err(bad(*i + 1));
    }
    // `long` alone is 32 bits on Windows and 64 elsewhere; nothing `dz_c` writes uses it.
    let (unsigned, long) = match suffix.as_str() {
        "" => (false, false),
        "u" => (true, false),
        "ll" => (false, true),
        "ull" | "llu" => (true, true),
        _ => return Err(bad(*i)),
    };
    let fits_int = value <= i32::MAX as u64;
    let fits_uint = value <= u64::from(u32::MAX);
    let fits_long = value <= i64::MAX as u64;
    let kind = if unsigned {
        if fits_uint && !long {
            IntKind::Uint
        } else {
            IntKind::Ulong
        }
    } else if fits_int && !long {
        IntKind::Int
    } else if (hex || octal) && fits_uint && !long {
        IntKind::Uint
    } else if fits_long {
        IntKind::Long
    } else {
        IntKind::Ulong
    };
    Ok(Tok::Int(value, kind))
}

/// The bytes between two `end` marks, `i` at the first, its escapes read.
fn quoted(b: &[u8], i: &mut usize, end: u8) -> Result<Vec<u8>, Refused> {
    let mut out = Vec::new();
    let unended = || Refused::new("a literal with no end");
    *i += 1;
    loop {
        let c = *b.get(*i).ok_or_else(unended)?;
        *i += 1;
        if c == end {
            return Ok(out);
        }
        if c != b'\\' {
            out.push(c);
            continue;
        }
        let e = *b.get(*i).ok_or_else(unended)?;
        *i += 1;
        out.push(match e {
            b'n' => b'\n',
            b't' => b'\t',
            b'r' => b'\r',
            b'a' => 7,
            b'b' => 8,
            b'f' => 12,
            b'v' => 11,
            b'\\' | b'"' | b'\'' | b'?' => e,
            b'0'..=b'7' => {
                let mut v = u32::from(e - b'0');
                for _ in 0..2 {
                    match b.get(*i) {
                        Some(d @ b'0'..=b'7') => {
                            v = v * 8 + u32::from(d - b'0');
                            *i += 1;
                        }
                        _ => break,
                    }
                }
                v as u8
            }
            b'x' => {
                let mut v = 0u32;
                while let Some(d) = b.get(*i).and_then(|d| (*d as char).to_digit(16)) {
                    v = v * 16 + d;
                    *i += 1;
                }
                v as u8
            }
            other => return Err(Refused::new(format!("the escape `\\{}`", other as char))),
        });
    }
}
