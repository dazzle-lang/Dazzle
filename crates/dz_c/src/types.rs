//! Dazzle types as C types (T-0338): one C struct per optional, slice, tuple, array, range
//! and result type the program uses, where `dz_cpp` instantiated the runtime's templates,
//! written before anything that holds one by value.

use std::collections::HashMap;
use std::fmt::Write;

use dz_check::ItemSig;
use dz_hir::ty::{FloatTy, IntTy, Ty};
use dz_resolve::{SymbolId, SymbolKind};

use crate::Gen;

pub fn int_name(i: IntTy) -> &'static str {
    match i {
        IntTy::I8 => "int8_t",
        IntTy::I16 => "int16_t",
        IntTy::I32 => "int32_t",
        IntTy::I64 => "int64_t",
        IntTy::U8 => "uint8_t",
        IntTy::U16 => "uint16_t",
        IntTy::U32 => "uint32_t",
        IntTy::U64 => "uint64_t",
        IntTy::Isize => "intptr_t",
        IntTy::Usize => "size_t",
    }
}

/// The unsigned type of the same width, which signed arithmetic goes through so that it
/// wraps rather than being undefined (spec §5.1).
pub fn unsigned_of(i: IntTy) -> &'static str {
    match i {
        IntTy::I8 | IntTy::U8 => "uint8_t",
        IntTy::I16 | IntTy::U16 => "uint16_t",
        IntTy::I32 | IntTy::U32 => "uint32_t",
        IntTy::I64 | IntTy::U64 => "uint64_t",
        IntTy::Isize | IntTy::Usize => "size_t",
    }
}

impl Gen<'_> {
    /// A short name for a type, for building the names of the types and functions made
    /// from it. Readable, and the same in every build, so an edit elsewhere renames nothing.
    pub fn mangle(&self, t: &Ty) -> String {
        match t {
            Ty::Void => "void".into(),
            Ty::Never => "never".into(),
            Ty::Bool => "bool".into(),
            Ty::Char => "char".into(),
            Ty::Int(i) => i.name().into(),
            Ty::Float(f) => f.name().into(),
            Ty::Str | Ty::ConstStr => "str".into(),
            Ty::CStr | Ty::ConstCStr | Ty::RawCStr => "cstr".into(),
            // `^T` and `^mut T` apart: C spells the first `T const*` (`c_ty`).
            Ty::Ptr { inner, mutable: false } | Ty::OwnPtr { inner, mutable: false } => {
                format!("pc_{}", self.mangle(inner))
            }
            Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => format!("p_{}", self.mangle(inner)),
            // `&T` and `&mut T` apart: a trait may be implemented for each, differently.
            Ty::Ref { inner, mutable: true } => format!("rm_{}", self.mangle(inner)),
            Ty::Ref { inner, .. } => format!("r_{}", self.mangle(inner)),
            Ty::Optional(inner) => format!("opt_{}", self.mangle(inner)),
            Ty::Fallible(inner) => format!("res_{}", self.mangle(inner)),
            Ty::Array { len, elem } => format!("arr{len}_{}", self.mangle(elem)),
            Ty::Slice { elem, .. } | Ty::ConstSlice(elem) => format!("sl_{}", self.mangle(elem)),
            Ty::Tuple(ts) => {
                let parts: Vec<String> = ts.iter().map(|t| self.mangle(t)).collect();
                format!("tup{}_{}", ts.len(), parts.join("_"))
            }
            Ty::Range(inner) => format!("range_{}", self.mangle(inner)),
            Ty::Fn { params, ret, .. } => {
                let parts: Vec<String> = params.iter().map(|t| self.mangle(t)).collect();
                format!("fn{}_{}_{}", params.len(), parts.join("_"), self.mangle(ret))
            }
            Ty::Named { sym, args } => {
                let s = self.res.symbol(*sym);
                let base = format!("{}_{}", self.module_c(s.module), sanitize(&s.name));
                if args.is_empty() {
                    base
                } else {
                    let parts: Vec<String> = args.iter().map(|t| self.mangle(t)).collect();
                    format!("{base}_{}_{}", args.len(), parts.join("_"))
                }
            }
            Ty::Builtin(b) => format!("builtin_{b:?}"),
            Ty::Variant(sym, i, args) => {
                format!("{}_v{i}", self.mangle(&Ty::Named { sym: *sym, args: args.clone() }))
            }
            other => format!("unsupported_{}", sanitize(&format!("{other:?}"))),
        }
    }

    /// The C type of a value of `t`, defining it first if it is one of the program's own.
    pub fn c_ty(&mut self, t: &Ty) -> String {
        match t {
            Ty::Void | Ty::Never => "void".into(),
            Ty::Bool => "bool".into(),
            Ty::Char => "uint32_t".into(),
            Ty::Int(i) => int_name(*i).into(),
            Ty::Float(FloatTy::F32) => "float".into(),
            Ty::Float(FloatTy::F64) => "double".into(),
            Ty::Str | Ty::ConstStr => "dz_str".into(),
            Ty::CStr | Ty::ConstCStr | Ty::RawCStr => "const char*".into(),
            Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } | Ty::Ref { inner, .. } => {
                if let Some(trait_sym) = self.trait_object(t) {
                    return self.dyn_type(trait_sym);
                }
                // A `^T` is only read through, and C says so as the importer reads it: C's
                // `const T *` is `^T` (spec §15.2). A callback a C library takes is then the
                // type the library declares, `void (*)(const sapp_event *, void *)`, which a
                // function pointer must match exactly; the C++ output's `^T` is `const T*`
                // too. Written after the type, so that `^^T` is `T const* const*`.
                let read_only =
                    matches!(t, Ty::Ptr { mutable: false, .. } | Ty::OwnPtr { mutable: false, .. });
                let star = if read_only { " const*" } else { "*" };
                match &**inner {
                    // `&[]T` is the slice itself; `&str` the string view.
                    Ty::Slice { .. } | Ty::ConstSlice(_) | Ty::Str | Ty::ConstStr
                        if matches!(t, Ty::Ref { .. }) =>
                    {
                        self.c_ty(inner)
                    }
                    Ty::Void => format!("void{star}"),
                    _ => {
                        let inner_c = self.c_ty_behind_pointer(inner);
                        format!("{inner_c}{star}")
                    }
                }
            }
            Ty::Builtin(b) => match format!("{b:?}").as_str() {
                "Error" => "dz_Error".into(),
                "SourceLocation" => "dz_SourceLocation".into(),
                other => {
                    self.unsupported(format!("builtin type {other}"));
                    "int".into()
                }
            },
            Ty::Named { sym, .. } if self.foreign_c_name(*sym).is_some() => {
                self.foreign_c_name(*sym).unwrap_or_default()
            }
            _ => {
                let name = self.mangle(t);
                self.define(t, &name);
                name
            }
        }
    }

    /// A struct an imported C header declares, as C names it: `struct Thing`, or `Vector2`
    /// where a typedef names a struct with no name of its own (spec §15.2). The header
    /// defines it, so the C output never does: one of its own, laid out the same, would be
    /// another type to C. `None` for anything else, a C++ class included.
    pub fn foreign_c_name(&self, sym: SymbolId) -> Option<String> {
        let symbol = self.res.symbol(sym);
        let foreign = self.ws.module(symbol.module).foreign.as_ref()?;
        let cpp = self.res.cpp_path(sym)?;
        let name = cpp.strip_prefix("::")?;
        if name.contains("::") || name.contains('(') || name.contains('<') {
            return None;
        }
        let decl = foreign.header.decls.iter().find(|d| d.cpp == cpp)?;
        let dz_cppimport::DeclKind::Struct { is_union, methods, .. } = &decl.kind else {
            return None;
        };
        if !methods.is_empty() {
            return None;
        }
        if foreign.header.typedef_named.iter().any(|n| n == name) {
            Some(name.to_owned())
        } else {
            Some(format!("{} {name}", if *is_union { "union" } else { "struct" }))
        }
    }

    /// The C type of what a pointer points at: a struct only needs to be declared for that,
    /// which lets two structs point at each other.
    fn c_ty_behind_pointer(&mut self, t: &Ty) -> String {
        match t {
            Ty::Named { sym, .. } if self.foreign_c_name(*sym).is_some() => {
                self.foreign_c_name(*sym).unwrap_or_default()
            }
            Ty::Named { sym, .. } if !self.is_enum(*sym) => {
                let name = self.mangle(t);
                if !self.types.declared.contains(&name) && !self.types.defined.contains_key(&name) {
                    self.types.declared.insert(name.clone());
                    let _ = writeln!(self.types.forward, "typedef struct {name} {name};");
                    self.types.pending.push(t.clone());
                }
                name
            }
            _ => self.c_ty(t),
        }
    }

    /// Writes the definition of `t`, named `name`, after the definitions of everything it
    /// holds by value. A type is defined once, the first time anything needs it.
    fn define(&mut self, t: &Ty, name: &str) {
        if self.types.defined.contains_key(name) {
            return;
        }
        // Defined as soon as it is begun, so a type that refers to itself through a
        // pointer does not recurse.
        self.types.defined.insert(name.to_owned(), t.clone());
        if !self.types.declared.contains(name) {
            self.types.declared.insert(name.to_owned());
            if !matches!(t, Ty::Fn { .. })
                && !matches!(t, Ty::Named { sym, .. } if self.is_enum(*sym))
            {
                let _ = writeln!(self.types.forward, "typedef struct {name} {name};");
            }
        }
        let mut def = String::new();
        match t {
            Ty::Optional(inner) => {
                let v = self.c_ty(inner);
                let _ = writeln!(def, "struct {name} {{ bool has; {v} value; }};");
                // `none`: only the flag is written. A compound literal would zero the payload
                // too, which nothing reads: drop, copy and every test look at `has` first.
                // `return none` from a ray tracer's `intersect` wrote 48 bytes of zeros for
                // every shape a ray missed, as the C++ output's did before T-0222.
                let _ = writeln!(
                    def,
                    "static inline {name} dz_none__{name}(void) {{ {name} o; o.has = false; return o; }}"
                );
            }
            Ty::Fallible(inner) => {
                if matches!(**inner, Ty::Void) {
                    let _ = writeln!(def, "struct {name} {{ dz_Error error; bool ok; }};");
                } else {
                    let v = self.c_ty(inner);
                    let _ =
                        writeln!(def, "struct {name} {{ {v} value; dz_Error error; bool ok; }};");
                }
            }
            Ty::Array { len, elem } => {
                let e = self.c_ty(elem);
                let _ = writeln!(def, "struct {name} {{ {e} v[{}]; }};", (*len).max(1));
            }
            Ty::Slice { elem, .. } | Ty::ConstSlice(elem) => {
                let e = self.c_ty_behind_pointer(elem);
                let _ = writeln!(def, "struct {name} {{ {e}* ptr; size_t len; }};");
            }
            Ty::Tuple(ts) => {
                let mut fields = String::new();
                for (i, t) in ts.iter().enumerate() {
                    let c = self.c_ty(t);
                    let _ = write!(fields, " {c} v{i};");
                }
                if ts.is_empty() {
                    fields.push_str(" char unused;");
                }
                let _ = writeln!(def, "struct {name} {{{fields} }};");
            }
            Ty::Range(inner) => {
                let v = self.c_ty(inner);
                let _ = writeln!(def, "struct {name} {{ {v} start; {v} end; bool inclusive; }};");
            }
            Ty::Fn { params, ret, .. } => {
                let r = self.c_ty(ret);
                let mut ps: Vec<String> = params.iter().map(|p| self.c_ty(p)).collect();
                // A function value passes where its result goes, as a call by name does
                // (spec §14.6).
                if self.passes_result(ret) {
                    let a = self.allocator_ptr();
                    ps.push(self.c_ty(&a));
                }
                let ps = if ps.is_empty() { "void".to_owned() } else { ps.join(", ") };
                let _ = writeln!(def, "typedef {r} (*{name})({ps});");
            }
            Ty::Named { sym, args } => self.define_named(*sym, args, name, &mut def),
            // A union variant's payload, which a `case` binding holds (spec §7.5): a struct
            // of its own, which the union holds one of per variant.
            Ty::Variant(sym, i, args) => {
                let tys = match self.table.get(*sym) {
                    Some(ItemSig::Union { variants, .. }) => variants.get(*i).cloned().map(|v| {
                        let tys = self.table.payload_types(*sym, args, &v);
                        (v, tys)
                    }),
                    _ => None,
                };
                let mut fields = String::new();
                if let Some((v, tys)) = tys {
                    for (f, t) in v.fields.iter().zip(&tys) {
                        let c = self.c_ty(t);
                        let _ = write!(fields, " {c} {};", field_name(&f.name));
                    }
                }
                if fields.is_empty() {
                    fields.push_str(" char unused;");
                }
                let _ = writeln!(def, "struct {name} {{{fields} }};");
            }
            other => {
                self.unsupported(format!("the type {other:?}"));
                let _ = writeln!(def, "struct {name} {{ char unused; }};");
            }
        }
        self.types.definitions.push_str(&def);
    }

    pub fn is_enum(&self, sym: dz_resolve::SymbolId) -> bool {
        matches!(self.table.get(sym), Some(ItemSig::Enum { .. }))
    }

    fn define_named(
        &mut self,
        sym: dz_resolve::SymbolId,
        args: &[Ty],
        name: &str,
        def: &mut String,
    ) {
        match self.table.get(sym) {
            Some(ItemSig::Struct(s)) => {
                let fields = self.table.field_types(sym, args, &s.fields);
                let names: Vec<String> = s.fields.iter().map(|f| field_name(&f.name)).collect();
                let mut body = String::new();
                // An allocator's table, where a one-word `^Allocator` finds it (D-0103).
                if self.is_thin_impl(sym) {
                    body.push_str(
                        "    const void* dz_vt;
",
                    );
                }
                // A polymorphic struct's table, at the same place in every struct of its
                // chain (`poly.rs`).
                let vt_at = self.table_field_at(sym);
                let arenas = self.arena_fields(sym);
                let slot_ty = self.owner_arena_ptr().map(|p| self.c_ty(&p));
                for (i, (f, t)) in names.iter().zip(&fields).enumerate() {
                    if vt_at == Some(i) {
                        body.push_str("    const void* dz_vt;\n");
                    }
                    // The arena kept for a field emptied only all at once (T-0120).
                    if let (true, Some(a)) = (arenas.iter().any(|(k, _)| *k == i), &slot_ty) {
                        let _ = writeln!(body, "    {a} {};", crate::arena_slot(f));
                    }
                    let c = self.c_ty(t);
                    let _ = writeln!(body, "    {c} {f};");
                }
                if vt_at.is_some_and(|i| i >= fields.len()) {
                    body.push_str("    const void* dz_vt;\n");
                }
                if fields.is_empty() {
                    body.push_str("    char unused;\n");
                }
                let _ = write!(def, "struct {name} {{\n{body}}};\n");
            }
            Some(ItemSig::Enum { backing, .. }) => {
                let _ = writeln!(def, "typedef {} {name};", int_name(*backing));
            }
            Some(ItemSig::Union { variants, .. }) => {
                let variants = variants.clone();
                let mut body = String::from("    uint32_t tag;\n    union {\n");
                for (i, v) in variants.iter().enumerate() {
                    if self.table.payload_types(sym, args, v).is_empty() {
                        continue;
                    }
                    // A bare variant holds the struct it names, which its `case` binds
                    // (spec §7.5, 18.45).
                    let vc = match v.carries {
                        Some(c) => self.c_ty(&Ty::plain(c)),
                        None => self.c_ty(&Ty::Variant(sym, i, args.to_vec())),
                    };
                    let _ = writeln!(body, "        {vc} v{i};");
                }
                body.push_str("        char unused;\n    } u;\n");
                let _ = write!(def, "struct {name} {{\n{body}}};\n");
            }
            _ => {
                let kind = self.res.symbol(sym).kind;
                if kind == SymbolKind::Trait {
                    self.unsupported("trait objects".into());
                } else {
                    self.unsupported(format!("the type {}", self.res.symbol(sym).name));
                }
                let _ = writeln!(def, "struct {name} {{ char unused; }};");
            }
        }
    }

    /// Every type named only through a pointer, defined now so that its fields can be read.
    pub fn define_pending(&mut self) {
        while let Some(t) = self.types.pending.pop() {
            let name = self.mangle(&t);
            self.define(&t, &name);
        }
    }
}

#[derive(Default)]
pub struct Types {
    /// `typedef struct X X;` for each struct, so any order of definitions can point at any.
    pub forward: String,
    pub definitions: String,
    /// Definitions that hold only pointers, written after every other: trait tables.
    pub late: String,
    pub declared: std::collections::HashSet<String>,
    pub defined: HashMap<String, Ty>,
    pub pending: Vec<Ty>,
}

pub fn field_name(name: &str) -> String {
    sanitize(name)
}

/// A Dazzle name as a C identifier: letters, digits and `_`, never a C keyword.
pub fn sanitize(name: &str) -> String {
    let mut s: String =
        name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if s.is_empty() || s.starts_with(|c: char| c.is_ascii_digit()) {
        s.insert(0, '_');
    }
    if C_KEYWORDS.contains(&s.as_str()) {
        s.push('_');
    }
    s
}

const C_KEYWORDS: &[&str] = &[
    "auto", "break", "case", "char", "const", "continue", "default", "do", "double", "else",
    "enum", "extern", "float", "for", "goto", "if", "inline", "int", "long", "register",
    "restrict", "return", "short", "signed", "sizeof", "static", "struct", "switch", "typedef",
    "union", "unsigned", "void", "volatile", "while", "bool", "true", "false", "main", "errno",
    "stdin", "stdout", "stderr", "assert", "NULL", "abs", "exit", "free", "malloc", "printf",
];
