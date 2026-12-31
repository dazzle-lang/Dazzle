//! What a debugger is told of a program (T-1063): the line each piece of code is of, the variables
//! a function has and where they are, and the types those are of, as DWARF 4, which gdb and lldb
//! read on every system and TCC's linker carries.
//!
//! **Lines** come from the `#line`s in the C `dz_c` writes (`Tok::line`), so they are the ones a
//! build through C has. **Variables** are the function's own: what the compiler named for itself is
//! left out ([`shown`]). One that Cranelift keeps in a register is written to a place of its own in
//! the frame each time it is set, so where it is is the same in the whole function; each is in a
//! scope that begins once it is set, so a debugger shows none that has no value yet.
//!
//! **What a function says of itself** is a run of bytes ([`Notes::told`]), whole but for the types,
//! files and places in the program it names, which is kept with its code for the next build
//! (`kept.rs`). [`Info`] puts those of every function together. The layout of a struct is kept too,
//! by its name, so that a function used again needs no type read.

use std::collections::HashMap;
use std::rc::Rc;

use cranelift_codegen::ir::{SourceLoc, StackSlot};
use cranelift_codegen::CompiledCode;
use cranelift_object::object::write::{Object, Relocation, SymbolId};
use cranelift_object::object::{
    BinaryFormat, RelocationEncoding, RelocationFlags, RelocationKind, SectionKind,
};

use crate::kept::Bytes;
use crate::token::{FastMap, Names};
use crate::types::{Kind, Struct, Ty, Types};

/// Not an index of anything.
const NONE: u32 = u32::MAX;

/// How deep scopes go: past it, a variable is in the scope there is, as each one's ranges are a
/// part of all those around it.
const DEEP: usize = 64;

/// What the program calls the variable whose C name is `n`: nothing where the compiler made it up,
/// and `v` for a second `v` of a function, `v__1` (`dz_c`'s `local_names`).
pub fn shown(n: &str) -> Option<&str> {
    // The checker's own have a `·`.
    if dz_c::is_temporary(n) || n.contains("0xb7z") {
        return None;
    }
    match n.rsplit_once("__") {
        Some((v, d)) if !v.is_empty() && !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()) => {
            Some(v)
        }
        _ => Some(n),
    }
}

/// What is noted of a function as it is lowered. Its code's [`SourceLoc`]s are places here.
#[derive(Default)]
pub struct Notes {
    name: String,
    files: Vec<String>,
    /// Of each place: its file, its line and its scope.
    places: Vec<(u32, u32, u32)>,
    /// Of each scope, the one around it. The first is the function.
    scopes: Vec<(u32, usize)>,
    scope: u32,
    /// The places before the first statement's, which none after is one of.
    before: usize,
    vars: Vec<Var>,
    types: Vec<Vec<u8>>,
    result: u32,
}

struct Var {
    name: String,
    /// Its type, among [`Notes::types`].
    ty: u32,
    slot: StackSlot,
    /// What is in the slot is the address of the variable.
    through: bool,
    is_param: bool,
    scope: u32,
}

impl Notes {
    pub fn new(name: &str) -> Notes {
        Notes { name: name.to_owned(), scopes: vec![(NONE, 0)], result: NONE, ..Notes::default() }
    }

    fn type_number(&mut self, ty: Vec<u8>) -> u32 {
        let found = self.types.iter().position(|t| *t == ty);
        found.unwrap_or_else(|| {
            self.types.push(ty);
            self.types.len() - 1
        }) as u32
    }

    pub fn result(&mut self, ty: Vec<u8>) {
        self.result = self.type_number(ty);
    }

    /// The place in the source that is `line` of `file`, in the scope open now.
    pub fn place(&mut self, file: &str, line: u32) -> SourceLoc {
        let file = match self.files.iter().position(|f| f == file) {
            Some(i) => i as u32,
            None => {
                self.files.push(file.to_owned());
                self.files.len() as u32 - 1
            }
        };
        let place = (file, line, self.scope);
        // A statement's place is asked for again after what is nested in it.
        let recent = self.places.len().saturating_sub(8).max(self.before);
        let at = match self.places[recent..].iter().rposition(|p| *p == place) {
            Some(i) => recent + i,
            None => {
                self.places.push(place);
                self.places.len() - 1
            }
        };
        SourceLoc::new(at as u32)
    }

    pub fn var(&mut self, name: &str, ty: Vec<u8>, slot: StackSlot, through: bool, is_param: bool) {
        let ty = self.type_number(ty);
        let scope = self.scope;
        self.vars.push(Var { name: name.to_owned(), ty, slot, through, is_param, scope });
    }

    /// What comes next is the function's statements, its parameters being where they are looked for.
    pub fn begin(&mut self) {
        self.before = self.places.len();
    }

    /// The scope open now, to go back to.
    pub fn scope(&self) -> u32 {
        self.scope
    }

    /// Begins a scope in the one open now.
    pub fn open(&mut self) {
        let depth = self.scopes[self.scope as usize].1;
        if depth < DEEP {
            self.scopes.push((self.scope, depth + 1));
            self.scope = self.scopes.len() as u32 - 1;
        }
    }

    pub fn back_to(&mut self, scope: u32) {
        self.scope = scope;
    }

    /// What the function says of itself, now that `code` is made of it.
    pub fn told(&self, code: &CompiledCode) -> Vec<u8> {
        let size = code.buffer.data().len() as u32;
        // Where each place's code begins; it goes on until the next.
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for l in code.buffer.get_srclocs_sorted() {
            if l.loc.is_default() || l.start == l.end {
                continue;
            }
            let at = l.loc.bits();
            if runs.last().is_none_or(|(_, p)| *p != at) {
                runs.push((l.start, at));
            }
        }
        let mut out = Vec::with_capacity(64 + 8 * runs.len() + 32 * self.vars.len());
        put(&mut out, size);
        put(&mut out, self.files.len() as u32);
        for f in &self.files {
            put_text(&mut out, f);
        }
        // The rows of its line table. The first is of the head, whatever comes after: a breakpoint
        // on a function stops at the second, once its parameters are where they are looked for.
        let mut rows: Vec<(u32, u32, u32)> = Vec::new();
        if let Some(&(file, line, _)) = self.places.first() {
            rows.push((0, file, line));
        }
        for &(from, at) in &runs {
            let (file, line, _) = self.places[at as usize];
            let same = rows.last().is_some_and(|r| (r.1, r.2) == (file, line));
            if from > 0 && (rows.len() < 2 && at as usize >= self.before || !same) {
                rows.push((from, file, line));
            }
        }
        put(&mut out, rows.len() as u32);
        for (from, file, line) in &rows {
            put(&mut out, *from);
            put(&mut out, *file);
            put(&mut out, *line);
        }
        put(&mut out, self.types.len() as u32);
        for t in &self.types {
            put(&mut out, t.len() as u32);
            out.extend(t);
        }
        put_text(&mut out, &self.name);
        put(&mut out, self.result);

        // A scope with nothing in it is no scope.
        let mut used = vec![false; self.scopes.len()];
        for v in &self.vars {
            used[v.scope as usize] = true;
        }
        used[0] = true;
        let mut ranges: Vec<Vec<(u32, u32)>> = vec![Vec::new(); self.scopes.len()];
        for (i, &(from, at)) in runs.iter().enumerate() {
            let to = runs.get(i + 1).map_or(size, |r| r.0);
            let mut s = self.places[at as usize].2;
            while s != 0 {
                if used[s as usize] {
                    match ranges[s as usize].last_mut() {
                        Some(last) if last.1 == from => last.1 = to,
                        _ => ranges[s as usize].push((from, to)),
                    }
                }
                s = self.scopes[s as usize].0;
            }
        }
        // The parts of the frame are below what `rbp` points at, in the order the code has them.
        let slot = |s: StackSlot| {
            i64::from(code.sized_stackslot_offsets.get(s).copied().unwrap_or(0))
                - i64::from(code.frame_size)
        };
        let mut children: Vec<Vec<u32>> = vec![Vec::new(); self.scopes.len()];
        for s in 1..self.scopes.len() {
            if !used[s] || ranges[s].is_empty() {
                continue;
            }
            let mut p = self.scopes[s].0 as usize;
            while !used[p] {
                p = self.scopes[p].0 as usize;
            }
            children[p].push(s as u32);
        }
        // Each scope: its ranges, how many variables, those, and how many scopes are in it.
        let mut todo = vec![0u32];
        while let Some(s) = todo.pop() {
            let s = s as usize;
            put(&mut out, ranges[s].len() as u32);
            for (from, to) in &ranges[s] {
                put(&mut out, *from);
                put(&mut out, *to);
            }
            let own = || self.vars.iter().filter(|v| v.scope as usize == s);
            put(&mut out, own().count() as u32);
            for v in own() {
                put_text(&mut out, &v.name);
                put(&mut out, v.ty);
                put(&mut out, u32::from(v.through) | u32::from(v.is_param) << 1);
                put(&mut out, slot(v.slot) as i32 as u32);
            }
            put(&mut out, children[s].len() as u32);
            todo.extend(children[s].iter().rev());
        }
        out
    }
}

fn put(out: &mut Vec<u8>, n: u32) {
    out.extend(n.to_le_bytes());
}

fn put_text(out: &mut Vec<u8>, s: &str) {
    put(out, s.len() as u32);
    out.extend(s.as_bytes());
}

/// The marks a type is written with, before its name or what it is of.
mod mark {
    pub const VOID: u8 = b'v';
    pub const BOOL: u8 = b'b';
    pub const SIGNED: u8 = b'i';
    pub const UNSIGNED: u8 = b'u';
    pub const FLOAT: u8 = b'f';
    pub const PTR: u8 = b'p';
    pub const ARRAY: u8 = b'a';
    pub const STRUCT: u8 = b's';
    pub const FN: u8 = b'F';
}

/// `t` as bytes that say what it is in any build: a struct is its name.
pub fn type_text(types: &Types, t: Ty) -> Vec<u8> {
    let mut out = Vec::new();
    let mut t = t;
    loop {
        match types.kind(t) {
            Kind::Void => out.push(mark::VOID),
            Kind::Bool => out.push(mark::BOOL),
            Kind::Int(n, signed) => {
                out.extend([if *signed { mark::SIGNED } else { mark::UNSIGNED }, *n])
            }
            Kind::F32 => out.extend([mark::FLOAT, 4]),
            Kind::F64 => out.extend([mark::FLOAT, 8]),
            Kind::Ptr(of) => {
                out.push(mark::PTR);
                t = *of;
                continue;
            }
            Kind::Array(of, n) => {
                out.push(mark::ARRAY);
                out.extend(n.to_le_bytes());
                t = *of;
                continue;
            }
            Kind::Struct(n) => {
                out.push(mark::STRUCT);
                out.extend(types.structs[*n as usize].name.as_bytes());
            }
            Kind::Fn(_) => out.push(mark::FN),
        }
        return out;
    }
}

/// How the struct `s` is laid out, as bytes that say so in any build.
pub fn layout_text(types: &Types, names: &Names, s: &Struct) -> Vec<u8> {
    let mut out = Vec::new();
    put(&mut out, u32::from(s.is_union));
    put(&mut out, s.size as u32);
    put(&mut out, s.fields.len() as u32);
    for f in &s.fields {
        put_text(&mut out, names.name(f.name));
        put(&mut out, f.at as u32);
        put(&mut out, u32::from(f.bits.from) << 8 | u32::from(f.bits.count));
        let ty = type_text(types, f.ty);
        put(&mut out, ty.len() as u32);
        out.extend(ty);
    }
    out
}

/// The shape of an entry of `.debug_info`: its number, its tag, whether it has children, and its
/// attributes with the form of each.
type Abbrev = (u8, u8, bool, &'static [(u8, u8)]);

/// The numbers are DWARF's.
#[rustfmt::skip]
const ABBREVS: &[Abbrev] = &[
    (UNIT,       0x11, true,  &[(0x25, STRING), (0x13, DATA2), (0x03, STRING), (0x1b, STRING), (0x11, ADDR), (0x12, DATA8), (0x10, OFFSET)]),
    (BASE,       0x24, false, &[(0x03, STRING), (0x0b, DATA1), (0x3e, DATA1)]),
    (POINTER,    0x0f, false, &[(0x49, REF4), (0x0b, DATA1)]),
    (VOID_PTR,   0x0f, false, &[(0x0b, DATA1)]),
    (STRUCT,     0x13, true,  &[(0x03, STRING), (0x0b, UDATA)]),
    (UNKNOWN,    0x13, false, &[(0x03, STRING), (0x3c, PRESENT)]),
    (UNION,      0x17, true,  &[(0x03, STRING), (0x0b, UDATA)]),
    (MEMBER,     0x0d, false, &[(0x03, STRING), (0x49, REF4), (0x38, UDATA)]),
    (BITS,       0x0d, false, &[(0x03, STRING), (0x49, REF4), (0x0d, DATA1), (0x6b, UDATA)]),
    (ARRAY,      0x01, true,  &[(0x49, REF4)]),
    (RANGE,      0x21, false, &[(0x37, UDATA)]),
    (FN_TYPE,    0x15, false, &[(0x27, PRESENT)]),
    (FUNCTION,   0x2e, true,  &[(0x03, STRING), (0x11, ADDR), (0x12, DATA4), (0x3a, UDATA), (0x3b, UDATA), (0x40, EXPR), (0x49, REF4)]),
    (PROCEDURE,  0x2e, true,  &[(0x03, STRING), (0x11, ADDR), (0x12, DATA4), (0x3a, UDATA), (0x3b, UDATA), (0x40, EXPR)]),
    (PARAMETER,  0x05, false, &[(0x03, STRING), (0x49, REF4), (0x02, EXPR)]),
    (VARIABLE,   0x34, false, &[(0x03, STRING), (0x49, REF4), (0x02, EXPR)]),
    (BLOCK,      0x0b, true,  &[(0x11, ADDR), (0x12, DATA4)]),
    (BLOCKS,     0x0b, true,  &[(0x55, OFFSET)]),
];
const UNIT: u8 = 1;
const BASE: u8 = 2;
const POINTER: u8 = 3;
const VOID_PTR: u8 = 4;
const STRUCT: u8 = 5;
const UNKNOWN: u8 = 6;
const UNION: u8 = 7;
const MEMBER: u8 = 8;
const BITS: u8 = 9;
const ARRAY: u8 = 10;
const RANGE: u8 = 11;
const FN_TYPE: u8 = 12;
const FUNCTION: u8 = 13;
const PROCEDURE: u8 = 14;
const PARAMETER: u8 = 15;
const VARIABLE: u8 = 16;
const BLOCK: u8 = 17;
const BLOCKS: u8 = 18;

const ADDR: u8 = 0x01;
const DATA2: u8 = 0x05;
const DATA4: u8 = 0x06;
const DATA8: u8 = 0x07;
const STRING: u8 = 0x08;
const DATA1: u8 = 0x0b;
const UDATA: u8 = 0x0f;
const REF4: u8 = 0x13;
const OFFSET: u8 = 0x17;
const EXPR: u8 = 0x18;
const PRESENT: u8 = 0x19;

const OP_ADDR: u8 = 0x03;
const OP_DEREF: u8 = 0x06;
const OP_FBREG: u8 = 0x91;

/// The register a frame is found by, as DWARF numbers it: `rbp`, or `x29`.
const FRAME: u8 = if cfg!(target_arch = "aarch64") { 29 } else { 6 };
const OP_REG: u8 = 0x50;

/// `DW_LANG_C11`: the names and the types are the C's, as in a build through it.
const LANGUAGE: u16 = 0x1d;

/// Which section of the four a place is in, and where in it.
#[derive(Clone, Copy)]
enum To {
    Code(u64),
    Data(SymbolId),
    Abbrevs,
    Lines,
    Ranges(u32),
}

/// The sections as they are written.
pub struct Info<'a> {
    info: Vec<u8>,
    ranges: Vec<u8>,
    lines: Vec<u8>,
    in_info: Vec<(usize, To)>,
    in_lines: Vec<(usize, To)>,
    /// What each file is called on disk, where that is not what the C calls it.
    real: &'a HashMap<String, String>,
    files: Vec<String>,
    file_numbers: FastMap<String, u32>,
    types: Vec<Vec<u8>>,
    type_numbers: FastMap<Vec<u8>, u32>,
    /// Where in `info` each type is named, to be filled in once they are all written.
    named: Vec<(usize, u32)>,
    /// The line table's sequence open: the address, file and line it is at.
    row: Option<(u64, u32, u32)>,
}

fn uleb(out: &mut Vec<u8>, mut n: u64) {
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

fn sleb(out: &mut Vec<u8>, mut n: i64) {
    loop {
        let b = n as u8 & 0x7f;
        n >>= 7;
        if n == 0 && b & 0x40 == 0 || n == -1 && b & 0x40 != 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn text(out: &mut Vec<u8>, s: &[u8]) {
    out.extend(s.iter().filter(|b| **b != 0));
    out.push(0);
}

impl<'a> Info<'a> {
    /// `size` is how much code there is, in the one section that all of it is in.
    pub fn new(real: &'a HashMap<String, String>, size: u64) -> Info<'a> {
        let mut i = Info {
            info: Vec::new(),
            ranges: Vec::new(),
            lines: Vec::new(),
            in_info: Vec::new(),
            in_lines: Vec::new(),
            real,
            files: Vec::new(),
            file_numbers: FastMap::default(),
            types: Vec::new(),
            type_numbers: FastMap::default(),
            named: Vec::new(),
            row: None,
        };
        // The unit's length, once that is known; the version; where its abbreviations are.
        i.info.extend([0, 0, 0, 0, 4, 0]);
        i.offset(To::Abbrevs);
        i.info.extend([8, UNIT]);
        text(&mut i.info, b"dz (Cranelift)");
        i.info.extend(LANGUAGE.to_le_bytes());
        text(&mut i.info, b"dazzle");
        let here = std::env::current_dir().map(|d| d.display().to_string().replace('\\', "/"));
        text(&mut i.info, here.unwrap_or_default().as_bytes());
        i.address(To::Code(0));
        i.info.extend(size.to_le_bytes());
        i.offset(To::Lines);
        i
    }

    fn address(&mut self, to: To) {
        self.in_info.push((self.info.len(), to));
        self.info.extend([0; 8]);
    }

    fn offset(&mut self, to: To) {
        self.in_info.push((self.info.len(), to));
        self.info.extend([0; 4]);
    }

    fn type_number(&mut self, t: &[u8]) -> u32 {
        if let Some(n) = self.type_numbers.get(t) {
            return *n;
        }
        let n = self.types.len() as u32;
        self.types.push(t.to_vec());
        self.type_numbers.insert(t.to_vec(), n);
        n
    }

    fn name_type(&mut self, n: u32) {
        self.named.push((self.info.len(), n));
        self.info.extend([0; 4]);
    }

    fn file(&mut self, name: &str) -> u32 {
        if let Some(n) = self.file_numbers.get(name) {
            return *n;
        }
        self.files.push(self.real.get(name).cloned().unwrap_or_else(|| name.to_owned()));
        // They are numbered from 1.
        let n = self.files.len() as u32;
        self.file_numbers.insert(name.to_owned(), n);
        n
    }

    /// The function at `at` in the code, by what it told of itself.
    pub fn function(&mut self, at: u64, told: &[u8]) -> Option<()> {
        let mut b = Bytes(told);
        let size = b.u32()?;
        let mut files = Vec::new();
        for _ in 0..b.u32()? {
            files.push(self.file(std::str::from_utf8(b.sized()?).ok()?));
        }
        let mut head = (1, 0);
        let rows = b.u32()?;
        if rows == 0 {
            self.end_rows();
        }
        for i in 0..rows {
            let (from, file, line) = (b.u32()?, *files.get(b.u32()? as usize)?, b.u32()?);
            if i == 0 {
                head = (file, line);
            }
            self.row(at + u64::from(from), file, line);
        }
        if rows > 0 {
            // Until where the next begins: what is between them is of neither.
            self.until(at + u64::from(size));
        }
        let mut types = Vec::new();
        for _ in 0..b.u32()? {
            types.push(self.type_number(b.sized()?));
        }
        let name = b.sized()?;
        let result = b.u32()?;
        let result = types.get(result as usize).copied();
        self.info.push(if result.is_some() { FUNCTION } else { PROCEDURE });
        text(&mut self.info, name);
        self.address(To::Code(at));
        put(&mut self.info, size);
        uleb(&mut self.info, u64::from(head.0));
        uleb(&mut self.info, u64::from(head.1));
        self.info.extend([1, OP_REG + FRAME]);
        if let Some(t) = result {
            self.name_type(t);
        }
        // How many scopes are left in each of those open.
        let mut left: Vec<u32> = Vec::new();
        loop {
            let ranges = b.u32()?;
            if !left.is_empty() {
                if ranges == 1 {
                    let (from, to) = (b.u32()?, b.u32()?);
                    self.info.push(BLOCK);
                    self.address(To::Code(at + u64::from(from)));
                    put(&mut self.info, to - from);
                } else {
                    self.info.push(BLOCKS);
                    self.offset(To::Ranges(self.ranges.len() as u32));
                    for _ in 0..ranges {
                        for _ in 0..2 {
                            // From the unit's own address, which is where the code begins.
                            self.ranges.extend((at + u64::from(b.u32()?)).to_le_bytes());
                        }
                    }
                    self.ranges.extend([0; 16]);
                }
            }
            for _ in 0..b.u32()? {
                let name = b.sized()?;
                let (ty, how, place) = (b.u32()?, b.u32()?, b.u32()? as i32);
                self.info.push(if how & 2 != 0 { PARAMETER } else { VARIABLE });
                text(&mut self.info, name);
                self.name_type(*types.get(ty as usize)?);
                let mut e = vec![OP_FBREG];
                sleb(&mut e, i64::from(place));
                if how & 1 != 0 {
                    e.push(OP_DEREF);
                }
                uleb(&mut self.info, e.len() as u64);
                self.info.extend(e);
            }
            left.push(b.u32()?);
            while let Some(n) = left.last_mut() {
                if *n > 0 {
                    *n -= 1;
                    break;
                }
                self.info.push(0);
                left.pop();
            }
            if left.is_empty() {
                return Some(());
            }
        }
    }

    /// The static `symbol`.
    pub fn global(&mut self, name: &str, ty: &[u8], symbol: SymbolId) {
        self.info.push(VARIABLE);
        text(&mut self.info, name.as_bytes());
        let ty = self.type_number(ty);
        self.name_type(ty);
        self.info.extend([9, OP_ADDR]);
        self.address(To::Data(symbol));
    }

    // --- the line table

    fn row(&mut self, at: u64, file: u32, line: u32) {
        let (was, in_file, on) = match self.row {
            Some(r) => r,
            None => {
                self.lines.extend([0, 9, 2]);
                self.in_lines.push((self.lines.len(), To::Code(at)));
                self.lines.extend([0; 8]);
                (at, 1, 1)
            }
        };
        self.row = Some((at, file, line));
        if file != in_file {
            self.lines.push(4);
            uleb(&mut self.lines, u64::from(file));
        }
        let (by, down) = (at - was, i64::from(line) - i64::from(on));
        // One byte says a short step of both.
        if (-5..9).contains(&down) && by <= 17 {
            let code = (down + 5) as u64 + 14 * by + 13;
            if code <= 255 {
                self.lines.push(code as u8);
                return;
            }
        }
        if down != 0 {
            self.lines.push(3);
            sleb(&mut self.lines, down);
        }
        if by != 0 {
            self.lines.push(2);
            uleb(&mut self.lines, by);
        }
        self.lines.push(1);
    }

    /// The code up to `at` is the last row's, and what is after it is another function's.
    fn until(&mut self, at: u64) {
        if let Some((was, ..)) = self.row.take() {
            self.lines.push(2);
            uleb(&mut self.lines, at - was);
            self.lines.extend([0, 1, 1]);
        }
    }

    fn end_rows(&mut self) {
        self.row = None;
    }

    /// The types, each struct as `layout` says it is, and the end of it all, into `object`, whose code
    /// is in `code`.
    pub fn finish(
        mut self,
        object: &mut Object<'_>,
        code: SymbolId,
        layout: &mut dyn FnMut(&str) -> Option<Rc<[u8]>>,
    ) -> Result<(), String> {
        let mut places: Vec<u32> = Vec::new();
        while let Some(t) = self.types.get(places.len()).cloned() {
            places.push(self.info.len() as u32);
            self.one_type(&t, layout).ok_or("a type a debugger cannot be told of")?;
        }
        self.info.push(0);
        for (at, n) in &self.named {
            self.info[*at..at + 4].copy_from_slice(&places[*n as usize].to_le_bytes());
        }
        let length = self.info.len() as u32 - 4;
        self.info[..4].copy_from_slice(&length.to_le_bytes());

        // The line table's head, now that every file is known.
        let mut head = vec![1, 1, 1, -5i8 as u8, 14, 13, 0, 1, 1, 1, 1, 0, 0, 0, 1, 0, 0, 1, 0];
        for f in &self.files {
            text(&mut head, f.as_bytes());
            head.extend([0, 0, 0]);
        }
        head.push(0);
        let mut lines = Vec::with_capacity(10 + head.len() + self.lines.len());
        put(&mut lines, (6 + head.len() + self.lines.len()) as u32);
        lines.extend([4, 0]);
        put(&mut lines, head.len() as u32);
        lines.extend(head);
        let before = lines.len();
        lines.extend(&self.lines);
        for (at, _) in &mut self.in_lines {
            *at += before;
        }

        let mut abbrevs = Vec::new();
        for (n, tag, children, attributes) in ABBREVS {
            abbrevs.extend([*n, *tag, u8::from(*children)]);
            for (name, form) in *attributes {
                abbrevs.extend([*name, *form]);
            }
            abbrevs.extend([0, 0]);
        }
        abbrevs.push(0);

        // In a Mach-O object a place in another of these sections is only a number.
        let mach = object.format() == BinaryFormat::MachO;
        if mach {
            for (at, to) in &self.in_info {
                if let To::Ranges(n) = to {
                    self.info[*at..at + 4].copy_from_slice(&n.to_le_bytes());
                }
            }
        }
        let mut section = |name: &str, bytes: &[u8]| {
            let (segment, name) = match mach {
                true => (b"__DWARF".to_vec(), format!("__{name}")),
                false => (Vec::new(), format!(".{name}")),
            };
            let s = object.add_section(segment, name.into_bytes(), SectionKind::Debug);
            object.append_section_data(s, bytes, 1);
            (s, object.section_symbol(s))
        };
        let (_, abbrevs) = section("debug_abbrev", &abbrevs);
        let (info, _) = section("debug_info", &self.info);
        let (line, in_line) = section("debug_line", &lines);
        let (_, ranges) = section("debug_ranges", &self.ranges);
        for (section, all) in [(info, &self.in_info), (line, &self.in_lines)] {
            for (at, to) in all {
                if mach && !matches!(to, To::Code(_) | To::Data(_)) {
                    continue;
                }
                let (symbol, addend, size) = match to {
                    To::Code(at) => (code, *at as i64, 64),
                    To::Data(s) => (*s, 0, 64),
                    To::Abbrevs => (abbrevs, 0, 32),
                    To::Lines => (in_line, 0, 32),
                    To::Ranges(at) => (ranges, i64::from(*at), 32),
                };
                let flags = RelocationFlags::Generic {
                    kind: RelocationKind::Absolute,
                    encoding: RelocationEncoding::Generic,
                    size,
                };
                let r = Relocation { offset: *at as u64, symbol, addend, flags };
                object.add_relocation(section, r).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    fn one_type(
        &mut self,
        t: &[u8],
        layout: &mut dyn FnMut(&str) -> Option<Rc<[u8]>>,
    ) -> Option<()> {
        let (&kind, rest) = t.split_first()?;
        match kind {
            mark::BOOL | mark::SIGNED | mark::UNSIGNED | mark::FLOAT => {
                let size = rest.first().copied().unwrap_or(1);
                // `DW_ATE_…`: a byte is one of C's characters, as `int8_t` is.
                let (name, encoding) = match (kind, size) {
                    (mark::BOOL, _) => ("bool".to_owned(), 2),
                    (mark::FLOAT, 4) => ("float".to_owned(), 4),
                    (mark::FLOAT, _) => ("double".to_owned(), 4),
                    (mark::SIGNED, n) => (format!("int{}_t", n * 8), if n == 1 { 6 } else { 5 }),
                    (_, n) => (format!("uint{}_t", n * 8), if n == 1 { 8 } else { 7 }),
                };
                self.info.push(BASE);
                text(&mut self.info, name.as_bytes());
                self.info.extend([size, encoding]);
            }
            mark::PTR if rest == [mark::VOID] => self.info.extend([VOID_PTR, 8]),
            mark::PTR => {
                let of = self.type_number(rest);
                self.info.push(POINTER);
                self.name_type(of);
                self.info.push(8);
            }
            mark::ARRAY => {
                let (n, of) = rest.split_at_checked(8)?;
                let of = self.type_number(of);
                self.info.push(ARRAY);
                self.name_type(of);
                self.info.push(RANGE);
                uleb(&mut self.info, u64::from_le_bytes(n.try_into().ok()?));
                self.info.push(0);
            }
            mark::STRUCT => {
                let name = std::str::from_utf8(rest).ok()?;
                let Some(l) = layout(name) else {
                    self.info.push(UNKNOWN);
                    text(&mut self.info, rest);
                    return Some(());
                };
                let mut b = Bytes(&l);
                self.info.push(if b.u32()? != 0 { UNION } else { STRUCT });
                text(&mut self.info, rest);
                uleb(&mut self.info, u64::from(b.u32()?));
                for _ in 0..b.u32()? {
                    let (name, at, bits) = (b.sized()?, b.u32()?, b.u32()?);
                    let ty = self.type_number(b.sized()?);
                    let count = bits as u8;
                    self.info.push(if count > 0 { BITS } else { MEMBER });
                    text(&mut self.info, name);
                    self.name_type(ty);
                    if count > 0 {
                        self.info.push(count);
                        uleb(&mut self.info, u64::from(at) * 8 + u64::from(bits >> 8));
                    } else {
                        uleb(&mut self.info, u64::from(at));
                    }
                }
                self.info.push(0);
            }
            // `void` alone is named by nothing.
            _ => self.info.extend([FN_TYPE]),
        }
        Some(())
    }
}
