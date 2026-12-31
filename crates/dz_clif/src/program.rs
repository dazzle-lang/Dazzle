//! The program as `dz_c` lowered it, asked for by name: each function, table, type and literal
//! is read the first time something reached from `main` names it, so what nothing calls, most
//! of `std` in a small program, costs nothing.

use std::rc::Rc;

use dz_c::{Pieces, ProgramText};

use crate::foreign::Foreign;
use crate::plain::{self, Plain};
use crate::pp::Macros;
use crate::read::Reader;
use crate::token::{FastMap, Names, Sym, Token};
use crate::types::{Bits, FnTy, Kind, Ty, Types};
use crate::Refused;

/// A function's tokens, the place of its `{`, and its parameters' names.
pub type Text = (Rc<[Token]>, usize, Vec<Option<Sym>>);

pub struct Func {
    pub ty: Rc<FnTy>,
    pub noreturn: bool,
    /// None for one the runtime or the C library defines.
    pub body: Option<Text>,
    /// A C header's, reached through the C file beside the program (`foreign.rs`).
    pub foreign: bool,
}

pub struct Global {
    pub ty: Ty,
    /// Its initialiser's tokens and place; none is all zeros.
    pub init: Option<(Rc<[Token]>, usize)>,
    pub thread_local: bool,
    /// Defined by the runtime.
    pub external: bool,
    pub writable: bool,
    pub align: u64,
    pub owner: Owner,
}

/// Whose a [`Global`] is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Owner {
    /// The program's, or the runtime's.
    Program,
    /// A C header's, whose place the C file beside the program says (`foreign.rs`).
    Header,
    /// A header's macro, whose value that file makes each time it is written.
    Macro,
}

#[derive(Clone)]
pub enum Entity {
    Func(Rc<Func>),
    Global(Rc<Global>),
}

pub struct Program<'p> {
    pub names: Names,
    pub types: Types,
    pub macros: Macros,
    pub typedefs: FastMap<Sym, Ty>,
    pub tags: FastMap<Sym, Ty>,
    pub entities: FastMap<Sym, Entity>,
    /// The types whose declarations are being read.
    reading: Vec<Sym>,
    /// What `<math.h>`'s are called here.
    called: FastMap<Sym, Sym>,
    pieces: &'p Pieces,
    pub foreign: Foreign<'p>,
    pub windows: bool,
    /// What the runtime's header and the C library declare, the same in every program.
    runtime: FastMap<Sym, Entity>,
}

/// What the macros of the runtime's header that ask the C compiler something are here: this
/// backend is none of the compilers they know. `true` and `false` are `<stdbool.h>`'s.
const OURS: &str = "
DZ_NORETURN _Noreturn
DZ_NORETURN_VALUE _Noreturn
DZ_INLINE inline
DZ_ACCESS static inline
DZ_UNUSED
DZ_COLD
__stdcall
DZ_HOT
DZ_ASSUME(c) ((void)0)
DZ_LOOP_ALIVE() ((void)0)
DZ_UNREACHABLE() dz_unreachable()
DZ_BLACKBOX(p) dz_clif_blackbox((const void*)(p))
trunc(x) dz_clif_trunc(x)
truncf(x) dz_clif_truncf(x)
fabs(x) dz_clif_fabs(x)
fabsf(x) dz_clif_fabsf(x)
bool _Bool
true 1
false 0
NULL ((void*)0)
INFINITY 1e999f
HUGE_VAL 1e999
HUGE_VALF 1e999f
INT8_MIN (-128)
INT16_MIN (-32768)
INT32_MIN (-2147483647 - 1)
INT64_MIN (-9223372036854775807ll - 1)
INTPTR_MIN (-9223372036854775807ll - 1)
INT8_MAX 127
INT16_MAX 32767
INT32_MAX 2147483647
INT64_MAX 9223372036854775807ll
INTPTR_MAX 9223372036854775807ll
UINT8_MAX 255
UINT16_MAX 65535
UINT32_MAX 0xffffffffu
UINT64_MAX 0xffffffffffffffffull
SIZE_MAX 0xffffffffffffffffull
UINTPTR_MAX 0xffffffffffffffffull
INT64_C(x) x ## ll
UINT64_C(x) x ## ull
INT32_C(x) x
UINT32_C(x) x ## u
";

/// The C library's functions the output calls by name, and this backend's own of `rt.c`.
const LIBRARY: &str = "
void* memcpy(void* to, const void* from, size_t n);
void* memmove(void* to, const void* from, size_t n);
void* memset(void* to, int value, size_t n);
int memcmp(const void* a, const void* b, size_t n);
size_t strlen(const char* s);
int strcmp(const char* a, const char* b);
int puts(const char* s);
int atexit(void (*f)(void));
void* malloc(size_t n);
void* calloc(size_t n, size_t of);
void* realloc(void* p, size_t n);
void free(void* p);
_Noreturn void abort(void);
_Noreturn void exit(int code);
void dz_clif_blackbox(const void* p);
void* dz_clif_thread(void);
dz_trace_frame** dz_clif_trace(void);
";

/// How a line begins that says which of the program's own the next is of.
pub const LINE: &str = "#line ";

/// How the line before a function begins that says what a trace calls it.
pub const SITE: &str = "static const dz_trace_site ";

/// The functions of `<math.h>` the output calls, each for `double` and, with an `f`, `float`:
/// `rt.c`'s `dz_clif_<name>`, as some C libraries define some of them only in their headers.
pub const MATH_1: &[&str] = &[
    "sqrt", "floor", "ceil", "round", "trunc", "sin", "cos", "tan", "asin", "acos", "atan", "exp",
    "log", "log2", "log10", "sinh", "cosh", "tanh", "fabs",
];
pub const MATH_2: &[&str] = &["atan2", "pow", "fmod"];

impl<'p> Program<'p> {
    pub fn new(
        pieces: &'p Pieces,
        text: &ProgramText,
        header: &str,
        foreign: Foreign<'p>,
        windows: bool,
        hot: bool,
    ) -> Result<Program<'p>, Refused> {
        let mut names = Names::default();
        crate::read::keywords(&mut names);
        let mut macros = Macros::default();
        macros.ours(OURS, &mut names)?;
        if windows {
            macros.ours("_WIN32 1", &mut names)?;
        }
        if hot {
            // What it exports, the object says itself (`emit.rs`).
            macros.ours("DZ_SWAP 1\nDZ_HOT_EXPORT", &mut names)?;
        }
        let mut p = Program {
            names,
            types: Types::default(),
            macros,
            typedefs: FastMap::default(),
            tags: FastMap::default(),
            entities: FastMap::default(),
            reading: Vec::new(),
            called: FastMap::default(),
            pieces,
            foreign,
            windows,
            runtime: FastMap::default(),
        };
        let ints = [
            ("int8_t", Ty::I8),
            ("uint8_t", Ty::U8),
            ("int16_t", Ty::I16),
            ("uint16_t", Ty::U16),
            ("int32_t", Ty::I32),
            ("uint32_t", Ty::U32),
            ("int64_t", Ty::I64),
            ("uint64_t", Ty::U64),
            ("intptr_t", Ty::I64),
            ("ptrdiff_t", Ty::I64),
            ("uintptr_t", Ty::U64),
            ("size_t", Ty::U64),
        ];
        for (name, ty) in ints {
            let s = p.names.sym(name);
            p.typedefs.insert(s, ty);
        }
        p.unit(header).map_err(|r| r.within("dz_rt.h"))?;
        p.unit(LIBRARY).map_err(|r| r.within("the C library"))?;
        let mut math = String::new();
        for (names, params) in [(MATH_1, "T"), (MATH_2, "T, T")] {
            for n in names {
                for (t, f) in [("double", ""), ("float", "f")] {
                    let params = params.replace('T', t);
                    math.push_str(&format!("{t} dz_clif_{n}{f}({params});\n"));
                    let (from, to) = (format!("{n}{f}"), format!("dz_clif_{n}{f}"));
                    let (from, to) = (p.names.sym(&from), p.names.sym(&to));
                    p.called.insert(from, to);
                }
            }
        }
        p.unit(&math)?;
        p.runtime = p.entities.clone();
        for part in [&text.globals, &text.type_table, &text.tail] {
            p.unit(part)?;
        }
        Ok(p)
    }

    /// What the program's own text around the pieces defines, once that is read: a function the
    /// runtime only declares, and calls, too.
    pub fn own(&self) -> impl Iterator<Item = Sym> + '_ {
        self.entities.keys().copied().filter(|s| !self.is_runtime(*s))
    }

    /// What the runtime's header and the C library declare that the program does not define.
    pub fn runtime(&self) -> impl Iterator<Item = Sym> + '_ {
        self.runtime.keys().copied().filter(|s| self.is_runtime(*s))
    }

    fn is_runtime(&self, s: Sym) -> bool {
        match (self.entities.get(&s), self.runtime.get(&s)) {
            (Some(Entity::Func(a)), Some(Entity::Func(b))) => Rc::ptr_eq(a, b),
            (Some(Entity::Global(a)), Some(Entity::Global(b))) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }

    /// The names a C header's declarations are asked for by, once what is around the pieces is
    /// read: what has been declared by then is never the header's, but for a constant.
    pub fn foreign_names(&self) -> FastMap<&'p str, ()> {
        let found = |n: &str| self.names.find(n);
        // One that is a macro here is replaced before anything asks what it is.
        let ours = |n: &str| found(n).is_some_and(|s| self.macros.has(s));
        let types = self.foreign.type_names().filter(|n| {
            found(n).is_none_or(|s| {
                !crate::read::is_keyword(s)
                    && !self.typedefs.contains_key(&s)
                    && !self.tags.contains_key(&s)
            })
        });
        let values = self.foreign.value_names().filter(|(n, constant)| {
            *constant || found(n).is_none_or(|s| !self.entities.contains_key(&s))
        });
        types.chain(values.map(|(n, _)| n)).filter(|n| !ours(n)).map(|n| (n, ())).collect()
    }

    /// Whether the function `s` is the program's to compile, without reading one of the pieces.
    pub fn has_body(&mut self, s: Sym) -> Result<bool, Refused> {
        if !self.entities.contains_key(&s) {
            let name = self.names.name(s);
            let helper = |h: &dz_c::Helper| h.def.contains('{');
            if self.pieces.fns.contains_key(&**name)
                || self.pieces.helpers.get(&**name).is_some_and(helper)
            {
                return Ok(true);
            }
        }
        Ok(matches!(self.entity(s)?, Entity::Func(f) if f.body.is_some()))
    }

    /// Reads a text of declarations and definitions, keeping each by its name.
    fn unit(&mut self, text: &str) -> Result<(), Refused> {
        let toks = self.macros.read(text, &mut self.names)?;
        Reader::new(self, toks, 0).declarations()
    }

    /// The type a name is, if it is one.
    pub fn type_name(&mut self, s: Sym) -> Result<Option<Ty>, Refused> {
        if let Some(&t) = self.typedefs.get(&s) {
            return Ok(Some(t));
        }
        let name = self.names.name(s).clone();
        let Some(def) = self.pieces.types.get(&*name) else { return self.foreign_bare(&name) };
        // Asked again by its own declaration, where it is the name being declared.
        if self.reading.contains(&s) {
            return Ok(None);
        }
        self.reading.push(s);
        // A struct is only declared: what it holds is read once something looks inside, so
        // two that point at each other are no trouble.
        match &def.forward {
            Some(forward) => self.unit(forward)?,
            None => self.unit(&def.def)?,
        }
        self.reading.pop();
        Ok(self.typedefs.get(&s).copied())
    }

    /// A struct or union by its tag, declared here if nothing has.
    pub fn tag(&mut self, s: Sym, is_union: bool) -> Result<Ty, Refused> {
        if let Some(&t) = self.tags.get(&s) {
            return Ok(t);
        }
        let name = self.names.name(s).clone();
        let t = match self.foreign_type(&name)? {
            Some(t) => t,
            None => self.types.declare(name, is_union),
        };
        self.tags.insert(s, t);
        Ok(t)
    }

    /// Reads the definition of every struct `t` holds by value, so its size is known.
    pub fn complete(&mut self, t: Ty) -> Result<(), Refused> {
        match self.types.kind(t) {
            Kind::Array(e, _) => {
                let e = *e;
                self.complete(e)
            }
            Kind::Struct(n) => {
                let n = *n;
                let s = &self.types.structs[n as usize];
                if s.defined {
                    return Ok(());
                }
                let name = s.name.clone();
                if self.foreign_layout(n)? {
                    return Ok(());
                }
                if let Some(def) = self.pieces.types.get(&*name) {
                    self.unit(&def.def)?;
                }
                let Kind::Struct(n) = self.types.kind(t) else { return Ok(()) };
                if self.types.structs[*n as usize].defined {
                    Ok(())
                } else {
                    Err(Refused::new(format!("the type `{name}`, which C defines elsewhere")))
                }
            }
            _ => Ok(()),
        }
    }

    pub fn size_align(&mut self, t: Ty) -> Result<(u64, u64), Refused> {
        self.complete(t)?;
        Ok(self.types.size_align(t))
    }

    /// The field `f` of the struct `t`: where it is, and its type.
    pub fn field(&mut self, t: Ty, f: Sym) -> Result<(u64, Ty), Refused> {
        self.field_bits(t, f).map(|(at, ty, _)| (at, ty))
    }

    /// The same, and which bits of it one that is a bit field is.
    pub fn field_bits(&mut self, t: Ty, f: Sym) -> Result<(u64, Ty, Bits), Refused> {
        self.complete(t)?;
        if let Kind::Struct(n) = self.types.kind(t) {
            let s = &self.types.structs[*n as usize];
            if let Some(f) = s.fields.iter().find(|x| x.name == f) {
                return Ok((f.at, f.ty, f.bits));
            }
        }
        Err(Refused::new(format!("the field `{}` of `{}`", self.names.name(f), self.types.say(t))))
    }

    /// What a name written in the text is called here.
    pub fn called(&self, s: Sym) -> Sym {
        self.called.get(&s).copied().unwrap_or(s)
    }

    /// The constant `s`, where it is one that needs no reading.
    pub fn plain(&self, s: Sym) -> Option<Plain<'p>> {
        plain::of(self.pieces, self.names.name(s))
    }

    /// Whether all the function `s` does is give a number ([`plain::number`]).
    pub fn gives_a_number(&self, s: Sym) -> bool {
        let f = self.pieces.fns.get(&**self.names.name(s));
        f.is_some_and(|f| plain::number(&f.def).is_some())
    }

    /// What a trace calls the function `name`, `game::Player::hit`, where that is written as it is.
    pub fn traced(&self, name: &str) -> Option<&'p str> {
        let said = plain::site_line(self.pieces, name)?.split_once("= {\"")?.1.split_once('"')?.0;
        (!said.contains('\\')).then_some(said)
    }

    /// How the struct `name` is laid out, for a debugger, once all that is compiled is lowered. One a C
    /// header has is said only where the program looked in it: to look now asks the C file beside
    /// the program to hold it to the header's own.
    pub fn layout(&mut self, name: &str) -> Option<Rc<[u8]>> {
        self.foreign.frozen = true;
        let s = self.names.sym(name);
        let t = match self.tags.get(&s) {
            Some(t) => Some(*t),
            None => self.type_name(s).ok().flatten(),
        };
        let whole = t.is_some_and(|t| self.complete(t).is_ok());
        // What stopped in the middle of a type is not still reading it.
        self.reading.clear();
        let Kind::Struct(n) = self.types.kind(t.filter(|_| whole)?) else { return None };
        let s = &self.types.structs[*n as usize];
        s.defined.then(|| crate::debug::layout_text(&self.types, &self.names, s).into())
    }

    /// The function or global a name is.
    pub fn entity(&mut self, s: Sym) -> Result<Entity, Refused> {
        if let Some(e) = self.entities.get(&s) {
            return Ok(e.clone());
        }
        let name = self.names.name(s).clone();
        let p = self.pieces;
        if let Some(f) = p.fns.get(&*name) {
            self.unit(&f.def)?;
        } else if let Some(h) = p.helpers.get(&*name) {
            let text = if h.def.is_empty() { &h.proto } else { &h.def };
            self.unit(text)?;
        } else if let Some(t) = p.tables.get(&*name) {
            self.unit(t)?;
        } else if let Some(t) = p.natives.get(&*name) {
            self.unit(t)?;
        } else if let Some(t) = p.strings.get(&*name) {
            self.unit(&format!("static const char {name}[] = {t};"))?;
        } else if let Some(l) = p.locations.get(&*name) {
            self.unit(&format!("static const dz_SourceLocation {name} = {l};"))?;
        } else if let Some(of) = name.strip_prefix("dz_none__") {
            // Written with its type's definition.
            let of = self.names.sym(of);
            if let Some(t) = self.type_name(of)? {
                self.complete(t)?;
            }
        } else if let Some(site) =
            name.strip_prefix("dz_ts_").and_then(|of| plain::site_line(self.pieces, of))
        {
            self.unit(site)?;
        } else {
            self.foreign_entity(s)?;
        }
        self.entities
            .get(&s)
            .cloned()
            .ok_or_else(|| Refused::new(format!("`{name}`, which no header it imports declares")))
    }

    pub fn keep_func(&mut self, name: Sym, f: Func) {
        // A declaration says nothing a definition did not.
        if f.body.is_none() && self.entities.contains_key(&name) {
            return;
        }
        self.entities.insert(name, Entity::Func(Rc::new(f)));
    }

    pub fn keep_global(&mut self, name: Sym, g: Global) {
        if g.external && self.entities.contains_key(&name) {
            return;
        }
        self.entities.insert(name, Entity::Global(Rc::new(g)));
    }
}
