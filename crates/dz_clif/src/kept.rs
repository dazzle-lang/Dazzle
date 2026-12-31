//! The machine code of the last build, used again where nothing it was made from has changed
//! (T-1062). Reading and lowering every function is nearly all of what this backend does, and an
//! edit changes a few of thousands.
//!
//! **What a function's code is made from** ([`Keys`]) is its own text and what the names in it
//! are: the types they are of, down to the last field; the prototypes of the functions and the
//! declarations of the globals; never what is in another function. All of it is text `dz_c` made,
//! so a function's key is a hash of its text and of those of the names in it, found without
//! reading it as C. A name of a C header's is not in that text, so a function that has one, or
//! whose types do, has no key and is lowered every time.
//!
//! **What its code asked for** is kept with it, in order: the functions, globals and literals it
//! names, and where a thread's static is. Asked for again, they are given the numbers a build
//! from nothing gives them, and so the object is the same, byte for byte. Where a thread's static
//! has moved, the function is lowered again.

use std::borrow::Cow;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use cranelift_codegen::binemit::Reloc;
use cranelift_codegen::ir::KnownSymbol;
use cranelift_module::{DataId, FuncId, ModuleReloc, ModuleRelocTarget};
use dz_c::{Pieces, ProgramText};

use crate::plain;
use crate::program::{Program, LINE, SITE};
use crate::token::{FastMap, Names, Sym};

/// The hash of what a name is, or none for one whose changes are not seen here.
type Sign = Option<u64>;

fn hash(what: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    what.hash(&mut h);
    h.finish()
}

/// `f` of each of `items`, in order, a part of them on each of a few cores.
fn over<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
    let part = items.len().div_ceil(cores).max(64);
    std::thread::scope(|scope| {
        let parts: Vec<_> = items
            .chunks(part)
            .map(|c| scope.spawn(|| c.iter().map(&f).collect::<Vec<R>>()))
            .collect();
        parts.into_iter().flat_map(|p| p.join().expect("hashing does not panic")).collect()
    })
}

/// The types, each to be given a hash of all it is made of: its own text, and that of every type
/// it names. Two that name each other have one between them (Tarjan's strongly connected parts).
struct Types {
    /// Of each: its text's hash, or none where a header's name is in it; and the types it names.
    own: Vec<(Sign, Vec<usize>)>,
    seen: Vec<usize>,
    low: Vec<usize>,
    open: Vec<usize>,
    next: usize,
    deep: Vec<Option<Sign>>,
}

impl Types {
    fn visit(&mut self, v: usize) {
        self.next += 1;
        (self.seen[v], self.low[v]) = (self.next, self.next);
        self.open.push(v);
        for i in 0..self.own[v].1.len() {
            let w = self.own[v].1[i];
            if self.seen[w] == 0 {
                self.visit(w);
                self.low[v] = self.low[v].min(self.low[w]);
            } else if self.deep[w].is_none() {
                self.low[v] = self.low[v].min(self.seen[w]);
            }
        }
        if self.low[v] != self.seen[v] {
            return;
        }
        let from = self.open.iter().rposition(|&w| w == v).unwrap_or(0);
        let part = self.open.split_off(from);
        let mut whole: Vec<Sign> = Vec::new();
        for &w in &part {
            whole.push(self.own[w].0);
            // One of this part has none yet, and its text is in.
            whole.extend(self.own[w].1.iter().filter_map(|&x| self.deep[x]));
        }
        whole.sort_unstable();
        whole.dedup();
        // `None` sorts first.
        let sign = whole.first().and_then(|s| *s).map(|_| hash(&whole));
        for w in part {
            self.deep[w] = Some(sign);
        }
    }
}

/// The key of every function that can be kept, by its name.
pub struct Keys<'p> {
    of: FastMap<&'p str, Sign>,
    /// The runtime's own functions, the same in every program of one `dz`, which the file says it
    /// is of.
    runtime: FastMap<String, ()>,
    /// The hash of all that each type is made of.
    types: FastMap<&'p str, Sign>,
}

/// What a declaration says is the same whatever it is set to.
fn head(text: &str, end: char) -> &str {
    text.split_once(end).map_or(text, |(head, _)| head)
}

/// A function without the lines before it: which of the program's it is on, and what a trace says.
fn siteless(mut def: &str) -> &str {
    while let Some((line, rest)) = def.split_once('\n') {
        if !line.starts_with(LINE) && !line.starts_with(SITE) {
            break;
        }
        def = rest;
    }
    def
}

/// A declaration's text without its `#line`s: where it is says nothing of what it is.
fn lineless(text: &str) -> Cow<'_, str> {
    if !text.contains(LINE) {
        return Cow::Borrowed(text);
    }
    let kept = text.split_inclusive('\n').filter(|l| !l.trim_start().starts_with(LINE));
    Cow::Owned(kept.collect())
}

impl<'p> Keys<'p> {
    /// The keys of the functions of `pieces`, in the program `prog`, read as far as what is
    /// around them.
    pub fn new(pieces: &'p Pieces, text: &ProgramText, prog: &Program<'p>) -> Keys<'p> {
        let own: FastMap<String, ()> =
            prog.own().map(|s| (prog.names.name(s).to_string(), ())).collect();
        let foreign = prog.foreign_names();
        let foreign = |w: &str| foreign.contains_key(w);

        let types: Vec<_> = pieces.types.iter().collect();
        let place: FastMap<&str, usize> =
            types.iter().enumerate().map(|(i, (n, _))| (n.as_str(), i)).collect();
        let read = over(&types, |(_, t)| {
            let mut names = Vec::new();
            let mut whole = true;
            let def = lineless(&t.def);
            for w in dz_c::names_in(&def).chain(t.forward.iter().flat_map(|f| dz_c::names_in(f))) {
                names.extend(place.get(w));
                whole &= !foreign(w);
            }
            names.sort_unstable();
            names.dedup();
            (whole.then(|| hash((&def, &t.forward))), names)
        });
        let n = types.len();
        let mut graph = Types {
            own: read,
            seen: vec![0; n],
            low: vec![0; n],
            open: Vec::new(),
            next: 0,
            deep: vec![None; n],
        };
        for v in 0..n {
            if graph.seen[v] == 0 {
                graph.visit(v);
            }
        }
        let deep: FastMap<&str, Sign> =
            types.iter().zip(&graph.deep).map(|((n, _), d)| (n.as_str(), d.flatten())).collect();
        // A declaration: its text, and the types it names.
        let declared = |text: &str| -> Sign {
            let text = &*lineless(text);
            let mut h = DefaultHasher::new();
            text.hash(&mut h);
            for w in dz_c::names_in(text) {
                if let Some(sign) = deep.get(w) {
                    (*sign)?.hash(&mut h);
                } else if foreign(w) {
                    return None;
                }
            }
            Some(h.finish())
        };

        let fns: Vec<_> = pieces.fns.iter().collect();
        // One that gives a number is that number in what calls it.
        let of_fns = over(&fns, |(_, f)| {
            let number = plain::number(&f.def);
            Some(hash((declared(&f.proto)?, declared(head(siteless(&f.def), '{'))?, number)))
        });
        let helpers: Vec<_> = pieces.helpers.iter().collect();
        // One may be more than a function.
        let of_helpers =
            over(&helpers, |(_, h)| Some(hash((declared(&h.proto)?, declared(&h.def)?))));
        let mut signs: FastMap<&str, Sign> = FastMap::default();
        signs.reserve(n + 2 * (fns.len() + helpers.len()));
        // Where one is moved is in it, and in no function that has its address.
        signs.extend(pieces.locations.keys().map(|n| (n.as_str(), Some(0))));
        signs.extend(pieces.strings.iter().map(|(n, t)| (n.as_str(), Some(hash(t)))));
        signs.extend(pieces.natives.iter().map(|(n, t)| (n.as_str(), declared(t))));
        signs.extend(pieces.tables.iter().map(|(n, t)| (n.as_str(), declared(head(t, '=')))));
        signs.extend(helpers.iter().zip(&of_helpers).map(|((n, _), s)| (n.as_str(), *s)));
        signs.extend(fns.iter().zip(&of_fns).map(|((n, _), s)| (n.as_str(), *s)));
        signs.extend(&deep);
        // What the program's own text defines is seen in the declarations of its statics alone.
        signs.extend(own.keys().map(|n| (n.as_str(), None)));
        for line in &text.externs {
            let sign = declared(line);
            for w in dz_c::names_in(line) {
                if own.contains_key(w) {
                    signs.insert(w, sign);
                }
            }
        }

        let key = |def: &str, words: &str| -> Sign {
            let mut h = DefaultHasher::new();
            def.hash(&mut h);
            for w in words.split(' ') {
                match signs.get(dz_c::piece_of(w)) {
                    Some(sign) => (*sign)?.hash(&mut h),
                    None if foreign(w) => return None,
                    None => {}
                }
            }
            Some(h.finish())
        };
        let of_helpers = over(&helpers, |(_, h)| key(&h.def, &h.words));
        let of_fns = over(&fns, |(_, f)| key(&f.def, &f.words));
        let mut of: FastMap<&str, Sign> = FastMap::default();
        of.reserve(fns.len() + helpers.len());
        of.extend(helpers.iter().zip(of_helpers).map(|((n, _), k)| (n.as_str(), k)));
        of.extend(fns.iter().zip(of_fns).map(|((n, _), k)| (n.as_str(), k)));
        for n in own.keys() {
            of.remove(n.as_str());
        }
        let runtime = prog.runtime().map(|s| (prog.names.name(s).to_string(), ())).collect();
        Keys { of, runtime, types: deep }
    }

    /// The key of the function `name`; none where that is not known, as of a closure's, which is
    /// written in the text of the function it is in.
    fn of(&self, name: &str) -> Sign {
        match self.runtime.contains_key(name) {
            true => Some(0),
            false => self.of.get(name).copied().flatten(),
        }
    }
}

/// Something a function's code names.
#[derive(Clone)]
pub enum Asked {
    Func(Sym, FuncId),
    Global(Sym, DataId),
    Text(Rc<[u8]>, DataId),
    /// Where the static of a thread's own is.
    Thread(Sym, u64),
    /// Something that is not kept.
    Other,
}

impl Asked {
    pub fn is(&self, other: &Asked) -> bool {
        match (self, other) {
            (Asked::Thread(a, _), Asked::Thread(b, _)) => a == b,
            (Asked::Other, Asked::Other) => true,
            _ => self.number().is_some_and(|n| other.number() == Some(n)),
        }
    }

    /// What Cranelift calls it.
    fn number(&self) -> Option<(u32, u32)> {
        match self {
            Asked::Func(_, id) => Some((0, id.as_u32())),
            Asked::Global(_, id) | Asked::Text(_, id) => Some((1, id.as_u32())),
            Asked::Thread(..) | Asked::Other => None,
        }
    }
}

/// A function's code, ready for the object.
pub struct Code<'k> {
    pub id: FuncId,
    pub align: u64,
    pub bytes: Cow<'k, [u8]>,
    pub relocs: Vec<ModuleReloc>,
    /// What a debugger is told of it (`debug.rs`), or nothing.
    pub told: Cow<'k, [u8]>,
}

/// A function of the last build's.
#[derive(Clone, Copy)]
pub struct Was<'k> {
    key: u64,
    align: u32,
    code: &'k [u8],
    asked: &'k [u8],
    relocs: &'k [u8],
    told: &'k [u8],
}

/// How the file begins, before what it was built by.
const FORMAT: &str = "dz code 3";

/// The relocations a function's code has, by their place here.
const RELOCS: [Reloc; 10] = [
    Reloc::Abs8,
    Reloc::X86PCRel4,
    Reloc::X86CallPCRel4,
    Reloc::X86CallPLTRel4,
    Reloc::X86GOTPCRel4,
    Reloc::Abs4,
    Reloc::Arm64Call,
    Reloc::Aarch64AdrGotPage21,
    Reloc::Aarch64Ld64GotLo12Nc,
    Reloc::X86SecRel,
];

const FUNC: u8 = 0;
const GLOBAL: u8 = 1;
const TEXT: u8 = 2;
const THREAD: u8 = 3;

/// What is left of the file to read; nothing is given past its end.
pub struct Bytes<'k>(pub &'k [u8]);

impl<'k> Bytes<'k> {
    fn take(&mut self, n: usize) -> Option<&'k [u8]> {
        let (taken, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(taken)
    }

    fn number<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    pub fn u32(&mut self) -> Option<u32> {
        self.number().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.number().map(u64::from_le_bytes)
    }

    pub fn sized(&mut self) -> Option<&'k [u8]> {
        let n = self.u32()?;
        self.take(n as usize)
    }
}

fn put_sized(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend((bytes.len() as u32).to_le_bytes());
    out.extend(bytes);
}

/// Structs by name, with the hash of what each is made of and how it is laid out.
pub type Layouts = Vec<(String, u64, Rc<[u8]>)>;

/// The last build's functions, and this one's as they are made.
pub struct Kept<'k> {
    built_by: String,
    keys: Keys<'k>,
    names: Vec<&'k str>,
    /// The numbers of those names in this build, once asked for.
    syms: Vec<Option<Sym>>,
    was: FastMap<&'k str, Was<'k>>,
    /// How each struct that a debugger was told of was laid out, and the hash of what it was made of.
    layouts: FastMap<&'k str, (u64, &'k [u8])>,
    /// Every function that may be kept, by its number.
    now: FastMap<u32, Now<'k>>,
}

/// A function of this build's that the next may use again.
struct Now<'k> {
    name: Sym,
    key: u64,
    asked: Vec<Asked>,
    /// Where it is the last build's: its relocations, as the file has them.
    last: Option<&'k [u8]>,
}

impl<'k> Kept<'k> {
    /// `last` is the file the last build left, empty where there is none; what is not a file of
    /// `built_by` is as if there were none.
    pub fn new(built_by: String, last: &'k [u8], keys: Keys<'k>) -> Kept<'k> {
        let mut kept = Kept {
            built_by: format!("{FORMAT}\n{built_by}"),
            keys,
            names: Vec::new(),
            syms: Vec::new(),
            was: FastMap::default(),
            layouts: FastMap::default(),
            now: FastMap::default(),
        };
        if kept.read(last).is_none() {
            (kept.names, kept.was) = (Vec::new(), FastMap::default());
            kept.layouts = FastMap::default();
        }
        kept.syms = vec![None; kept.names.len()];
        kept
    }

    fn read(&mut self, last: &'k [u8]) -> Option<()> {
        let mut b = Bytes(last);
        if b.sized()? != self.built_by.as_bytes() {
            return None;
        }
        for _ in 0..b.u32()? {
            self.names.push(std::str::from_utf8(b.sized()?).ok()?);
        }
        for _ in 0..b.u32()? {
            let name = *self.names.get(b.u32()? as usize)?;
            let (key, align) = (b.u64()?, b.u32()?);
            let (code, asked, relocs, told) = (b.sized()?, b.sized()?, b.sized()?, b.sized()?);
            self.was.insert(name, Was { key, align, code, asked, relocs, told });
        }
        for _ in 0..b.u32()? {
            let name = std::str::from_utf8(b.sized()?).ok()?;
            self.layouts.insert(name, (b.u64()?, b.sized()?));
        }
        Some(())
    }

    /// The hash of what the type `name` is made of, if that is all the program's own.
    pub fn type_sign(&self, name: &str) -> Option<u64> {
        self.keys.types.get(name).copied().flatten()
    }

    /// How the struct `name` was laid out, where it is still made of what `sign` is of.
    pub fn layout(&self, name: &str, sign: u64) -> Option<&'k [u8]> {
        self.layouts.get(name).filter(|(s, _)| *s == sign).map(|(_, l)| *l)
    }

    pub fn key(&self, name: &str) -> Option<u64> {
        self.keys.of(name)
    }

    /// Whether the last build has code for the function `name`, whose key is `key`.
    pub fn has(&self, name: &str, key: u64) -> Option<Was<'k>> {
        self.was.get(name).filter(|w| w.key == key).copied()
    }

    /// What the code `was` asks for, in order.
    pub fn asked(&mut self, was: Was<'k>, names: &mut Names) -> Option<Vec<Ask<'k>>> {
        let mut b = Bytes(was.asked);
        let mut out = Vec::new();
        while !b.0.is_empty() {
            let [kind] = b.number()?;
            if kind == TEXT {
                out.push(Ask::Text(b.sized()?));
                continue;
            }
            let n = b.u32()? as usize;
            let name = *self.names.get(n)?;
            let s = *self.syms[n].get_or_insert_with(|| names.sym(name));
            out.push(match kind {
                FUNC => Ask::Func(s),
                GLOBAL => Ask::Global(s),
                THREAD => Ask::Thread(s, b.u64()?),
                _ => return None,
            });
        }
        Some(out)
    }

    /// The code `was` as the function `id`, now that what it asked for has the numbers in
    /// `asked`.
    pub fn code(
        &mut self,
        was: Was<'k>,
        (name, id, key): (Sym, FuncId, u64),
        asked: Vec<Asked>,
    ) -> Option<Code<'k>> {
        let mut b = Bytes(was.relocs);
        let mut relocs = Vec::new();
        while !b.0.is_empty() {
            let offset = b.u32()?;
            let [kind, own] = b.number()?;
            let to = b.u32()?;
            let name = match own {
                0 => {
                    let (namespace, index) = asked.get(to as usize)?.number()?;
                    ModuleRelocTarget::User { namespace, index }
                }
                2 => ModuleRelocTarget::KnownSymbol(KnownSymbol::CoffTlsIndex),
                _ => ModuleRelocTarget::FunctionOffset(id, to),
            };
            let addend = b.u64()? as i64;
            relocs.push(ModuleReloc { offset, kind: *RELOCS.get(kind as usize)?, name, addend });
        }
        self.now.insert(id.as_u32(), Now { name, key, asked, last: Some(was.relocs) });
        Some(Code {
            id,
            align: u64::from(was.align),
            bytes: Cow::Borrowed(was.code),
            relocs,
            told: Cow::Borrowed(was.told),
        })
    }

    /// The function `id` was lowered, and its code asks for `asked`.
    pub fn lowered(&mut self, (name, id, key): (Sym, FuncId, u64), asked: Vec<Asked>) {
        if !asked.iter().any(|a| matches!(a, Asked::Other)) {
            self.now.insert(id.as_u32(), Now { name, key, asked, last: None });
        }
    }

    /// The file for the next build, of the functions of `codes` and how each struct in `layouts` is
    /// laid out; none where it is the one there is already.
    pub fn write(&self, codes: &[Code<'_>], names: &Names, layouts: &Layouts) -> Option<Vec<u8>> {
        let again = self.now.values().filter(|n| n.last.is_some()).count();
        if again == self.now.len() && again == self.was.len() {
            return None;
        }
        let mut numbers: FastMap<Sym, u32> = FastMap::default();
        let mut used: Vec<Sym> = Vec::new();
        let mut number = |s: Sym| {
            *numbers.entry(s).or_insert_with(|| {
                used.push(s);
                used.len() as u32 - 1
            })
        };
        let mut fns = Vec::with_capacity(codes.iter().map(|c| c.bytes.len() + 256).sum());
        let (mut count, mut asks, mut relocs) = (0u32, Vec::new(), Vec::new());
        for c in codes {
            let Some(Now { name, key, asked, last }) = self.now.get(&c.id.as_u32()) else {
                continue;
            };
            relocs.clear();
            match last {
                Some(last) => relocs.extend_from_slice(last),
                None if put_relocs(&mut relocs, c, asked).is_none() => continue,
                None => {}
            }
            asks.clear();
            for a in asked {
                match a {
                    Asked::Text(bytes, _) => {
                        asks.push(TEXT);
                        put_sized(&mut asks, bytes);
                    }
                    Asked::Func(s, _) => {
                        asks.push(FUNC);
                        asks.extend(number(*s).to_le_bytes());
                    }
                    Asked::Global(s, _) => {
                        asks.push(GLOBAL);
                        asks.extend(number(*s).to_le_bytes());
                    }
                    Asked::Thread(s, at) => {
                        asks.push(THREAD);
                        asks.extend(number(*s).to_le_bytes());
                        asks.extend(at.to_le_bytes());
                    }
                    Asked::Other => {}
                }
            }
            count += 1;
            fns.extend(number(*name).to_le_bytes());
            fns.extend(key.to_le_bytes());
            fns.extend((c.align as u32).to_le_bytes());
            put_sized(&mut fns, &c.bytes);
            put_sized(&mut fns, &asks);
            put_sized(&mut fns, &relocs);
            put_sized(&mut fns, &c.told);
        }
        let mut out = Vec::with_capacity(fns.len() + used.len() * 48);
        put_sized(&mut out, self.built_by.as_bytes());
        out.extend((used.len() as u32).to_le_bytes());
        for s in used {
            put_sized(&mut out, names.name(s).as_bytes());
        }
        out.extend(count.to_le_bytes());
        out.extend(fns);
        out.extend((layouts.len() as u32).to_le_bytes());
        for (name, sign, layout) in layouts {
            put_sized(&mut out, name.as_bytes());
            out.extend(sign.to_le_bytes());
            put_sized(&mut out, layout);
        }
        Some(out)
    }
}

/// A function's relocations as the file has them; none where one is of a kind it does not know.
fn put_relocs(out: &mut Vec<u8>, c: &Code<'_>, asked: &[Asked]) -> Option<()> {
    let places: FastMap<(u32, u32), u32> =
        asked.iter().zip(0..).filter_map(|(a, i)| Some((a.number()?, i))).collect();
    for r in &c.relocs {
        let kind = RELOCS.iter().position(|k| *k == r.kind)?;
        let (own, to) = match r.name {
            ModuleRelocTarget::User { namespace, index } => (0, *places.get(&(namespace, index))?),
            ModuleRelocTarget::FunctionOffset(id, at) if id == c.id => (1, at),
            ModuleRelocTarget::KnownSymbol(KnownSymbol::CoffTlsIndex) => (2, 0),
            _ => return None,
        };
        out.extend(r.offset.to_le_bytes());
        out.extend([kind as u8, own]);
        out.extend(to.to_le_bytes());
        out.extend(r.addend.to_le_bytes());
    }
    Some(())
}

/// Something the last build's code asks for.
pub enum Ask<'k> {
    Func(Sym),
    Global(Sym),
    Text(&'k [u8]),
    Thread(Sym, u64),
}
