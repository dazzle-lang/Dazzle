//! What the C headers a program imports declare, from what `dz_cppimport` read of them (spec
//! §15.1): a type is laid out as libclang says it is, and a number is its value.
//!
//! **What is C's own to say is asked of C.** Where a function or a variable is depends on the
//! header: it may be `static inline`, a macro of another name, or in a DLL. So the program's
//! object names none of them: [`Foreign::source`] is a small C file, over the headers themselves,
//! with a pointer to each function the program calls and a function that says where each variable
//! is, which the bundled TCC compiles. It also holds the layouts used here to the header's own, so
//! that a struct the two see differently is an error and never a wrong read.
//!
//! A C++ header is not here: the pieces lay out its classes and declare its wrappers (`wrap.rs`).

use std::collections::BTreeSet;
use std::fmt::Write;

use dz_cppimport::{CType, ConstValue, Decl, DeclKind, Header};

use crate::program::{Func, Global, Owner, Program};
use crate::token::{FastMap, Sym};
use crate::types::{Bits, Field, FnTy, Kind, Ty};
use crate::Refused;

/// What the names of the C file's functions and pointers start with, before the header's name.
const FUNCTION: &str = "dz_clif_f_";
const VARIABLE: &str = "dz_clif_a_";

#[derive(Default)]
pub struct Foreign<'p> {
    /// Each type by its path without the `::`, and each function, variable and constant by its
    /// name: C keeps the two apart.
    types: FastMap<&'p str, (&'p Header, &'p Decl)>,
    values: FastMap<&'p str, &'p Decl>,
    /// The types C names with no `struct` before.
    bare: FastMap<&'p str, ()>,
    /// The names in a cast the header's own spelling of a type asks for (`Param::c_cast`), and
    /// the type of one that is all of it. Any other is only pointed at.
    casts: FastMap<&'p str, Option<&'p CType>>,
    known: FastMap<&'p str, Ty>,
    /// The path of each struct declared here, by its number in `Types::structs`.
    structs: FastMap<u32, &'p str>,
    /// What the program uses, for [`Foreign::source`]: a line for each.
    asked: BTreeSet<String>,
    /// Nothing more is asked of the headers.
    pub frozen: bool,
}

fn path(cpp: &str) -> &str {
    cpp.trim_start_matches("::")
}

impl<'p> Foreign<'p> {
    pub fn new(headers: &[&'p Header]) -> Foreign<'p> {
        let mut f = Foreign::default();
        for &h in headers.iter().filter(|h| !h.cpp) {
            f.bare.extend(h.typedef_named.iter().map(|n| (n.as_str(), ())));
            for d in &h.decls {
                f.casts_of(d);
                if d.kind.is_type() {
                    // A header another includes is read by both, and one may see only a name.
                    let whole = |d: &Decl| !matches!(d.kind, DeclKind::Struct { opaque: true, .. });
                    let had = f.types.get(path(&d.cpp));
                    if had.is_none_or(|(_, had)| whole(d) && !whole(had)) {
                        f.types.insert(path(&d.cpp), (h, d));
                    }
                } else {
                    f.values.entry(path(&d.cpp)).or_insert(d);
                }
            }
        }
        f
    }

    fn casts_of(&mut self, d: &'p Decl) {
        let mut cast = |c: &'p Option<String>, ty: &'p CType| {
            let Some(c) = c else { return };
            let c = c.trim_start_matches("const ").trim();
            let part = |c: char| !(c.is_alphanumeric() || c == '_');
            for word in c.split(part).filter(|w| !w.is_empty()) {
                let had = self.casts.entry(word).or_default();
                if word == c {
                    *had = Some(ty);
                }
            }
        };
        match &d.kind {
            DeclKind::Fn { params, .. } => params.iter().for_each(|p| cast(&p.c_cast, &p.ty)),
            DeclKind::Struct { fields, .. } => fields.iter().for_each(|f| cast(&f.c_cast, &f.ty)),
            _ => {}
        }
    }

    /// Every type's name.
    pub fn type_names(&self) -> impl Iterator<Item = &'p str> + '_ {
        self.types.keys().chain(self.bare.keys()).chain(self.casts.keys()).copied()
    }

    /// Every function's, variable's and constant's, and whether it is a constant.
    pub fn value_names(&self) -> impl Iterator<Item = (&'p str, bool)> + '_ {
        self.values.iter().map(|(n, d)| (*n, matches!(d.kind, DeclKind::Const { .. })))
    }

    /// The C file that says where what the program uses is, to be compiled after the headers it
    /// includes. None for a program that uses nothing of C's.
    pub fn source(&self) -> Option<String> {
        if self.asked.is_empty() {
            return None;
        }
        Some(self.asked.iter().map(|l| format!("{l}\n")).collect())
    }
}

fn odd(name: &str) -> Refused {
    Refused::new(format!("`{name}` of a C header, whose type it does not know"))
}

impl<'p> Program<'p> {
    /// The type C calls `name` with no word before it.
    pub fn foreign_bare(&mut self, name: &str) -> Result<Option<Ty>, Refused> {
        let typedef =
            |d: &Decl| matches!(d.kind, DeclKind::Alias { .. } | DeclKind::TypeName { .. });
        let named = self.foreign.types.get(name).is_some_and(|(_, d)| typedef(d));
        if named || self.foreign.bare.contains_key(name) {
            return self.foreign_type(name);
        }
        let Some((&name, &whole)) = self.foreign.casts.get_key_value(name) else {
            return Ok(None);
        };
        if let Some(&t) = self.foreign.known.get(name) {
            return Ok(Some(t));
        }
        let ty = match whole {
            Some(ty) => self.c_type(ty)?,
            None => self.types.declare(name.into(), false),
        };
        self.foreign.known.insert(name, ty);
        Ok(Some(ty))
    }

    /// The type a header has at `name`: after `struct`, `union` or `enum`, or by itself.
    pub fn foreign_type(&mut self, name: &str) -> Result<Option<Ty>, Refused> {
        if let Some(&t) = self.foreign.known.get(name) {
            return Ok(Some(t));
        }
        let Some((&name, &(_, d))) = self.foreign.types.get_key_value(name) else {
            return Ok(None);
        };
        let ty = match &d.kind {
            DeclKind::Struct { is_union, .. } => {
                let ty = self.types.declare(name.into(), *is_union);
                if let Kind::Struct(n) = *self.types.kind(ty) {
                    self.foreign.structs.insert(n, name);
                }
                ty
            }
            DeclKind::Enum { backing, .. } => {
                self.types.of(Kind::Int(backing.bits / 8, backing.signed))
            }
            DeclKind::Alias { target } => {
                self.foreign_type(path(target))?.ok_or_else(|| odd(name))?
            }
            DeclKind::TypeName { ty } => self.c_type(ty)?,
            _ => return Ok(None),
        };
        self.foreign.known.insert(name, ty);
        Ok(Some(ty))
    }

    fn c_type(&mut self, t: &CType) -> Result<Ty, Refused> {
        Ok(match t {
            CType::Void => Ty::VOID,
            CType::Bool => Ty::BOOL,
            CType::Int(i) => self.types.of(Kind::Int(i.bits / 8, i.signed)),
            CType::Size { signed } => self.types.of(Kind::Int(8, *signed)),
            CType::Float { bits: 32 } => Ty::F32,
            CType::Float { bits: 64 } => Ty::F64,
            CType::CStr => self.types.ptr(Ty::I8),
            CType::Ptr { pointee, .. } | CType::Ref { referent: pointee, .. } => {
                let to = self.c_type(pointee)?;
                self.types.ptr(to)
            }
            CType::Array { len, elem } => {
                let of = self.c_type(elem)?;
                self.types.of(Kind::Array(of, *len))
            }
            CType::Fn { params, ret } => {
                let ret = self.c_type(ret)?;
                let params = params.iter().map(|p| self.c_type(p)).collect::<Result<_, _>>()?;
                let f = FnTy { ret, params, variadic: false };
                let f = self.types.of(Kind::Fn(f.into()));
                self.types.ptr(f)
            }
            CType::Named(n) => self.foreign_type(path(n))?.ok_or_else(|| odd(path(n)))?,
            other => return Err(Refused::new(format!("the C type {other:?}"))),
        })
    }

    /// Lays out the struct numbered `n`, if a header defines it.
    pub fn foreign_layout(&mut self, n: u32) -> Result<bool, Refused> {
        let Some(&name) = self.foreign.structs.get(&n) else { return Ok(false) };
        if self.foreign.frozen {
            return Err(Refused::new(format!("the C struct `{name}`, which nothing looked in")));
        }
        let (h, d) = self.foreign.types[name];
        let DeclKind::Struct { fields, opaque: false, is_union, .. } = &d.kind else {
            return Ok(false);
        };
        let Some(layout) = h.layouts.get(&d.cpp) else {
            return Err(Refused::new(format!("the C struct `{name}`, whose layout is not known")));
        };
        // What C calls it; one with no name of its own is held to nothing.
        let called = match () {
            _ if name.starts_with("decltype(") => None,
            _ if self.foreign.bare.contains_key(name) => Some(name.to_owned()),
            _ => Some(format!("{} {name}", if *is_union { "union" } else { "struct" })),
        };
        let mut told = String::new();
        let mut out = Vec::with_capacity(fields.len());
        for f in fields {
            let own = f.c_name.as_deref().unwrap_or(&f.name);
            let ty = self.c_type(&f.ty)?;
            let at = layout.fields.iter().find(|x| x.name == own || x.name == f.name);
            let Some(at) = at else {
                return Err(Refused::new(format!("the field `{own}` of the C struct `{name}`")));
            };
            let called_here = self.names.sym(&dz_c::foreign_field(own));
            let mut field =
                Field { name: called_here, ty, at: at.offset_bits / 8, bits: Bits::default() };
            if at.bits > 0 {
                // Where the whole integer it is in is, and where in that it is.
                let unit = at.size.max(1) * 8;
                field.at = at.offset_bits / unit * at.size.max(1);
                field.bits =
                    Bits { from: (at.offset_bits % unit) as u8, count: at.bits.min(64) as u8 };
            } else if let Some(c) = &called {
                let _ = write!(told, " && offsetof({c}, {own}) == {}", field.at);
            }
            out.push(field);
        }
        if let Some(c) = &called {
            self.foreign.asked.insert(format!(
                "_Static_assert(sizeof({c}) == {}{told}, \"{c} as dz lays it out\");",
                layout.size
            ));
        }
        let s = &mut self.types.structs[n as usize];
        (s.size, s.align, s.fields, s.defined) = (layout.size, layout.align.max(1), out, true);
        Ok(true)
    }

    /// The function, or the variable or macro with a type of its own, a header declares as `s`.
    pub fn foreign_entity(&mut self, s: Sym) -> Result<bool, Refused> {
        let name = self.names.name(s).clone();
        let Some(&d) = self.foreign.values.get(&*name) else { return Ok(false) };
        let (ty, owner, line) = match &d.kind {
            DeclKind::Fn { params, ret, printf, .. } => {
                let ret = self.c_type(ret)?;
                let params = params.iter().map(|p| {
                    let t = self.c_type(&p.ty)?;
                    // One written as an array is a pointer.
                    Ok(match *self.types.kind(t) {
                        Kind::Array(of, _) => self.types.ptr(of),
                        _ => t,
                    })
                });
                let params = params.collect::<Result<_, Refused>>()?;
                let ty = FnTy { ret, params, variadic: *printf };
                let f = Func { ty: ty.into(), noreturn: false, body: None, foreign: true };
                self.keep_func(s, f);
                let line = format!("void* const {FUNCTION}{name} = (void*)&{name};");
                self.foreign.asked.insert(line);
                return Ok(true);
            }
            DeclKind::Static { ty } => {
                let line =
                    format!("void* {VARIABLE}{name}(void) {{ return (void*)&DZ_VAR({name}); }}");
                (ty, Owner::Header, line)
            }
            DeclKind::Const { value: ConstValue::Typed(ty), .. } => {
                // A text's own type is an array, which nothing is made from.
                let made = match ty {
                    CType::CStr => format!("const char* v = {name};"),
                    _ => format!("__typeof__({name}) v = {name};"),
                };
                let line = format!(
                    "void {VARIABLE}{name}(void* to) {{ {made} memcpy(to, &v, sizeof(v)); }}"
                );
                (ty, Owner::Macro, line)
            }
            _ => return Ok(false),
        };
        let ty = self.c_type(ty)?;
        self.foreign.asked.insert(line);
        let g = Global {
            ty,
            init: None,
            thread_local: false,
            external: true,
            writable: true,
            align: 0,
            owner,
        };
        self.keep_global(s, g);
        Ok(true)
    }

    /// The number a header calls `s`, an enumerator or a macro, and its type.
    pub fn foreign_number(&mut self, s: Sym) -> Result<Option<(ConstValue, Ty)>, Refused> {
        let name = self.names.name(s).clone();
        let Some(&d) = self.foreign.values.get(&*name) else { return Ok(None) };
        let DeclKind::Const { value, ty, .. } = &d.kind else { return Ok(None) };
        let of = match value {
            ConstValue::Int(v) if i32::try_from(*v).is_ok() => Ty::I32,
            ConstValue::Int(v) if i64::try_from(*v).is_ok() => Ty::I64,
            ConstValue::Int(_) => Ty::U64,
            ConstValue::Float { single: true, .. } => Ty::F32,
            ConstValue::Float { .. } => Ty::F64,
            ConstValue::Typed(_) => return Ok(None),
        };
        // A `const` variable keeps the type it was declared with.
        let of = match ty {
            Some(t) => self.c_type(t)?,
            None => of,
        };
        Ok(Some((value.clone(), of)))
    }

    /// The pointer the C file has to the header's function `s`.
    pub fn foreign_pointer(&self, s: Sym) -> String {
        format!("{FUNCTION}{}", self.names.name(s))
    }

    /// The C file's function that says where the header's variable `s` is, or that writes the
    /// value of the macro `s` where it is told to, declared here.
    pub fn foreign_place(&mut self, s: Sym, made: bool) -> Sym {
        let name = format!("{VARIABLE}{}", self.names.name(s));
        let place = self.names.sym(&name);
        let ty = match made {
            true => FnTy { ret: Ty::VOID, params: vec![Ty::VOID_PTR], variadic: false },
            false => FnTy { ret: Ty::VOID_PTR, params: Vec::new(), variadic: false },
        };
        self.keep_func(place, Func { ty: ty.into(), noreturn: false, body: None, foreign: false });
        place
    }
}
