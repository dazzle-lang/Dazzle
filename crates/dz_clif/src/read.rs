//! Reads declarations, types, statements and expressions, of the C `dz_c` writes. What it does
//! not know it refuses by name: a program it misread would be worse than one it does not build.

use std::rc::Rc;

use crate::ast::{Body, Expr, Init, Local, Place, Stmt, E};
use crate::pp::binds;
use crate::program::{Entity, Func, Global, Owner, Program};
use crate::token::{FastMap, Names, Op, Sym, Tok, Token, P};
use crate::types::{FnTy, Kind, Ty, Written};
use crate::Refused;

/// The keywords, numbered before any other name, in this order.
macro_rules! keywords {
    ($($name:ident = $text:literal,)*) => {
        #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
        #[derive(Clone, Copy)]
        #[repr(u32)]
        enum Kw { $($name,)* Last }
        const KEYWORDS: &[&str] = &[$($text,)*];
        #[allow(non_upper_case_globals)]
        mod kw {
            use crate::token::Sym;
            $(pub const $name: Sym = super::Kw::$name as Sym;)*
            pub const Last: Sym = super::Kw::Last as Sym;
        }
    };
}

keywords! {
    Const = "const", Volatile = "volatile", Static = "static", Extern = "extern",
    Inline = "inline", Noreturn = "_Noreturn", ThreadLocal = "_Thread_local",
    AlignAs = "_Alignas", Typedef = "typedef", Restrict = "restrict",
    Void = "void", Bool = "_Bool", Char = "char", Short = "short", Int = "int", Long = "long",
    Signed = "signed", Unsigned = "unsigned", Float = "float", Double = "double",
    Struct = "struct", Union = "union", Enum = "enum",
    If = "if", Else = "else", For = "for", While = "while", Do = "do", Switch = "switch",
    Case = "case", Default = "default", Break = "break", Continue = "continue",
    Goto = "goto", Return = "return", Sizeof = "sizeof", AlignOf = "_Alignof",
    OffsetOf = "offsetof", TypeOf = "__typeof__", StaticAssert = "_Static_assert",
    Pack = "#pack",
}

pub fn keywords(names: &mut Names) {
    for k in KEYWORDS {
        names.sym(k);
    }
}

pub fn is_keyword(s: Sym) -> bool {
    s < kw::Last
}

#[derive(Clone, Copy)]
enum Named {
    Local(u32),
    /// A `static` of a function's own, kept as a global under a name of its own.
    Global(Sym),
}

struct Spec {
    ty: Ty,
    typedef: bool,
    is_static: bool,
    is_extern: bool,
    noreturn: bool,
    thread_local: bool,
    is_const: bool,
    align: u64,
}

/// What a declarator declares: its name, its type, and a function's parameters' names.
struct Declared {
    name: Option<Sym>,
    ty: Ty,
    params: Vec<Option<Sym>>,
}

pub struct Reader<'a, 'p> {
    pub prog: &'a mut Program<'p>,
    toks: Rc<[Token]>,
    at: usize,
    pub body: Body,
    bound: FastMap<Sym, Named>,
    /// What each name bound in the blocks open meant before.
    undo: Vec<(Sym, Option<Named>)>,
    /// The function being read, whose name its statics' names start with.
    within: Option<Sym>,
    /// The most a field is aligned to, by the last `#pragma pack`.
    pack: u64,
    /// The line the last [`Stmt::At`] of the block being read says.
    line: u32,
}

impl<'a, 'p> Reader<'a, 'p> {
    pub fn new(prog: &'a mut Program<'p>, toks: Rc<[Token]>, at: usize) -> Self {
        Reader {
            prog,
            toks,
            at,
            body: Body::default(),
            bound: FastMap::default(),
            undo: Vec::new(),
            within: None,
            pack: u64::MAX,
            line: 0,
        }
    }

    // --- tokens

    fn peek(&self) -> Option<Tok> {
        self.toks.get(self.at).map(|t| t.tok)
    }

    fn peek_at(&self, n: usize) -> Option<Tok> {
        self.toks.get(self.at + n).map(|t| t.tok)
    }

    fn is(&self, p: P) -> bool {
        self.peek() == Some(Tok::P(p))
    }

    fn eat(&mut self, p: P) -> bool {
        let yes = self.is(p);
        self.at += usize::from(yes);
        yes
    }

    fn eat_word(&mut self, w: Sym) -> bool {
        let yes = self.peek() == Some(Tok::Name(w));
        self.at += usize::from(yes);
        yes
    }

    fn odd(&self, wanted: &str) -> Refused {
        let found = match self.peek() {
            None => "the end".to_owned(),
            Some(Tok::Name(n)) => format!("`{}`", self.prog.names.name(n)),
            Some(t) => format!("{t:?}"),
        };
        Refused::new(format!("C it does not read yet: {found} where {wanted} was looked for"))
    }

    fn want(&mut self, p: P) -> Result<(), Refused> {
        if self.eat(p) {
            Ok(())
        } else {
            Err(self.odd(&format!("{p:?}")))
        }
    }

    fn name(&mut self) -> Result<Sym, Refused> {
        match self.peek() {
            Some(Tok::Name(n)) if n >= kw::Last => {
                self.at += 1;
                Ok(n)
            }
            _ => Err(self.odd("a name")),
        }
    }

    /// Past the bracket at `at` and all it holds.
    fn skip_brackets(&mut self) -> Result<(), Refused> {
        let mut depth = 0usize;
        loop {
            match self.peek() {
                Some(Tok::P(P::LParen | P::LBrace | P::LBracket)) => depth += 1,
                Some(Tok::P(P::RParen | P::RBrace | P::RBracket)) => depth -= 1,
                None => return Err(self.odd("a closing bracket")),
                _ => {}
            }
            self.at += 1;
            if depth == 0 {
                return Ok(());
            }
        }
    }

    // --- types

    fn starts_type(&mut self) -> Result<bool, Refused> {
        self.starts_type_at(0)
    }

    fn starts_type_at(&mut self, n: usize) -> Result<bool, Refused> {
        match self.peek_at(n) {
            Some(Tok::Name(n)) if n <= kw::Enum || n == kw::TypeOf => Ok(true),
            Some(Tok::Name(n)) if n < kw::Last || self.bound.contains_key(&n) => Ok(false),
            Some(Tok::Name(n)) => Ok(self.prog.type_name(n)?.is_some()),
            _ => Ok(false),
        }
    }

    fn spec(&mut self) -> Result<Spec, Refused> {
        let mut s = Spec {
            ty: Ty::VOID,
            typedef: false,
            is_static: false,
            is_extern: false,
            noreturn: false,
            thread_local: false,
            is_const: false,
            align: 0,
        };
        let mut found = None;
        // `unsigned long long int`: what was said, put together at the end.
        let (mut signed, mut unsigned, mut short, mut long, mut int, mut char) =
            (false, false, false, 0, false, false);
        while let Some(Tok::Name(n)) = self.peek() {
            match n {
                kw::Const => s.is_const = true,
                kw::Restrict | kw::Inline => {}
                kw::Volatile => return Err(Refused::new("a `volatile`")),
                kw::Static => s.is_static = true,
                kw::Extern => s.is_extern = true,
                kw::Noreturn => s.noreturn = true,
                kw::ThreadLocal => s.thread_local = true,
                kw::Typedef => s.typedef = true,
                kw::AlignAs => {
                    self.at += 1;
                    self.want(P::LParen)?;
                    let a = if self.starts_type()? {
                        let t = self.type_only()?;
                        self.prog.size_align(t)?.1
                    } else {
                        self.constant()?
                    };
                    self.want(P::RParen)?;
                    s.align = s.align.max(a);
                    continue;
                }
                kw::Void => found = Some(Ty::VOID),
                kw::Bool => found = Some(Ty::BOOL),
                kw::Float => found = Some(Ty::F32),
                kw::Double => found = Some(Ty::F64),
                kw::Char => char = true,
                kw::Short => short = true,
                kw::Int => int = true,
                kw::Long => long += 1,
                kw::Signed => signed = true,
                kw::Unsigned => unsigned = true,
                kw::Struct | kw::Union => {
                    self.at += 1;
                    found = Some(self.record(n == kw::Union)?);
                    continue;
                }
                kw::Enum => {
                    self.at += 1;
                    let name = self.name()?;
                    let name = self.prog.names.name(name).clone();
                    let t = self.prog.foreign_type(&name)?;
                    found = Some(t.ok_or_else(|| Refused::new(format!("`enum {name}`")))?);
                    continue;
                }
                // The type of a field that C has no other name for.
                kw::TypeOf => {
                    self.at += 1;
                    self.want(P::LParen)?;
                    let e = self.expression()?;
                    self.want(P::RParen)?;
                    found = Some(self.prog.type_of(&self.body, e)?);
                    continue;
                }
                n if n < kw::Last => break,
                n => {
                    let any = found.is_some() || short || int || char || signed || unsigned;
                    if any || long > 0 || self.bound.contains_key(&n) {
                        break;
                    }
                    let Some(t) = self.prog.type_name(n)? else { break };
                    found = Some(t);
                }
            }
            self.at += 1;
        }
        let any = short || int || char || signed || unsigned || long > 0;
        s.ty = match found {
            Some(t) if !any => t,
            Some(_) => return Err(self.odd("a type")),
            None if !any => return Err(self.odd("a type")),
            None => {
                let bytes = match () {
                    _ if char => 1,
                    _ if short => 2,
                    // `long` is 64 bits but on Windows.
                    _ if long == 1 && self.prog.windows => 4,
                    _ if long > 0 => 8,
                    _ => 4,
                };
                self.prog.types.of(Kind::Int(bytes, !unsigned))
            }
        };
        Ok(s)
    }

    /// After `struct` or `union`: its tag, its fields, or both.
    fn record(&mut self, is_union: bool) -> Result<Ty, Refused> {
        let tag = match self.peek() {
            Some(Tok::Name(n)) if n >= kw::Last => {
                self.at += 1;
                Some(n)
            }
            _ => None,
        };
        let ty = match tag {
            Some(t) => {
                // `struct opt_str` of a type the program defines, not yet read.
                if !self.is(P::LBrace) && !self.is(P::Semi) && !self.prog.tags.contains_key(&t) {
                    self.prog.type_name(t)?;
                }
                self.prog.tag(t, is_union)?
            }
            None => self.prog.types.declare("a struct with no name".into(), is_union),
        };
        if !self.eat(P::LBrace) {
            return Ok(ty);
        }
        let mut fields = Vec::new();
        while !self.eat(P::RBrace) {
            let s = self.spec()?;
            loop {
                let d = self.declarator(s.ty)?;
                let bits = if self.eat(P::Colon) { Some(self.constant()?) } else { None };
                self.prog.complete(d.ty)?;
                let unnamed =
                    bits.is_some() || matches!(self.prog.types.kind(d.ty), Kind::Struct(_));
                if d.name.is_none() && !unnamed || bits == Some(0) {
                    return Err(Refused::new("a field with no name"));
                }
                fields.push(Written { name: d.name, ty: d.ty, align: s.align, bits });
                if !self.eat(P::Comma) {
                    break;
                }
            }
            self.want(P::Semi)?;
        }
        let Kind::Struct(n) = *self.prog.types.kind(ty) else { return Err(self.odd("a struct")) };
        if !self.prog.types.structs[n as usize].defined {
            self.prog.types.define(n, fields, self.pack, self.prog.windows);
        }
        Ok(ty)
    }

    /// The declarator after a type: `*x`, `(*f)(int)`, `a[3]`, or one with no name.
    fn declarator(&mut self, mut ty: Ty) -> Result<Declared, Refused> {
        loop {
            if self.eat(P::Op(Op::Mul)) {
                ty = self.prog.types.ptr(ty);
            } else if self.peek() == Some(Tok::Name(kw::Volatile)) {
                return Err(Refused::new("a `volatile`"));
            } else if !(self.eat_word(kw::Const) || self.eat_word(kw::Restrict)) {
                break;
            }
        }
        // `(*f)(int)`: what follows the brackets is about what `*f` is.
        let nested = self.is(P::LParen) && matches!(self.peek_at(1), Some(Tok::P(P::Op(Op::Mul))));
        if nested {
            let inside = self.at + 1;
            self.skip_brackets()?;
            let (ty, _) = self.suffix(ty)?;
            let after = std::mem::replace(&mut self.at, inside);
            let mut d = self.declarator(ty)?;
            self.want(P::RParen)?;
            self.at = after;
            d.params.clear();
            return Ok(d);
        }
        let name = match self.peek() {
            Some(Tok::Name(n)) if n >= kw::Last => {
                self.at += 1;
                Some(n)
            }
            _ => None,
        };
        let (ty, params) = self.suffix(ty)?;
        Ok(Declared { name, ty, params })
    }

    fn suffix(&mut self, ty: Ty) -> Result<(Ty, Vec<Option<Sym>>), Refused> {
        if self.eat(P::LBracket) {
            // `[]`, whose length its initialiser gives.
            let n = if self.is(P::RBracket) { u64::MAX } else { self.constant()? };
            self.want(P::RBracket)?;
            let (of, _) = self.suffix(ty)?;
            return Ok((self.prog.types.of(Kind::Array(of, n)), Vec::new()));
        }
        if !self.eat(P::LParen) {
            return Ok((ty, Vec::new()));
        }
        let (mut params, mut named, mut variadic) = (Vec::new(), Vec::new(), false);
        while !self.eat(P::RParen) {
            if self.eat(P::Ellipsis) {
                variadic = true;
                continue;
            }
            let s = self.spec()?;
            let d = self.declarator(s.ty)?;
            // `(void)`.
            if d.ty == Ty::VOID && d.name.is_none() && params.is_empty() && self.is(P::RParen) {
                continue;
            }
            let ty = match *self.prog.types.kind(d.ty) {
                Kind::Array(of, _) => self.prog.types.ptr(of),
                Kind::Fn(_) => self.prog.types.ptr(d.ty),
                _ => d.ty,
            };
            params.push(ty);
            named.push(d.name);
            if !self.is(P::RParen) {
                self.want(P::Comma)?;
            }
        }
        let f = FnTy { ret: ty, params, variadic };
        Ok((self.prog.types.of(Kind::Fn(Rc::new(f))), named))
    }

    /// A type with no name declared, `T const*`, as a cast or `sizeof` has.
    fn type_only(&mut self) -> Result<Ty, Refused> {
        let s = self.spec()?;
        let d = self.declarator(s.ty)?;
        match d.name {
            None => Ok(d.ty),
            Some(_) => Err(self.odd("a type")),
        }
    }

    /// An integer the compiler has to know: an array's length, a `case`.
    fn constant(&mut self) -> Result<u64, Refused> {
        let e = self.conditional()?;
        crate::data::integer(self.prog, &self.body, e)
    }

    // --- declarations

    /// Every declaration to the end of the text.
    pub fn declarations(&mut self) -> Result<(), Refused> {
        while self.peek().is_some() {
            if self.eat(P::Semi) {
                continue;
            }
            // What the C holds a C++ class's layout to, which is held to it here too.
            if self.eat_word(kw::Pack) {
                self.pack = match self.constant()? {
                    0 => u64::MAX,
                    n => n,
                };
                continue;
            }
            if self.eat_word(kw::StaticAssert) {
                self.want(P::LParen)?;
                if self.constant()? == 0 {
                    return Err(Refused::new("a struct it lays out another way than C"));
                }
                self.want(P::Comma)?;
                self.primary()?;
                self.want(P::RParen)?;
                continue;
            }
            let s = self.spec()?;
            if self.eat(P::Semi) {
                continue;
            }
            loop {
                let d = self.declarator(s.ty)?;
                let Some(name) = d.name else { return Err(self.odd("a name")) };
                if s.typedef {
                    self.prog.typedefs.insert(name, d.ty);
                } else if let Kind::Fn(f) = self.prog.types.kind(d.ty) {
                    let ty = f.clone();
                    let mut f = Func { ty, noreturn: s.noreturn, body: None, foreign: false };
                    if self.is(P::LBrace) {
                        f.body = Some((self.toks.clone(), self.at, d.params));
                        self.skip_brackets()?;
                        self.prog.keep_func(name, f);
                        break;
                    }
                    self.prog.keep_func(name, f);
                } else {
                    self.global(name, &s, d.ty)?;
                }
                if !self.eat(P::Comma) {
                    self.want(P::Semi)?;
                    break;
                }
            }
        }
        Ok(())
    }

    fn global(&mut self, name: Sym, s: &Spec, ty: Ty) -> Result<(), Refused> {
        let mut g = Global {
            ty,
            init: None,
            thread_local: s.thread_local,
            external: s.is_extern,
            writable: !s.is_const || matches!(self.prog.types.kind(ty), Kind::Ptr(_)),
            align: s.align,
            owner: Owner::Program,
        };
        if self.eat(P::Assign) {
            g.init = Some((self.toks.clone(), self.at));
            if let Kind::Array(of, u64::MAX) = *self.prog.types.kind(ty) {
                let n = self.length_written()?;
                g.ty = self.prog.types.of(Kind::Array(of, n));
            }
            while !(self.is(P::Comma) || self.is(P::Semi)) {
                match self.peek() {
                    Some(Tok::P(P::LParen | P::LBrace | P::LBracket)) => self.skip_brackets()?,
                    Some(_) => self.at += 1,
                    None => return Err(self.odd("`;`")),
                }
            }
        }
        self.prog.keep_global(name, g);
        Ok(())
    }

    /// How long the initialiser here makes an array written `[]`.
    fn length_written(&mut self) -> Result<u64, Refused> {
        if let Some(Tok::Str(_)) = self.peek() {
            let start = self.at;
            let mut n = 1;
            while let Some(Tok::Str(s)) = self.peek() {
                n += self.prog.names.texts[s as usize].len() as u64;
                self.at += 1;
            }
            self.at = start;
            return Ok(n);
        }
        let start = self.at;
        let end = {
            self.skip_brackets()?;
            std::mem::replace(&mut self.at, start + 1)
        };
        let mut n = 0;
        while self.at + 1 < end {
            if self.is(P::LBracket) {
                return Err(Refused::new("an array's designator in one of no length"));
            }
            n += 1;
            while self.at + 1 < end && !self.eat(P::Comma) {
                match self.peek() {
                    Some(Tok::P(P::LParen | P::LBrace | P::LBracket)) => self.skip_brackets()?,
                    _ => self.at += 1,
                }
            }
        }
        self.at = start;
        Ok(n)
    }

    /// The initialiser at this reader's place.
    pub fn init(&mut self) -> Result<Init, Refused> {
        if !self.eat(P::LBrace) {
            return Ok(Init::One(self.assignment()?));
        }
        let mut items = Vec::new();
        while !self.eat(P::RBrace) {
            let mut places = Vec::new();
            loop {
                if self.eat(P::Dot) {
                    places.push(Place::Field(self.name()?));
                } else if self.eat(P::LBracket) {
                    places.push(Place::Index(self.constant()?));
                    self.want(P::RBracket)?;
                } else {
                    break;
                }
            }
            if !places.is_empty() {
                self.want(P::Assign)?;
            }
            items.push((places, self.init()?));
            if !self.is(P::RBrace) {
                self.want(P::Comma)?;
            }
        }
        Ok(Init::List(items))
    }

    // --- bodies

    /// The body at this reader's place, of a function `name` of type `ty`.
    pub fn function(
        mut self,
        name: Sym,
        ty: &FnTy,
        params: &[Option<Sym>],
    ) -> Result<Body, Refused> {
        self.within = Some(name);
        for (i, t) in ty.params.iter().enumerate() {
            let name = params.get(i).copied().flatten();
            let n = self.local(name, *t, 0);
            if let Some(name) = name {
                self.bind(name, Named::Local(n));
            }
        }
        self.body.params = ty.params.len();
        self.body.line = self.toks.get(self.at).map_or(0, |t| t.line);
        self.want(P::LBrace)?;
        self.body.stmts = self.block()?;
        Ok(self.body)
    }

    fn local(&mut self, name: Option<Sym>, ty: Ty, align: u64) -> u32 {
        self.body.locals.push(Local { name, ty, addressed: false, align });
        self.body.locals.len() as u32 - 1
    }

    fn bind(&mut self, name: Sym, to: Named) {
        self.undo.push((name, self.bound.insert(name, to)));
    }

    fn unbind(&mut self, to: usize) {
        for (name, was) in self.undo.drain(to..).rev() {
            match was {
                Some(w) => self.bound.insert(name, w),
                None => self.bound.remove(&name),
            };
        }
    }

    /// The statements to the closing brace, whose opening one is read.
    fn block(&mut self) -> Result<Vec<Stmt>, Refused> {
        let mark = self.undo.len();
        let mut out = Vec::new();
        while !self.eat(P::RBrace) {
            self.statement(&mut out)?;
        }
        self.unbind(mark);
        self.line = 0;
        Ok(out)
    }

    /// A statement that is another's body, in a scope of its own.
    fn inner(&mut self) -> Result<Vec<Stmt>, Refused> {
        if self.eat(P::LBrace) {
            return self.block();
        }
        let mark = self.undo.len();
        let mut out = Vec::new();
        self.statement(&mut out)?;
        self.unbind(mark);
        self.line = 0;
        Ok(out)
    }

    fn statement(&mut self, out: &mut Vec<Stmt>) -> Result<(), Refused> {
        // Said again after a block: what is in one may never be reached, and so not be read.
        let line = self.toks.get(self.at).map_or(0, |t| t.line);
        if line != 0 && line != self.line {
            out.push(Stmt::At(line));
            self.line = line;
        }
        let word = match self.peek() {
            Some(Tok::P(P::Semi)) => {
                self.at += 1;
                return Ok(());
            }
            Some(Tok::P(P::LBrace)) => {
                self.at += 1;
                let b = self.block()?;
                out.push(Stmt::Block(b));
                return Ok(());
            }
            Some(Tok::Name(n)) => n,
            Some(_) => kw::Last,
            None => return Err(self.odd("a statement")),
        };
        if word > kw::Enum && word < kw::Sizeof {
            self.at += 1;
        }
        match word {
            kw::If => {
                self.want(P::LParen)?;
                let c = self.expression()?;
                self.want(P::RParen)?;
                let then = self.inner()?;
                let els = if self.eat_word(kw::Else) { self.inner()? } else { Vec::new() };
                out.push(Stmt::If(c, then, els));
            }
            kw::For => {
                let mark = self.undo.len();
                let mut whole = Vec::new();
                self.want(P::LParen)?;
                if !self.eat(P::Semi) {
                    self.simple(&mut whole)?;
                }
                let cond = if self.is(P::Semi) { None } else { Some(self.expression()?) };
                self.want(P::Semi)?;
                let step = if self.is(P::RParen) { None } else { Some(self.expression()?) };
                self.want(P::RParen)?;
                let body = self.inner()?;
                self.unbind(mark);
                whole.push(Stmt::Loop { cond, step, body });
                out.push(Stmt::Block(whole));
            }
            kw::While => {
                self.want(P::LParen)?;
                let c = self.expression()?;
                self.want(P::RParen)?;
                let body = self.inner()?;
                out.push(Stmt::Loop { cond: Some(c), step: None, body });
            }
            kw::Do => {
                let body = self.inner()?;
                if !self.eat_word(kw::While) {
                    return Err(self.odd("`while`"));
                }
                self.want(P::LParen)?;
                let c = self.expression()?;
                self.want(P::RParen)?;
                self.want(P::Semi)?;
                out.push(Stmt::DoWhile(body, c));
            }
            kw::Switch => {
                self.want(P::LParen)?;
                let c = self.expression()?;
                self.want(P::RParen)?;
                let body = self.inner()?;
                out.push(Stmt::Switch(c, body));
            }
            kw::Case => {
                let v = self.conditional()?;
                self.want(P::Colon)?;
                out.push(Stmt::Case(v));
            }
            kw::Default => {
                self.want(P::Colon)?;
                out.push(Stmt::Default);
            }
            kw::Break => {
                self.want(P::Semi)?;
                out.push(Stmt::Break);
            }
            kw::Continue => {
                self.want(P::Semi)?;
                out.push(Stmt::Continue);
            }
            kw::Goto => {
                let l = self.name()?;
                self.want(P::Semi)?;
                out.push(Stmt::Goto(l));
            }
            kw::Return => {
                let v = if self.is(P::Semi) { None } else { Some(self.expression()?) };
                self.want(P::Semi)?;
                out.push(Stmt::Return(v));
            }
            n if n >= kw::Last && self.peek_at(1) == Some(Tok::P(P::Colon)) => {
                self.at += 2;
                out.push(Stmt::Label(n));
            }
            _ => self.simple(out)?,
        }
        Ok(())
    }

    /// A declaration or an expression, to its `;`.
    fn simple(&mut self, out: &mut Vec<Stmt>) -> Result<(), Refused> {
        if !self.starts_type()? {
            let e = self.expression()?;
            out.push(Stmt::Expr(e));
            return self.want(P::Semi);
        }
        let s = self.spec()?;
        loop {
            let d = self.declarator(s.ty)?;
            let Some(name) = d.name else { return Err(self.odd("a name")) };
            if s.is_static || s.is_extern || s.thread_local {
                let within = self.within.map_or("", |w| self.prog.names.name(w));
                let own = format!("{within}.{}", self.prog.names.name(name));
                let own = if s.is_extern { name } else { self.prog.names.sym(&own) };
                self.global(own, &s, d.ty)?;
                self.bind(name, Named::Global(own));
            } else {
                let mut ty = d.ty;
                if let Kind::Array(of, u64::MAX) = *self.prog.types.kind(ty) {
                    let start = self.at;
                    self.want(P::Assign)?;
                    let n = self.length_written()?;
                    self.at = start;
                    ty = self.prog.types.of(Kind::Array(of, n));
                }
                self.prog.complete(ty)?;
                let l = self.local(Some(name), ty, s.align);
                // Its name is its own from here on, its initialiser included.
                self.bind(name, Named::Local(l));
                let init = if self.eat(P::Assign) { Some(self.init()?) } else { None };
                out.push(Stmt::Decl(l, init));
            }
            if !self.eat(P::Comma) {
                return self.want(P::Semi);
            }
        }
    }

    // --- expressions

    fn put(&mut self, e: Expr) -> E {
        self.body.exprs.push(e);
        self.body.exprs.len() as E - 1
    }

    fn expression(&mut self) -> Result<E, Refused> {
        let mut e = self.assignment()?;
        while self.eat(P::Comma) {
            let b = self.assignment()?;
            e = self.put(Expr::Comma(e, b));
        }
        Ok(e)
    }

    fn assignment(&mut self) -> Result<E, Refused> {
        let to = self.conditional()?;
        match self.peek() {
            Some(Tok::P(P::Assign)) => {
                self.at += 1;
                let v = self.assignment()?;
                Ok(self.put(Expr::Assign(to, v)))
            }
            Some(Tok::P(P::OpAssign(op))) => {
                self.at += 1;
                let v = self.assignment()?;
                Ok(self.put(Expr::AssignOp(op, to, v)))
            }
            _ => Ok(to),
        }
    }

    fn conditional(&mut self) -> Result<E, Refused> {
        let c = self.binary(0)?;
        if !self.eat(P::Question) {
            return Ok(c);
        }
        let a = self.expression()?;
        self.want(P::Colon)?;
        let b = self.conditional()?;
        Ok(self.put(Expr::Cond(c, a, b)))
    }

    fn binary(&mut self, above: u8) -> Result<E, Refused> {
        let mut left = self.unary()?;
        while let Some(Tok::P(P::Op(op))) = self.peek() {
            let b = binds(op);
            if b <= above {
                break;
            }
            self.at += 1;
            let right = self.binary(b)?;
            left = self.put(Expr::Bin(op, left, right));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<E, Refused> {
        let Some(t) = self.peek() else { return Err(self.odd("an expression")) };
        self.at += 1;
        let e = match t {
            Tok::P(P::Op(Op::Mul)) => Expr::Deref(self.unary()?),
            Tok::P(P::Op(Op::And)) => {
                let e = self.unary()?;
                self.addressed(e);
                Expr::Addr(e)
            }
            Tok::P(P::Op(Op::Sub)) => Expr::Neg(self.unary()?),
            Tok::P(P::Op(Op::Add)) => return self.unary(),
            Tok::P(P::Tilde) => Expr::Not(self.unary()?),
            Tok::P(P::Bang) => Expr::IsZero(self.unary()?),
            Tok::P(p @ (P::PlusPlus | P::MinusMinus)) => {
                let by = if p == P::PlusPlus { 1 } else { -1 };
                Expr::Step { of: self.unary()?, by, after: false }
            }
            Tok::P(P::LParen) if self.starts_type()? => {
                let ty = self.type_only()?;
                self.want(P::RParen)?;
                if self.is(P::LBrace) {
                    self.prog.complete(ty)?;
                    let init = self.init()?;
                    let e = self.put(Expr::Compound(ty, init));
                    return self.postfix(e);
                }
                Expr::Cast(ty, self.unary()?)
            }
            Tok::Name(n @ (kw::Sizeof | kw::AlignOf)) => {
                let ty = if self.is(P::LParen) && self.starts_type_at(1)? {
                    self.at += 1;
                    let ty = self.type_only()?;
                    self.want(P::RParen)?;
                    ty
                } else {
                    let e = self.unary()?;
                    self.prog.type_of(&self.body, e)?
                };
                let (size, align) = self.prog.size_align(ty)?;
                Expr::Int(if n == kw::Sizeof { size } else { align }, Ty::U64)
            }
            Tok::Name(kw::OffsetOf) => {
                self.want(P::LParen)?;
                let mut ty = self.type_only()?;
                self.want(P::Comma)?;
                let mut at = 0;
                loop {
                    let f = self.name()?;
                    let (o, t) = self.prog.field(ty, f)?;
                    at += o;
                    ty = t;
                    if !self.eat(P::Dot) {
                        break;
                    }
                }
                self.want(P::RParen)?;
                Expr::Int(at, Ty::U64)
            }
            _ => {
                self.at -= 1;
                let e = self.primary()?;
                return self.postfix(e);
            }
        };
        Ok(self.put(e))
    }

    fn primary(&mut self) -> Result<E, Refused> {
        let t = self.peek();
        self.at += 1;
        let e = match t {
            Some(Tok::Int(v, k)) => Expr::Int(v, Ty::of_literal(k)),
            Some(Tok::F32(v)) => Expr::F32(v),
            Some(Tok::F64(v)) => Expr::F64(v),
            Some(Tok::Str(s)) => {
                let mut s = s;
                // Literals side by side are one.
                if matches!(self.peek(), Some(Tok::Str(_))) {
                    let mut all = self.prog.names.texts[s as usize].to_vec();
                    while let Some(Tok::Str(more)) = self.peek() {
                        all.extend_from_slice(&self.prog.names.texts[more as usize]);
                        self.at += 1;
                    }
                    self.prog.names.texts.push(all.into());
                    s = self.prog.names.texts.len() as u32 - 1;
                }
                Expr::Text(s)
            }
            Some(Tok::P(P::LParen)) => {
                let e = self.expression()?;
                self.want(P::RParen)?;
                return Ok(e);
            }
            Some(Tok::Name(n)) if n >= kw::Last => match self.bound.get(&n) {
                Some(Named::Local(l)) => Expr::Local(*l),
                Some(Named::Global(g)) => Expr::Name(*g),
                None => match self.prog.foreign_number(n)? {
                    Some((dz_cppimport::ConstValue::Int(v), t)) => Expr::Int(v as u64, t),
                    Some((dz_cppimport::ConstValue::Float { value, .. }, t)) => match t {
                        Ty::F32 => Expr::F32(value as f32),
                        _ => Expr::F64(value),
                    },
                    _ => Expr::Name(self.prog.called(n)),
                },
            },
            _ => {
                self.at -= 1;
                return Err(self.odd("an expression"));
            }
        };
        Ok(self.put(e))
    }

    fn postfix(&mut self, mut e: E) -> Result<E, Refused> {
        loop {
            let next = match self.peek() {
                Some(Tok::P(P::Dot)) => {
                    self.at += 1;
                    let f = self.name()?;
                    // `(*p).f`, as most fields are written.
                    match *self.body.expr(e) {
                        Expr::Deref(p) => Expr::Arrow(p, f),
                        _ => Expr::Field(e, f),
                    }
                }
                Some(Tok::P(P::Arrow)) => {
                    self.at += 1;
                    Expr::Arrow(e, self.name()?)
                }
                Some(Tok::P(P::LBracket)) => {
                    self.at += 1;
                    let i = self.expression()?;
                    self.want(P::RBracket)?;
                    Expr::Index(e, i)
                }
                Some(Tok::P(P::LParen)) => {
                    self.at += 1;
                    let mut args = Vec::new();
                    while !self.eat(P::RParen) {
                        args.push(self.assignment()?);
                        if !self.is(P::RParen) {
                            self.want(P::Comma)?;
                        }
                    }
                    Expr::Call(e, args)
                }
                Some(Tok::P(p @ (P::PlusPlus | P::MinusMinus))) => {
                    self.at += 1;
                    let by = if p == P::PlusPlus { 1 } else { -1 };
                    Expr::Step { of: e, by, after: true }
                }
                _ => return Ok(e),
            };
            e = self.put(next);
        }
    }

    /// Marks the local whose address `&e` takes, or takes part of.
    fn addressed(&mut self, e: E) {
        match *self.body.expr(e) {
            Expr::Local(l) => self.body.locals[l as usize].addressed = true,
            Expr::Field(b, _) | Expr::Index(b, _) => self.addressed(b),
            _ => {}
        }
    }
}

impl Program<'_> {
    /// The type of an expression, which nothing is evaluated for.
    pub fn type_of(&mut self, body: &Body, e: E) -> Result<Ty, Refused> {
        Ok(match body.expr(e) {
            Expr::Int(_, t) | Expr::Cast(t, _) | Expr::Compound(t, _) => *t,
            Expr::F32(_) => Ty::F32,
            Expr::F64(_) => Ty::F64,
            Expr::Text(s) => {
                let n = self.names.texts[*s as usize].len() as u64 + 1;
                self.types.of(Kind::Array(Ty::I8, n))
            }
            Expr::Local(l) => body.locals[*l as usize].ty,
            Expr::Name(n) => match self.entity(*n)? {
                Entity::Func(f) => self.types.of(Kind::Fn(f.ty.clone())),
                Entity::Global(g) => g.ty,
            },
            Expr::Field(b, f) => {
                let t = self.type_of(body, *b)?;
                self.field(t, *f)?.1
            }
            Expr::Arrow(b, f) => {
                let t = self.type_of(body, *b)?;
                let t = self.pointed(t)?;
                self.field(t, *f)?.1
            }
            Expr::Index(b, _) | Expr::Deref(b) => {
                let t = self.type_of(body, *b)?;
                self.pointed(t)?
            }
            Expr::Addr(b) => {
                let t = self.type_of(body, *b)?;
                self.types.ptr(t)
            }
            Expr::Neg(b) | Expr::Not(b) => {
                let t = self.type_of(body, *b)?;
                self.types.promoted(t)
            }
            Expr::IsZero(_) => Ty::I32,
            Expr::Bin(op, a, b) => match op {
                Op::AndAnd | Op::OrOr => Ty::I32,
                Op::Eq | Op::Ne | Op::Lt | Op::Le | Op::Gt | Op::Ge => Ty::I32,
                Op::Shl | Op::Shr => {
                    let t = self.type_of(body, *a)?;
                    self.types.promoted(t)
                }
                _ => {
                    let (a, b) = (self.type_of(body, *a)?, self.type_of(body, *b)?);
                    match (self.decayed(a), self.decayed(b)) {
                        (Some(_), Some(_)) => Ty::I64,
                        (Some(p), None) | (None, Some(p)) => p,
                        _ => self.types.common(a, b),
                    }
                }
            },
            Expr::Assign(a, _) | Expr::AssignOp(_, a, _) | Expr::Step { of: a, .. } => {
                self.type_of(body, *a)?
            }
            Expr::Call(f, _) => {
                let t = self.type_of(body, *f)?;
                match self.types.callee(t) {
                    Some(f) => f.ret,
                    None => return Err(Refused::new("a call of something that is no function")),
                }
            }
            Expr::Cond(_, a, b) => {
                let (a, b) = (self.type_of(body, *a)?, self.type_of(body, *b)?);
                self.either(a, b)
            }
            Expr::Comma(_, b) => self.type_of(body, *b)?,
        })
    }

    /// The type of `c ? a : b`.
    pub fn either(&mut self, a: Ty, b: Ty) -> Ty {
        match (self.decayed(a), self.decayed(b)) {
            // `NULL` beside a pointer is the pointer's type.
            (Some(a), Some(b)) if a == Ty::VOID_PTR => b,
            (Some(a), _) => a,
            (None, Some(b)) => b,
            _ if a == b => a,
            _ if self.types.is_aggregate(a) || a == Ty::VOID => a,
            _ => self.types.common(a, b),
        }
    }

    /// The pointer an array, a function or a pointer is worked on as; none for the rest.
    pub fn decayed(&mut self, t: Ty) -> Option<Ty> {
        match *self.types.kind(t) {
            Kind::Ptr(_) => Some(t),
            Kind::Array(of, _) => Some(self.types.ptr(of)),
            Kind::Fn(_) => Some(self.types.ptr(t)),
            _ => None,
        }
    }

    pub fn pointed(&mut self, t: Ty) -> Result<Ty, Refused> {
        self.types
            .pointee(t)
            .or_else(|| matches!(self.types.kind(t), Kind::Fn(_)).then_some(t))
            .ok_or_else(|| Refused::new(format!("what `{}` points at", self.types.say(t))))
    }
}
