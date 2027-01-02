//! The C and C++ header importer (spec §15).
//!
//! libclang parses a header exactly as the C++ compiler will when the generated code
//! includes it, and this crate turns what the header declares into [`Decl`]s — plain data
//! with no libclang in it, so the resolver and checker can build symbols from them and a
//! cache can hold them. The importer only teaches the compiler what exists: calls into a
//! header are emitted exactly as written (§15).
//!
//! What Dazzle cannot name yet is left out and recorded in [`Header::skipped`] with the
//! reason, never guessed at. M7a imports C: functions, structs, enums, typedefs naming a
//! struct or enum, and object-like macros whose value is a number. C++ is M7b (spec §19).

// libclang's constants keep their C names (`CXCursor_StructDecl`), which are matched on.
#![allow(non_upper_case_globals)]

use std::path::{Path, PathBuf};

// Plain data, so an import can be kept on disk between processes (T-0101).
use serde::{Deserialize, Serialize};

// A WebAssembly build has no libclang to load, nor a C compiler's headers to read, so it
// carries the one header the standard library cannot do without (spec §14.2) and no other.
// Built everywhere, so a test can hold it to what libclang reads.
mod builtin;
#[cfg(not(target_family = "wasm"))]
mod clang;
#[cfg(not(target_family = "wasm"))]
mod disk;
mod passing;

#[cfg(target_family = "wasm")]
pub use builtin::import;
#[cfg(not(target_family = "wasm"))]
pub use clang::{files_read, import, libclang_major, reads_microsoft_headers};

/// No headers are read from a disk here, Microsoft's among them.
#[cfg(target_family = "wasm")]
pub fn reads_microsoft_headers() -> bool {
    false
}

/// The oldest libclang that reads a web build's C++ headers (T-0661): those of the libc++ the
/// pinned Emscripten carries (7.0.5's, LLVM 24), whose `#pragma clang attribute` with a
/// visibility attribute LLVM 19 refuses. 23 is the LLVM a release of `dz` bundles, and reads
/// them.
pub const WEB_LIBCLANG: u32 = 23;

/// The major version of the libclang that reads for `cross` or the host: none here, where
/// there is none.
#[cfg(target_family = "wasm")]
pub fn libclang_major(_cross: bool) -> Option<u32> {
    None
}

/// Every file an import in this process read. A WebAssembly build reads none: its one
/// header is built in.
#[cfg(target_family = "wasm")]
pub fn files_read() -> Vec<(std::path::PathBuf, u64, Option<std::time::SystemTime>)> {
    Vec::new()
}

/// The bytes of one of [`Header::files`]: from disk, or from the compiler itself for a
/// header a WebAssembly build carries.
pub fn read_file(path: &Path) -> std::io::Result<Vec<u8>> {
    #[cfg(target_family = "wasm")]
    if let Some(text) = builtin::text(path) {
        return Ok(text.as_bytes().to_vec());
    }
    std::fs::read(path)
}

// ---------------------------------------------------------------------------
// what an import produces
// ---------------------------------------------------------------------------

/// What one import read: a library's headers, parsed together as one unit, so what they
/// declare is one module (spec §15.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Header {
    /// The headers as the recipe wrote them, in order: `["raylib.h", "raymath.h"]`.
    pub requested: Vec<String>,
    /// Where the include search found each of `requested`, in the same order.
    pub paths: Vec<PathBuf>,
    /// Where the include search found the first of them.
    pub path: PathBuf,
    /// The files declarations came from, the header first; [`Decl::file`] indexes this.
    pub files: Vec<PathBuf>,
    pub decls: Vec<Decl>,
    /// Declarations that exist in C but not yet in Dazzle, and why.
    pub skipped: Vec<Skipped>,
    /// The structs and enums with no name of their own, which a typedef names: `Vector2`
    /// of `typedef struct { … } Vector2`. C spells those by the typedef's name, and every
    /// other struct as `struct Name` (spec §15.2); C++ writes both alike.
    #[serde(default)]
    pub typedef_named: Vec<String>,
    /// The header is C++: C cannot include it, so the C output reaches what it declares
    /// through wrappers generated over it, `extern "C"` functions a C++ compiler builds
    /// (T-0352). A C header parsed here is C's own, its functions called by their names.
    #[serde(default)]
    pub cpp: bool,
    /// Every class and struct the header defines, by its C++ path: what the C output needs
    /// to lay out a struct of the same size, and to know how one lives and dies (T-0352).
    #[serde(default)]
    pub layouts: std::collections::BTreeMap<String, Layout>,
    /// For each class with virtual functions, by its C++ path, a C++ class implementing
    /// them that forwards each to a function pointer: what a program writes in place of a
    /// Dazzle struct inheriting the class, which is not allowed (D-0148). The checker's
    /// error offers it to start from.
    #[serde(default)]
    pub forwarders: std::collections::BTreeMap<String, String>,
    /// The defines it was read with that a file it read mentions, sorted: the others change
    /// nothing in it, so two imports that agree on these read one text alike (T-0922).
    #[serde(default)]
    pub defines: Vec<String>,
    /// The header's variables that a macro written by its name may say, sorted: `glad_glClear` of
    /// `#define glClear glad_glClear`. Where a DLL holds the variable, C has to be told so before such
    /// a macro is used (T-1647).
    #[serde(default)]
    pub macro_variables: Vec<String>,
    /// Every name that a macro written by its name says, sorted: where the C writes the macro, a
    /// local of one of these names would be what the macro says (T-1651).
    #[serde(default)]
    pub macro_names: Vec<String>,
}

/// One C++ class in memory, as the compiler that reads the header lays it out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    pub size: u64,
    pub align: u64,
    /// Its public fields, by name, where they start. A field of an anonymous struct or union
    /// inside it is its own, as C reads it.
    pub fields: Vec<FieldAt>,
    /// C++ runs code when one dies: a destructor it declares, or one a member or base has.
    pub destructs: bool,
    /// It is not trivially copyable: a copy or move constructor or assignment, a destructor
    /// or a vtable, its own or a base's or a member's, or copy and move constructors all
    /// deleted. Copying its bytes may leave it wrong, as a class that keeps its own address
    /// is, or move what C++ never moves. The C output keeps one on the heap, and moves the
    /// pointer to it (T-0352, T-0377).
    pub boxed: bool,
    /// It has a public constructor taking no arguments, which makes a moved-from one again.
    pub default_ctor: bool,
    /// Only a constructor makes one: it has a virtual function, its own or a base's, a
    /// `virtual` base, or a constructor it or a base declares. It is no C++ aggregate, and
    /// a literal writing its fields would leave out its vtable, or step around what its
    /// constructor does, so Dazzle builds one only by calling a constructor (T-0367).
    #[serde(default)]
    pub ctor_only: bool,
    /// Its default constructor may do what zeroing it does not: it is no POD, as one with a
    /// vtable, a constructor, or a member's initialiser (`int cap = 16;`) is not, nor one
    /// holding such a class. Dazzle builds one at its default by that constructor, and where
    /// it has none, it has no default (T-0368).
    #[serde(default)]
    pub constructs: bool,
    /// It is packed, `__attribute__((packed))` or `#pragma pack`: some field sits at a byte
    /// its type's alignment would not put it, or may (T-0383). A C++ class so is packed to one
    /// byte, as the C struct that stands for it is, and any other packing of one is left out. A
    /// C struct is packed to any number of bytes, since C reads the header's own (T-1183).
    #[serde(default)]
    pub packed: bool,
    /// Something in it is a pointer or a reference, a private member, a base's or a member's
    /// too: it may keep memory of its own that no destructor says (T-1453).
    #[serde(default)]
    pub points_out: bool,
}

/// A field of a [`Layout`]: where it starts, in bits from the class's start, and the size
/// of its type in bytes. `bits` is a bit-field's width, and 0 for any other field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldAt {
    pub name: String,
    pub offset_bits: u64,
    pub size: u64,
    #[serde(default)]
    pub bits: u32,
}

impl Header {
    pub fn decl(&self, name: &str) -> Option<&Decl> {
        self.decls.iter().find(|d| d.name == name)
    }

    /// Every function and method as a recipe's `keeps` names it: a function by its
    /// namespaces and name (`ma_device_init`, `JPH::Thing`), a method by its type's name
    /// and its own (`Counter::get`), a constructor as `Counter::Counter` (spec §15.2).
    pub fn function_names(&self) -> Vec<String> {
        let mut out = Vec::new();
        for d in &self.decls {
            match &d.kind {
                DeclKind::Fn { .. } => out.push(d.qualified()),
                DeclKind::Struct { methods, .. } => {
                    for m in methods {
                        out.push(format!("{}::{}", d.qualified(), m.name));
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// Calls `from` `to` in Dazzle, as a recipe's `rename` asks (spec §15.1): a function, a
    /// type, a constant or a global by its namespaces and name, `match` or `n::match`, a
    /// namespace too; a method or an enumerator as `Type::name`; a struct's field as
    /// `Type.name`. C still has its own name for each, [`Decl::cpp`]. `false` where the header
    /// has no such name.
    ///
    /// C lets a type share its name with a function or a global, `struct stat` and `stat`. As
    /// in C, the plain name is then the other's and `struct stat` the type's (T-1191).
    pub fn rename(&mut self, from: &str, to: &str) -> bool {
        let mut found = false;
        let (tag, from) = split_tag(from);
        let is = |d: &Decl, ty: bool| d.kind.is_type() == ty && d.qualified() == from;
        let shared =
            self.decls.iter().any(|d| is(d, true)) && self.decls.iter().any(|d| is(d, false));
        let types = tag.is_some() || !shared;
        let others = tag.is_none();
        let (scope, name) = match from.rsplit_once("::") {
            Some((scope, name)) => (scope.split("::").collect::<Vec<_>>(), name),
            None => (Vec::new(), from),
        };
        let field = from.rsplit_once('.');
        for d in &mut self.decls {
            let here = d.qualified();
            // What a namespace or a class of this name holds is reached through it.
            if types
                && d.scope.len() > scope.len()
                && d.scope[scope.len()] == name
                && d.scope[..scope.len()] == scope[..]
            {
                d.scope[scope.len()] = to.to_owned();
                found |= others;
            }
            let of_this = scope.join("::") == here;
            match &mut d.kind {
                DeclKind::Struct { fields, methods, .. } => {
                    if let Some((_, f)) = field.filter(|(of, _)| *of == here) {
                        for x in fields.iter_mut().filter(|x| x.name == f) {
                            x.c_name.get_or_insert(std::mem::replace(&mut x.name, to.to_owned()));
                            found = true;
                        }
                    }
                    for m in methods.iter_mut() {
                        if m.is_ctor && here == from && types {
                            m.name = to.to_owned();
                        } else if of_this && !m.is_ctor && m.op.is_none() && m.name == name {
                            m.cpp_name.get_or_insert(std::mem::replace(&mut m.name, to.to_owned()));
                            found = true;
                        }
                    }
                }
                // C's enumerators are names of the header's own scope, and constants too.
                DeclKind::Enum { variants, scoped, .. }
                    if of_this || others && !*scoped && d.scope == scope =>
                {
                    for v in variants.iter_mut().filter(|v| v.name == name) {
                        v.name = to.to_owned();
                        found = true;
                    }
                }
                _ => {}
            }
            let meant = match d.kind.is_type() {
                true => types && tag.is_none_or(|t| d.kind.tag() == Some(t)),
                false => others,
            };
            if here == from && meant {
                d.name = to.to_owned();
                found = true;
            }
        }
        for s in &mut self.skipped {
            if types
                && s.scope.len() > scope.len()
                && s.scope[scope.len()] == name
                && s.scope[..scope.len()] == scope[..]
            {
                s.scope[scope.len()] = to.to_owned();
            }
        }
        found
    }

    /// Whether a call can hand C or C++ a pointer to Dazzle memory, which it might keep:
    /// some parameter is a pointer, a reference, or a struct by value with one inside it.
    /// Numbers, enums, callbacks and handles are values (spec §15.2, D-0094 point 6). A
    /// handle points at what the library made, never at a Dazzle value. A C string parameter
    /// is checked at each call instead, since text that lives as long as the program is safe
    /// to give it; one inside a struct, or named through an alias, is a pointer (T-0615).
    pub fn takes_pointer(&self, params: &[Param]) -> bool {
        params.iter().any(|p| !self.is_value(&p.ty, &mut Vec::new(), true))
    }

    /// A [`CType::Named`] or an alias's target is the C++ path, `::MiniVec2`.
    fn decl_by_cpp(&self, cpp: &str) -> Option<&Decl> {
        self.decls.iter().find(|d| {
            d.cpp == cpp && !matches!(d.kind, DeclKind::Fn { .. } | DeclKind::Static { .. })
        })
    }

    /// The struct, union or handle Dazzle code names `name`, `JPH::Body`, a typedef of one
    /// seen through: its C++ path, [`Decl::cpp`].
    pub fn type_named(&self, name: &str) -> Option<&str> {
        self.decls.iter().filter(|d| d.qualified() == name).find_map(|d| match &d.kind {
            DeclKind::Struct { .. } => Some(d.cpp.as_str()),
            DeclKind::Alias { target } => {
                let of = self.decl_by_cpp(target)?;
                matches!(of.kind, DeclKind::Struct { .. }).then_some(of.cpp.as_str())
            }
            _ => None,
        })
    }

    /// The field `path` leads to from the struct or union `cpp`, through the structs and unions
    /// it holds by value: `["common", "type"]`.
    pub fn member(&self, cpp: &str, path: &[String]) -> Option<&Field> {
        let (first, rest) = path.split_first()?;
        let DeclKind::Struct { fields, .. } = &self.decl_by_cpp(cpp)?.kind else { return None };
        let field = fields.iter().find(|f| f.name == *first)?;
        match &field.ty {
            _ if rest.is_empty() => Some(field),
            CType::Named(inner) => self.member(inner, rest),
            _ => None,
        }
    }

    /// The integer a `case` compares a tag of this type with: a number's own, or an enum's.
    pub fn tag_type(&self, ty: &CType) -> Option<CInt> {
        match ty {
            CType::Int(i) => Some(*i),
            CType::Named(cpp) => match &self.decl_by_cpp(cpp)?.kind {
                DeclKind::Enum { backing, .. } => Some(*backing),
                _ => None,
            },
            _ => None,
        }
    }

    /// The value of the constant Dazzle code names `name`: an enumerator, an integer macro or a
    /// `const` of the header's.
    pub fn constant(&self, name: &str) -> Option<i128> {
        self.decls.iter().find_map(|d| match &d.kind {
            DeclKind::Const { value: ConstValue::Int(v), .. } if d.qualified() == name => Some(*v),
            DeclKind::Enum { variants, .. } => {
                let v = name.strip_prefix(&d.qualified())?.strip_prefix("::")?;
                variants.iter().find(|x| x.name == v).map(|x| x.value)
            }
            _ => None,
        })
    }

    /// `param`: `ty` is a parameter's own type, not a field's, an element's or an alias's.
    fn is_value(&self, ty: &CType, seen: &mut Vec<String>, param: bool) -> bool {
        match ty {
            CType::Void
            | CType::Bool
            | CType::Int(_)
            | CType::Size { .. }
            | CType::Float { .. }
            | CType::Fn { .. } => true,
            CType::CStr => param,
            CType::Ptr { pointee, .. } => self.is_handle(pointee),
            // A view is a pointer and a length (D-0147), which C++ may keep as it may keep
            // any pointer (spec §15.2).
            CType::Ref { .. }
            | CType::Unsupported(_)
            | CType::StrView
            | CType::Span { .. }
            | CType::Std(_)
            | CType::Instance { .. } => false,
            CType::Array { elem, .. } => self.is_value(elem, seen, false),
            CType::Named(name) => {
                if seen.contains(name) {
                    return true;
                }
                seen.push(name.clone());
                match self.decl_by_cpp(name).map(|d| &d.kind) {
                    Some(DeclKind::Struct { fields, .. }) => {
                        fields.iter().all(|f| self.is_value(&f.ty, seen, false))
                    }
                    Some(DeclKind::Alias { target }) => {
                        self.is_value(&CType::Named(target.clone()), seen, false)
                    }
                    Some(DeclKind::Enum { .. } | DeclKind::Const { .. }) => true,
                    Some(
                        DeclKind::Fn { .. } | DeclKind::Static { .. } | DeclKind::TypeName { .. },
                    )
                    | None => false,
                }
            }
        }
    }

    /// A struct the header declares and never defines, which only the library can make.
    fn is_handle(&self, ty: &CType) -> bool {
        if matches!(ty, CType::Instance { .. }) {
            return true;
        }
        let CType::Named(name) = ty else { return false };
        match self.decl_by_cpp(name).map(|d| &d.kind) {
            Some(DeclKind::Struct { opaque, .. }) => *opaque,
            Some(DeclKind::Alias { target }) => self.is_handle(&CType::Named(target.clone())),
            _ => false,
        }
    }
}

impl Decl {
    /// Its namespaces and name, as Dazzle code and a recipe's `keeps` write it.
    pub fn qualified(&self) -> String {
        let mut parts = self.scope.clone();
        parts.push(self.name.clone());
        parts.join("::")
    }
}

/// A byte range in one of [`Header::files`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Loc {
    pub file: u32,
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Decl {
    /// The name Dazzle knows it by — the C++ name unqualified, or the name
    /// `[cpp.instantiate]` gave a template instance (spec §15.4).
    pub name: String,
    /// The enclosing C++ namespaces, outermost first. Empty in a C header (spec §15.2).
    pub scope: Vec<String>,
    /// Exactly what the generated C++ writes for it: `::InitWindow`, `::JPH::Body`,
    /// `::std::vector<float>`. Kept beside the name because the two differ as soon as
    /// namespaces or template instances are involved, and codegen must never guess.
    pub cpp: String,
    pub loc: Loc,
    /// The documentation comment written above it in the header, markers stripped — what an
    /// editor shows on hover. Doxygen's `@param`/`\brief` are kept as written: they are what
    /// the header's author wrote, and rewriting them would lose information.
    pub docs: String,
    pub kind: DeclKind,
}

/// `struct info` as the word it begins with and the name, `info`; any other name whole.
pub fn split_tag(name: &str) -> (Option<&str>, &str) {
    match name.split_once(' ') {
        Some((tag @ ("struct" | "union" | "enum"), rest)) => (Some(tag), rest.trim()),
        _ => (None, name),
    }
}

impl DeclKind {
    /// Whether it is a type, which C keeps apart from the names of values.
    pub fn is_type(&self) -> bool {
        !matches!(self, Self::Fn { .. } | Self::Static { .. } | Self::Const { .. })
    }

    /// What C writes before the name of such a type, `struct`.
    pub fn tag(&self) -> Option<&'static str> {
        match self {
            Self::Struct { is_union: true, .. } => Some("union"),
            Self::Struct { .. } => Some("struct"),
            Self::Enum { .. } => Some("enum"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DeclKind {
    /// `ret_cast` is the Dazzle-side C++ type a returned pointer must be cast back to,
    /// for the same reason as [`Param::c_cast`].
    ///
    /// `printf`: a variadic function of `printf`'s kind, whose last parameter is its format
    /// (`ImGui::Text(const char* fmt, ...)`). Dazzle passes one text there, and the call is
    /// written with `"%s"` as the format and the text after it (spec §15.2, T-0008).
    Fn {
        params: Vec<Param>,
        ret: CType,
        ret_cast: bool,
        #[serde(default)]
        printf: bool,
    },
    /// `opaque` when the header declares the struct and never defines it — `RGFW_window`,
    /// `FILE`. Its size is unknown, so it is a handle: usable behind a pointer and never by
    /// value, and it has no fields to name (spec §15.2, §18.40).
    ///
    /// `is_union` for a C `union`, whose members are the same memory rather than fields
    /// beside each other. Dazzle's own `union` is tagged (§7.5), which a C one is not, so it
    /// comes in as a type whose members overlap exactly as they do in C (§18.41).
    Struct {
        fields: Vec<Field>,
        opaque: bool,
        is_union: bool,
        /// A C++ class's public member functions, in declaration order (spec §15.2). Empty
        /// for a C struct, which has none.
        methods: Vec<Method>,
        /// The class has a destructor C++ runs itself, which makes it move-only in Dazzle
        /// unless it also has a copy constructor (spec §15.2).
        move_only: bool,
        /// A C++ class's `static constexpr` and `static const` data members whose value
        /// libclang can evaluate, which Dazzle names as associated constants,
        /// `Buffer::MAX` (spec §7.3, §15.2).
        #[serde(default)]
        consts: Vec<StaticConst>,
        /// The C++ paths of the classes it derives from publicly, its bases' bases too, each
        /// once: what a `&` to it converts to (spec §15.2, T-0018). A base reached by two
        /// paths is not one, since C++ cannot say which of the two is meant. Its fields and
        /// methods already hold what it inherits.
        #[serde(default)]
        bases: Vec<String>,
        /// How many type parameters it has: a handle for a standard library template's
        /// instances, `std::vector`, has as many as they are written with (D-0150). Zero
        /// for anything else.
        #[serde(default)]
        type_params: usize,
    },
    /// An unscoped enum's enumerators are *also* imported as [`DeclKind::Const`]s at the
    /// header's scope, since C code uses them as plain integers (spec §15.2).
    Enum { scoped: bool, backing: CInt, variants: Vec<Enumerator> },
    /// `typedef Texture Texture2D`: a second name for a struct or enum.
    Alias { target: String },
    /// `typedef int (*AddProc)(int, int)` and `typedef long GLsizeiptr`: a name for a
    /// function pointer's type or a number's, which Dazzle names as that type (spec §15.2;
    /// T-0094, D-0239).
    TypeName { ty: CType },
    /// A global variable, `extern int counter;`: a Dazzle `static` of its type, which C++
    /// owns, builds and destroys (spec §7.7, §15.2; T-0364).
    Static { ty: CType },
    /// An unscoped enumerator, an object-like macro that is a number, or a `const` or
    /// `constexpr` variable whose value libclang can read.
    Const {
        value: ConstValue,
        from_macro: bool,
        /// A variable's declared type, which the constant keeps as a Dazzle `const` keeps
        /// its own (spec §15.2, T-0359). `None` for a macro or an enumerator, whose integer
        /// is untyped as a literal is.
        #[serde(default)]
        ty: Option<CType>,
    },
}

/// `static constexpr int MAX = 1024;` in a class: a value the C is written with, so it needs
/// no wrapper. `ty` is the member's own type, which a Dazzle `const` declared in a type
/// writes too (spec §7.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StaticConst {
    pub name: String,
    pub loc: Loc,
    pub ty: CType,
    pub value: ConstValue,
    pub docs: String,
}

/// A C++ member function, which Dazzle calls as a method (spec §15.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Method {
    pub name: String,
    pub loc: Loc,
    pub params: Vec<Param>,
    pub ret: CType,
    pub ret_cast: bool,
    /// A `const` member function reads its receiver and takes `&self`; any other takes
    /// `&mut self`. `None` is a `static` member function, called through the type.
    pub receiver: Option<Receiver>,
    /// The comment above it in the header (see [`Decl::docs`]).
    pub docs: String,
    /// A constructor, which Dazzle calls as `Class(args)` (spec §15.2).
    pub is_ctor: bool,
    /// An operator, which is no method a program names: the class implements the operator
    /// trait it stands for, whose method calls it (spec §11.2, §15.2). A free operator
    /// whose first operand is the class is one too, that operand its receiver.
    #[serde(default)]
    pub op: Option<Operator>,
    /// The name C++ calls it by, where that is not `name`: a member function template's
    /// instance, `get<int>`, imported as the name `[cpp.instantiate]` gives it (T-0365).
    #[serde(default)]
    pub cpp_name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Receiver {
    Ref,
    MutRef,
}

/// A C++ operator as the operator trait of spec §11.2 it becomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Operator {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Neg,
    AddAssign,
    SubAssign,
    MulAssign,
    DivAssign,
    RemAssign,
    Eq,
    /// `Ord::cmp`, made from the class's `operator<` and `operator==`: C++ has no one
    /// operator that answers it.
    Cmp,
    Index,
    IndexMut,
}

impl Operator {
    /// The operator for C++'s `operator<symbol>` taking `operands` operands, the object
    /// included. `<` is not one: it is half of [`Operator::Cmp`].
    pub fn of(symbol: &str, operands: usize) -> Option<Operator> {
        use Operator::*;
        Some(match (symbol, operands) {
            ("+", 2) => Add,
            ("-", 2) => Sub,
            ("*", 2) => Mul,
            ("/", 2) => Div,
            ("%", 2) => Rem,
            ("-", 1) => Neg,
            ("+=", 2) => AddAssign,
            ("-=", 2) => SubAssign,
            ("*=", 2) => MulAssign,
            ("/=", 2) => DivAssign,
            ("%=", 2) => RemAssign,
            ("==", 2) => Eq,
            ("[]", 2) => Index,
            _ => return None,
        })
    }

    /// The prelude trait it implements, and that trait's method.
    pub fn trait_method(self) -> (&'static str, &'static str) {
        use Operator::*;
        match self {
            Add => ("Add", "add"),
            Sub => ("Sub", "sub"),
            Mul => ("Mul", "mul"),
            Div => ("Div", "div"),
            Rem => ("Rem", "rem"),
            Neg => ("Neg", "neg"),
            AddAssign => ("AddAssign", "add_assign"),
            SubAssign => ("SubAssign", "sub_assign"),
            MulAssign => ("MulAssign", "mul_assign"),
            DivAssign => ("DivAssign", "div_assign"),
            RemAssign => ("RemAssign", "rem_assign"),
            Eq => ("Eq", "eq"),
            Cmp => ("Ord", "cmp"),
            Index => ("Index", "index"),
            IndexMut => ("IndexMut", "index_mut"),
        }
    }

    /// How C++ writes it with the object `a` and, for two operands, `b`.
    pub fn cpp(self, a: &str, b: &str) -> String {
        use Operator::*;
        let infix = |o: &str| format!("({a}) {o} ({b})");
        match self {
            Add => infix("+"),
            Sub => infix("-"),
            Mul => infix("*"),
            Div => infix("/"),
            Rem => infix("%"),
            Neg => format!("-({a})"),
            AddAssign => infix("+="),
            SubAssign => infix("-="),
            MulAssign => infix("*="),
            DivAssign => infix("/="),
            RemAssign => infix("%="),
            Eq => infix("=="),
            // `Ordering`'s values, which is how C holds it.
            Cmp => format!("(({a}) < ({b})) ? -1 : ((({a}) == ({b})) ? 0 : 1)"),
            Index | IndexMut => format!("({a})[{b}]"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Param {
    pub name: String,
    pub ty: CType,
    /// The C spelling to cast to when Dazzle's own is a different C++ type: `char *` is not
    /// `int8_t *` (that is `signed char *`), and `long *` is not `int32_t *` even where the
    /// two are the same width. Pointers do not convert between them (spec §15.2).
    pub c_cast: Option<String>,
    /// `int flags = 0`: a call may leave it out, and C++ supplies the header's default
    /// (spec §15.2). Never a Dazzle expression: the emitted call simply stops short of it.
    pub has_default: bool,
    /// `__attribute__((nonnull))`, naming it or naming none, or `T * _Nonnull`: C says the
    /// pointer is never null, so Dazzle refuses `null` for it (spec §15.2, T-0378).
    #[serde(default)]
    pub nonnull: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Field {
    pub name: String,
    pub ty: CType,
    pub loc: Loc,
    /// The comment above it in the header (see [`Decl::docs`]).
    pub docs: String,
    /// `unsigned flags : 3` — read and written like any other member, but C++ forbids
    /// taking its address, so Dazzle does too (spec §15.2).
    pub bitfield: bool,
    /// A bit-field's width in bits, and 0 for any other field: a constant written to one
    /// must fit it (T-0382).
    #[serde(default)]
    pub width: u32,
    /// `const int k;`: a literal sets it, as C++'s aggregate initialisation does, and
    /// nothing writes it after, since writing a `const` object is undefined (T-0384).
    #[serde(default)]
    pub read_only: bool,
    /// A member of an anonymous `union` written in the struct, `struct { int kind; union { … };
    /// }`, which C makes a member of the struct: it shares its bytes as a union's does (spec
    /// §15.2, D-0237).
    #[serde(default)]
    pub in_union: bool,
    /// The header's spelling of a pointer Dazzle spells as another C type, `char **` for
    /// `^mut ^mut i8`, as [`Param::c_cast`]: the field is read and written cast to Dazzle's.
    #[serde(default)]
    pub c_cast: Option<String>,
    /// What the header calls it, where [`Header::rename`] gave it another name. Never in what
    /// an import keeps on disk, which is the header's own.
    #[serde(skip)]
    pub c_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Enumerator {
    pub name: String,
    pub value: i128,
    pub loc: Loc,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ConstValue {
    Int(i128),
    /// `single` when written with an `f` suffix, which makes it a C `float`.
    Float {
        value: f64,
        single: bool,
    },
    /// A macro whose value is not a number but which clang can give a type — raylib's
    /// `RAYWHITE`, a `Color` compound literal. Emitted as the macro's own name (§15.2).
    Typed(CType),
}

impl ConstValue {
    /// The value as C writes it, `1024` or `2.5f`; `None` for a macro with a type of its
    /// own, which is written by its name.
    pub fn c_literal(&self) -> Option<String> {
        match self {
            // Past an `int` it says its own width: MSVC reads a bare 3000000000 as unsigned,
            // and C has no negative literal for the lowest value of a type (T-0949).
            ConstValue::Int(v) => Some(match *v {
                v if v == i128::from(i64::MIN) => "(-9223372036854775807LL - 1)".to_owned(),
                v if v > i128::from(i64::MAX) => format!("{v}ULL"),
                v if v <= i128::from(i32::MIN) || v > i128::from(i32::MAX) => format!("{v}LL"),
                v => format!("{v}"),
            }),
            ConstValue::Float { value, single } => {
                Some(format!("{value:?}{}", if *single { "f" } else { "" }))
            }
            ConstValue::Typed(_) => None,
        }
    }
}

#[derive(Clone, Copy, Eq, Serialize, Deserialize)]
pub struct CInt {
    pub bits: u8,
    pub signed: bool,
    /// C's `long` and `unsigned long`, whose width is the target's: 32 bits on Windows and the
    /// web, 64 on Linux and macOS. `bits` is this target's. What is written for every target,
    /// a binding (§15.2), cannot name one width for it.
    #[serde(default)]
    pub varies: bool,
}

/// Two integers are one type when they are on this target: `long` and `long long` are both
/// 64 bits on Linux, and one `std::vector` instance (`varies` is about other targets).
/// Written as it is compared, since an instance's arguments are told apart by this text:
/// `std::vector<long>` and `std::vector<long long>` are one instance where both are 64 bits.
impl std::fmt::Debug for CInt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CInt").field("bits", &self.bits).field("signed", &self.signed).finish()
    }
}

impl PartialEq for CInt {
    fn eq(&self, other: &Self) -> bool {
        self.bits == other.bits && self.signed == other.signed
    }
}

/// A C type, in the terms Dazzle maps it to (spec §15.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CType {
    Void,
    Bool,
    Int(CInt),
    /// `size_t` and `uintptr_t` (unsigned), `ptrdiff_t` and `intptr_t` (signed): Dazzle's
    /// `usize` and `isize` rather than whatever width they have here.
    Size {
        signed: bool,
    },
    Float {
        bits: u8,
    },
    /// `const char *`.
    CStr,
    Ptr {
        mutable: bool,
        pointee: Box<CType>,
    },
    /// `float m[16]` — a fixed-size array, as a struct member has one.
    Array {
        len: u64,
        elem: Box<CType>,
    },
    /// `void (*)(const RGFW_event *)` — a callback, which is Dazzle's `fn(…) -> T`.
    Fn {
        params: Vec<CType>,
        ret: Box<CType>,
    },
    /// `const T&` and `T&`, which are Dazzle's `&T` and `&mut T` (spec §15.2). A C++ API
    /// takes one almost everywhere a C API would take a pointer.
    Ref {
        mutable: bool,
        referent: Box<CType>,
    },
    /// A struct or enum imported from the same header, by the name it was imported under.
    Named(String),
    /// Something Dazzle cannot name yet, as C spells it.
    Unsupported(String),
    /// `std::string_view`, only as a parameter, by value or `const&`: Dazzle's `str`, which
    /// the wrapper makes a view of without copying (D-0147).
    StrView,
    /// `std::span<T>` and `std::span<const T>`, only as a parameter: `&mut []T` and `&[]T`
    /// (D-0147).
    Span {
        mutable: bool,
        elem: Box<CType>,
    },
    /// A C++ standard library type by value or by reference, as written (`std::string`):
    /// what uses one is left out of the import, as for [`CType::Unsupported`], with D-0147
    /// as the reason. A pointer to one with a plain name is a handle instead.
    Std(String),
    /// A standard library template's instance, only behind a pointer or as another's
    /// argument: a handle whose type has the arguments the header wrote, mapped as any type
    /// is, `^lib::std::vector<i32>` for `std::vector<int>*` (D-0150). `template` is the
    /// handle's path, `::std::vector`, and `cpp` the instance as C++ spells it in full.
    Instance {
        template: String,
        args: Vec<CType>,
        cpp: String,
    },
}

impl CType {
    /// What takes a declaration using it out of the import: a type Dazzle cannot name yet,
    /// or a C++ standard library one (D-0147).
    pub fn is_blocked(&self) -> bool {
        matches!(self, CType::Unsupported(_) | CType::Std(_))
    }

    /// A standard library view, which crosses only as a parameter (D-0147).
    pub fn is_view(&self) -> bool {
        matches!(self, CType::StrView | CType::Span { .. })
    }
}

/// A declaration left out of the import, and why (T-0015).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Skipped {
    /// As a program would write it below its namespace: `greet`, a member function
    /// `Buffer::live`, a field `Named.numbers`.
    pub name: String,
    /// The namespaces it was declared in, outermost first, as [`Decl::scope`].
    #[serde(default)]
    pub scope: Vec<String>,
    pub loc: Loc,
    pub reason: String,
    /// What to do about it, where there is something: for a declaration left out because
    /// of a C++ standard library type, the shim to put in front of it (D-0147, spec §15.6).
    #[serde(default)]
    pub help: Option<String>,
}

/// How the reason of a typedef that is left out begins.
pub const TYPEDEF: &str = "it names ";

/// The reason of a macro that takes arguments.
pub const MACRO_CALL: &str = "it is a macro that takes arguments, text C puts in place of a call";

impl Skipped {
    /// The class it is a member of, and its own name: `(Some("Buffer"), "live")` for
    /// `Buffer::live` or `Buffer.live`, `(None, "greet")` for a free one.
    pub fn split(&self) -> (Option<&str>, &str) {
        match self.name.split_once("::").or_else(|| self.name.split_once('.')) {
            Some((owner, member)) => (Some(owner), member),
            None => (None, &self.name),
        }
    }
}

/// Why a header could not be imported at all.
#[derive(Debug, Clone, PartialEq)]
pub enum ImportError {
    /// libclang could not be found or loaded.
    Unavailable(String),
    /// clang could not read the header — it was not found, or it has errors. Formatted
    /// clang diagnostics, errors only.
    Failed(Vec<String>),
}

/// What to import, and how the header is to be read: with exactly the flags the generated
/// C++ is compiled with, from the directory it is compiled in (spec §15.1).
pub struct Request<'a> {
    /// The headers to read, as `#include <…>` names them; several are parsed as one unit.
    pub headers: &'a [String],
    pub include_dirs: &'a [PathBuf],
    pub defines: &'a [String],
    pub cpp_standard: &'a str,
    /// Where the generated C++ lives, so a quoted `#include` is searched for from the same
    /// place the C++ compiler will search it from.
    pub from_dir: &'a Path,
    /// `[cpp.instantiate]`: the C++ type to name, and the Dazzle name to import it under.
    /// Templates are not mapped onto Dazzle generics; the instantiations a project asks for
    /// are imported as ordinary concrete types (spec §15.4).
    pub instantiate: &'a [(String, String)],
    /// Where imports are kept between processes (T-0101): the per-user cache `dz` keeps
    /// what every project shares in. `None` keeps them only in this process.
    pub cache: Option<&'a Path>,
    /// What makes clang read the headers for the machine the program is built for, when that
    /// is not the one `dz` runs on (T-0020): the triple, and where that target's C library
    /// headers are, as its compiler says (`--target=…`, `--sysroot=…`). Empty for the host,
    /// which libclang reads by its own default.
    pub target: &'a [String],
}

#[cfg(test)]
mod tests {
    use super::clang::{clang_major, find_resource_dir, number};
    use super::ConstValue;
    use std::path::{Path, PathBuf};

    #[test]
    fn the_major_version_is_read_whoever_built_clang() {
        assert_eq!(clang_major("clang version 23.1.3").as_deref(), Some("23"));
        assert_eq!(clang_major("Ubuntu clang version 18.1.3 (1ubuntu1)").as_deref(), Some("18"));
        assert_eq!(
            clang_major("Apple clang version 17.0.0 (clang-1700.0.13.3)").as_deref(),
            Some("17")
        );
        assert_eq!(clang_major("clang"), None);
    }

    /// A fake LLVM layout under the system's temp directory, so these tests read nothing
    /// that is installed on the machine running them.
    struct Layout(PathBuf);

    impl Layout {
        fn new(name: &str) -> Layout {
            let root =
                std::env::temp_dir().join(format!("dz_resdir_{name}_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            Layout(root)
        }

        fn file(&self, rel: &str) -> PathBuf {
            let p = self.0.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "").unwrap();
            p
        }

        fn found(&self, lib: &Path, version: &str) -> Option<String> {
            let d = find_resource_dir(lib, version)?;
            Some(d.strip_prefix(&self.0).unwrap().to_string_lossy().replace('\\', "/"))
        }
    }

    impl Drop for Layout {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_resource_directory_is_beside_the_library() {
        let l = Layout::new("beside");
        let lib = l.file("usr/lib/libclang.so.23.1");
        l.file("usr/lib/clang/23/include/stddef.h");
        // Another version's headers are never taken.
        l.file("usr/lib/clang/22/include/stddef.h");
        assert_eq!(l.found(&lib, "clang version 23.1.3").as_deref(), Some("usr/lib/clang/23"));
        assert_eq!(l.found(&lib, "clang version 21.1.8"), None);
    }

    #[test]
    fn a_library_in_bin_finds_the_sibling_lib() {
        let l = Layout::new("bin");
        let lib = l.file("LLVM/bin/libclang.dll");
        l.file("LLVM/lib/clang/21/include/stddef.h");
        assert_eq!(l.found(&lib, "clang version 21.1.0").as_deref(), Some("LLVM/lib/clang/21"));
    }

    #[test]
    fn a_directory_named_by_the_full_version_counts() {
        let l = Layout::new("apple");
        let lib = l.file("usr/lib/libclang.dylib");
        l.file("usr/lib/clang/15.0.0/include/stddef.h");
        assert_eq!(
            l.found(&lib, "Apple clang version 15.0.0 (clang-1500.3.9.4)").as_deref(),
            Some("usr/lib/clang/15.0.0")
        );
    }

    /// A WebAssembly build knows `stdlib.h` only as `builtin.rs` writes it, so what it says
    /// of each function must be what libclang reads from the real header.
    #[test]
    fn the_carried_stdlib_says_what_the_real_one_does() {
        let req = super::Request {
            headers: &["stdlib.h".to_owned()],
            include_dirs: &[],
            defines: &[],
            cpp_standard: "c++17",
            from_dir: &std::env::temp_dir(),
            instantiate: &[],
            cache: None,
            target: &[],
        };
        let real = match super::clang::import(&req) {
            Ok(h) => h,
            Err(super::ImportError::Unavailable(e)) => {
                eprintln!("skipped: libclang is not available ({e})");
                return;
            }
            Err(e) => panic!("stdlib.h did not import: {e:?}"),
        };
        // Where it is, what its comment says and what its parameters are called differ by C
        // library (`__size`, `_Size`); what it is cannot.
        let unnamed = |kind: &super::DeclKind| match kind {
            super::DeclKind::Fn { params, ret, ret_cast, printf } => super::DeclKind::Fn {
                params: params
                    .iter()
                    .map(|p| super::Param { name: String::new(), ..p.clone() })
                    .collect(),
                ret: ret.clone(),
                ret_cast: *ret_cast,
                printf: *printf,
            },
            other => other.clone(),
        };
        for carried in super::builtin::stdlib().decls {
            let found = real.decl(&carried.name).expect("the real stdlib.h declares it");
            assert_eq!(
                (&found.cpp, &found.scope, unnamed(&found.kind)),
                (&carried.cpp, &carried.scope, unnamed(&carried.kind)),
                "`{}`",
                carried.name
            );
        }
    }

    #[test]
    fn a_directory_without_the_headers_does_not_count() {
        let l = Layout::new("empty");
        let lib = l.file("usr/lib/libclang.so");
        std::fs::create_dir_all(l.0.join("usr/lib/clang/23/include")).unwrap();
        assert_eq!(l.found(&lib, "clang version 23.1.3"), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_library_is_followed_to_where_it_lives() {
        let l = Layout::new("symlink");
        let real = l.file("usr/lib/llvm21/lib/libclang.so.21.1");
        l.file("usr/lib/llvm21/lib/clang/21/include/stddef.h");
        let link = l.0.join("usr/lib/libclang.so.21.1");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        // `canonicalize` resolves the temp directory too (`/tmp` is a link on macOS), so
        // compare against the canonical root.
        let found = find_resource_dir(&link, "clang version 21.1.8").unwrap();
        let root = std::fs::canonicalize(&l.0).unwrap();
        assert_eq!(found, root.join("usr/lib/llvm21/lib/clang/21"));
    }

    #[test]
    fn a_macro_is_a_constant_only_when_it_is_a_number() {
        assert_eq!(number(&["7"]), Some(ConstValue::Int(7)));
        assert_eq!(number(&["0x10u"]), Some(ConstValue::Int(16)));
        assert_eq!(number(&["010"]), Some(ConstValue::Int(8)));
        assert_eq!(number(&["(", "-", "1", ")"]), Some(ConstValue::Int(-1)));
        assert_eq!(number(&["0.5f"]), Some(ConstValue::Float { value: 0.5, single: true }));
        assert_eq!(number(&["1e3"]), Some(ConstValue::Float { value: 1000.0, single: false }));
        assert_eq!(number(&["1", "<<", "3"]), None);
        assert_eq!(number(&["\"text\""]), None);
    }
}
