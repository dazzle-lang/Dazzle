//! Dazzle types as C types (T-0338): one C struct per optional, slice, tuple, array, range
//! and result type the program uses, where `dz_cpp` instantiated the runtime's templates,
//! written before anything that holds one by value.

use crate::ir::{Expr, Stmt};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use dz_check::ItemSig;
use dz_hir::ty::{FloatTy, IntTy, Ty};
use dz_resolve::{SymbolId, SymbolKind};

use crate::fast::{FastMap, FastSet};
use crate::{names, Gen};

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

/// The largest value of an integer type, as `<stdint.h>` spells it.
pub fn int_max(i: IntTy) -> &'static str {
    match i {
        IntTy::I8 => "INT8_MAX",
        IntTy::I16 => "INT16_MAX",
        IntTy::I32 => "INT32_MAX",
        IntTy::I64 => "INT64_MAX",
        IntTy::U8 => "UINT8_MAX",
        IntTy::U16 => "UINT16_MAX",
        IntTy::U32 => "UINT32_MAX",
        IntTy::U64 => "UINT64_MAX",
        IntTy::Isize => "INTPTR_MAX",
        IntTy::Usize => "SIZE_MAX",
    }
}

/// Whether an optional holding `inner` is `inner`'s own bits, with null for `none`: a
/// function's pointer is never null, so `fn(…)?` is a C function pointer, as a C header's
/// is, and a struct field or a parameter C declares one of is the same type (spec §15.2,
/// T-0381). A `view fn` carries its captures beside its code, and is an optional as any.
fn fn_niche(inner: &Ty) -> bool {
    matches!(inner, Ty::Fn { view: false, .. })
}

/// Whether `t` is a slice or a text, which C holds as a pointer and a length.
pub fn is_view(t: &Ty) -> bool {
    matches!(t, Ty::Slice { .. } | Ty::ConstSlice(_) | Ty::Str | Ty::ConstStr)
}

/// Whether `t` is a `&` of a slice or a text, which C holds as the view itself: nothing can be
/// written through it, so where the view is kept does not matter. A `&mut` of one is a pointer
/// to the place that keeps it, as any `&mut T` is: `names[0] = "b"` writes there (T-0815).
pub fn lends_view(t: &Ty) -> bool {
    match t {
        Ty::Ref { mutable: false, inner } => is_view(inner) || lends_view(inner),
        _ => false,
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
        self.mangled(t, false)
    }

    /// `t` in a function's name. Types that are one type to C, `&[]i32` and `&mut []i32`,
    /// may each implement a trait, or instantiate a function, so there they are two (T-0790).
    pub fn mangle_exact(&self, t: &Ty) -> String {
        self.mangled(t, true)
    }

    fn mangled(&self, t: &Ty, exact: bool) -> String {
        match t {
            Ty::Void => "void".into(),
            Ty::Never => "never".into(),
            Ty::Bool => "bool".into(),
            Ty::Char => "char".into(),
            Ty::Int(i) => i.name().into(),
            Ty::Float(f) => f.name().into(),
            Ty::ConstStr if exact => "kstr".into(),
            Ty::Str | Ty::ConstStr => "str".into(),
            Ty::ConstCStr if exact => "kcstr".into(),
            Ty::RawCStr if exact => "rcstr".into(),
            Ty::CStr | Ty::ConstCStr | Ty::RawCStr => "cstr".into(),
            // `^T` and `^mut T` apart: C spells the first `T const*` (`c_ty`).
            Ty::Ptr { inner, mutable: false } | Ty::OwnPtr { inner, mutable: false } => {
                format!("pc_{}", self.mangled(inner, exact))
            }
            Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => {
                format!("p_{}", self.mangled(inner, exact))
            }
            // `&T` and `&mut T` apart: a trait may be implemented for each, differently.
            Ty::Ref { inner, mutable: true } => format!("rm_{}", self.mangled(inner, exact)),
            Ty::Ref { inner, .. } => format!("r_{}", self.mangled(inner, exact)),
            // C's own text may be null, so an optional of one, which only a generic makes, has a
            // word of its own for `none`, and one of a `&cstr` has not (T-1529).
            Ty::Optional(inner) if **inner == Ty::RawCStr => "opt_rcstr".into(),
            Ty::Optional(inner) => format!("opt_{}", self.mangled(inner, exact)),
            Ty::Fallible(inner) => format!("res_{}", self.mangled(inner, exact)),
            Ty::Array { len, elem } => format!("arr{len}_{}", self.mangled(elem, exact)),
            Ty::Slice { elem, mutable: true } if exact => {
                format!("slm_{}", self.mangled(elem, exact))
            }
            Ty::ConstSlice(elem) if exact => format!("ksl_{}", self.mangled(elem, exact)),
            Ty::Slice { elem, .. } | Ty::ConstSlice(elem) => {
                format!("sl_{}", self.mangled(elem, exact))
            }
            Ty::Tuple(ts) => {
                let parts: Vec<String> = ts.iter().map(|t| self.mangled(t, exact)).collect();
                format!("tup{}_{}", ts.len(), parts.join("_"))
            }
            Ty::Range(inner) => format!("range_{}", self.mangled(inner, exact)),
            Ty::Fn { params, ret, view, .. } => {
                let parts: Vec<String> = params.iter().map(|t| self.mangled(t, exact)).collect();
                let kind = if *view { "vfn" } else { "fn" };
                format!("{kind}{}_{}_{}", params.len(), parts.join("_"), self.mangled(ret, exact))
            }
            Ty::Named { sym, args } => {
                if let Some(m) = self.wrapped_mangle(*sym) {
                    return m;
                }
                let s = self.res.symbol(*sym);
                // A header's module is named as its library, which a Dazzle module may be
                // too: raylib's binding is `raylib`, and its `Matrix` met raylib's in every
                // type C builds from one, `[2]Matrix` among them (T-0706).
                let module = self.module_c(s.module);
                let base = if self.ws.module(s.module).foreign.is_some() {
                    format!("c__{module}_{}", names::type_part(&s.name))
                } else {
                    format!("{module}_{}", names::type_part(&s.name))
                };
                if args.is_empty() {
                    base
                } else {
                    let parts: Vec<String> = args.iter().map(|t| self.mangled(t, exact)).collect();
                    format!("{base}_{}_{}", args.len(), parts.join("_"))
                }
            }
            Ty::Builtin(b) => format!("builtin_{b:?}"),
            Ty::Variant(sym, i, args) => {
                format!(
                    "{}_v{i}",
                    self.mangled(&Ty::Named { sym: *sym, args: args.clone() }, exact)
                )
            }
            other => format!("unsupported_{}", names::item(&format!("{other:?}"))),
        }
    }

    /// Whether `t` is a reference to a reference, which C holds as the reference itself.
    /// There is none in a program (spec §5.2): `&r` on a reference is the reference. A
    /// generic body's `&T` given a `&Unit` makes one, and its value, `&m_slice[i]` say, is
    /// the element itself (T-0449). Not a `&mut` one, which would write the referent where
    /// `xs[i] = r` on a `List<&Unit>` means the slot: that stays a C error, not a wrong
    /// write. Nor one to a trait object, which C holds by value, so `&` of one is its address.
    /// Whether an optional holding `inner` is `inner`'s own bits, with null for `none`: a
    /// function pointer (`fn_niche`), or a reference C holds as one pointer, which is never
    /// null, so `(&T)?` is a `T*` (spec §9.3, D-0138, T-0573), and `(&cstr)?` C's own
    /// `const char *` that may be `NULL` (T-0712). Not `&str` or `&[]T`, which C holds as
    /// the view itself, nor a trait object, which is two words.
    pub fn niche(&self, inner: &Ty) -> bool {
        if fn_niche(inner) || matches!(inner, Ty::CStr | Ty::ConstCStr) {
            return true;
        }
        let mut t = inner;
        while self.ref_to_ref(t) {
            let Ty::Ref { inner, .. } = t else { break };
            t = inner;
        }
        matches!(t, Ty::Ref { .. }) && self.trait_object(t).is_none() && !lends_view(t)
    }

    pub fn ref_to_ref(&self, t: &Ty) -> bool {
        matches!(t, Ty::Ref { mutable: false, inner }
            if matches!(**inner, Ty::Ref { .. }) && self.trait_object(inner).is_none())
    }

    /// The C type of a value of `t`, defining it first if it is one of the program's own.
    pub fn c_ty(&mut self, t: &Ty) -> String {
        let c = self.c_ty_of(t);
        if self.table.holds_const(t) && !self.const_stores.contains_key(&c) {
            let name = format!("dz_put__{}", self.mangle(t));
            self.const_stores.insert(c.clone(), name);
        }
        c
    }

    /// `value`, of the C type `c`, stored in `place`. C assigns no value with a `const` member,
    /// a header's `struct Fixed { const int k; int m; }` or anything that holds one, so its
    /// bytes are copied (spec §15.2, T-1190).
    pub fn put(&mut self, c: &str, place: Expr, value: Expr) -> Stmt {
        match self.const_store(c) {
            Some(f) => Stmt::Expr(Expr::call(f, vec![place.addr(), value])),
            None => Stmt::Assign { place, op: "=", value },
        }
    }

    /// `put`, as text, with no `;`.
    pub fn put_text(&mut self, c: &str, place: &str, value: &str) -> String {
        match self.const_store(c) {
            Some(f) => format!("{f}(&{place}, {value})"),
            None => format!("{place} = {value}"),
        }
    }

    /// `put_text` of a value of type `t`, for the functions written as text: the defaults and
    /// the copies.
    pub fn store_text(&mut self, t: &Ty, place: &str, value: &str) -> String {
        let c = self.c_ty(t);
        self.put_text(&c, place, value)
    }

    /// The function that stores a value of the C type `c`, where `=` does not.
    pub fn const_store(&mut self, c: &str) -> Option<String> {
        let name = self.const_stores.get(c)?.clone();
        if self.helpers.insert(name.clone()) {
            let _ = writeln!(self.helper_protos, "static void {name}({c}* to, {c} v);");
            let _ = write!(
                self.helper_defs,
                "static void {name}({c}* to, {c} v) {{\n    memcpy((void*)to, &v, sizeof v);\n}}\n\n"
            );
        }
        Some(name)
    }

    fn c_ty_of(&mut self, t: &Ty) -> String {
        match t {
            Ty::Void | Ty::Never => "void".into(),
            Ty::Bool => "bool".into(),
            Ty::Char => "uint32_t".into(),
            Ty::Int(i) => int_name(*i).into(),
            Ty::Float(FloatTy::F32) => "float".into(),
            Ty::Float(FloatTy::F64) => "double".into(),
            Ty::Str | Ty::ConstStr => "dz_str".into(),
            Ty::CStr | Ty::ConstCStr | Ty::RawCStr => "const char*".into(),
            // One C type for every signature, so a function taking one is one function
            // (spec §7.8); the call casts its code pointer to the signature.
            Ty::Fn { view: true, .. } => "dz_view_fn".into(),
            Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } | Ty::Ref { inner, .. } => {
                if let Some(trait_sym) = self.trait_object(t) {
                    let name = self.dyn_type(trait_sym);
                    self.types.held(&name);
                    return name;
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
                    // A `&` of a slice or a text is that view itself.
                    _ if lends_view(t) => self.c_ty(inner),
                    _ if self.ref_to_ref(t) => self.c_ty(inner),
                    Ty::Void => format!("void{star}"),
                    _ => {
                        let inner_c = self.c_ty_behind_pointer(inner);
                        format!("{inner_c}{star}")
                    }
                }
            }
            Ty::Builtin(b) => match format!("{b:?}").as_str() {
                // Its constant's address (`dz_loc`, T-0625).
                "SourceLocation" => "dz_loc".into(),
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
                self.types.held(&name);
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
        c_struct_name(&foreign.header, self.res.cpp_path(sym)?)
    }

    /// An enum an imported C header declares, as C names it: `enum Mode`, or `SDL_BlendMode`
    /// where a typedef names an enum with no name of its own. The C output's own name for it
    /// is a typedef of this one, not of the integer it is held in: MSVC holds every C enum
    /// in an `int`, and a pointer to SDL's `SDL_BlendMode` then is not a pointer to the
    /// `uint32_t` libclang reports for it elsewhere, so `SDL_GetRenderDrawBlendMode(r,
    /// &mode)` failed `/WX` (T-0745). `None` for a C++ header's, which the C output does not
    /// include.
    fn foreign_enum_c_name(&self, sym: SymbolId) -> Option<String> {
        let symbol = self.res.symbol(sym);
        let foreign = self.ws.module(symbol.module).foreign.as_ref()?;
        if foreign.header.cpp {
            return None;
        }
        let cpp = self.res.cpp_path(sym)?;
        let name = cpp.strip_prefix("::")?;
        if name.contains("::") || name.contains('(') || name.contains('<') {
            return None;
        }
        let decl = foreign.header.decls.iter().find(|d| d.cpp == cpp && d.kind.is_type())?;
        if !matches!(decl.kind, dz_cppimport::DeclKind::Enum { .. }) {
            return None;
        }
        if foreign.header.typedef_named.iter().any(|n| n == name) {
            Some(name.to_owned())
        } else {
            Some(format!("enum {name}"))
        }
    }

    /// The C type of what a pointer points at: a struct only needs to be declared for that,
    /// which lets two structs point at each other, and a struct hold a list of its own optional.
    fn c_ty_behind_pointer(&mut self, t: &Ty) -> String {
        match t {
            Ty::Named { sym, .. } if self.foreign_c_name(*sym).is_some() => {
                self.foreign_c_name(*sym).unwrap_or_default()
            }
            _ if self.is_a_c_struct(t) => {
                let name = self.mangle(t);
                if !self.types.declared.contains(&name) && !self.types.defined.contains_key(&name) {
                    self.types.declared.insert(name.clone());
                    self.types.entry(&name).forward =
                        Some(format!("typedef struct {name} {name};"));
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
                && !matches!(t, Ty::Optional(inner) if self.niche(inner))
                && !matches!(t, Ty::Named { sym, .. } if self.is_enum(*sym))
            {
                self.types.entry(name).forward = Some(format!("typedef struct {name} {name};"));
            }
        }
        // What the definition holds by value, as `c_ty` names it, is defined before it.
        self.types.holding.push(Vec::new());
        let mut def = String::new();
        match t {
            Ty::Optional(inner) if self.niche(inner) => {
                let v = self.c_ty(inner);
                let _ = writeln!(def, "typedef {v} {name};");
                let _ = writeln!(
                    def,
                    "static inline DZ_UNUSED {name} dz_none__{name}(void) {{ return NULL; }}"
                );
            }
            Ty::Optional(inner) => {
                let v = self.c_ty(inner);
                let has = self.flag_type(inner);
                let _ = writeln!(def, "struct {name} {{ {has} has; {v} value; }};");
                // `none`: only the flag is written. A compound literal would zero the payload
                // too, which nothing reads: drop, copy and every test look at `has` first.
                // `return none` from a ray tracer's `intersect` wrote 48 bytes of zeros for
                // every shape a ray missed, as the C++ output's did before T-0222.
                // It goes with the type into every file that names it, used or not.
                let _ = writeln!(
                    def,
                    "static inline DZ_UNUSED {name} dz_none__{name}(void) {{ {name} o; o.has = false; return o; }}"
                );
            }
            Ty::Fallible(inner) => {
                let err = self.error_c();
                if matches!(**inner, Ty::Void) {
                    let _ = writeln!(def, "struct {name} {{ {err} error; bool ok; }};");
                } else {
                    let v = self.c_ty(inner);
                    let _ = writeln!(def, "struct {name} {{ {v} value; {err} error; bool ok; }};");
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
                        let _ = write!(fields, " {c} {};", field_name(f));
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
        let held = self.types.holding.pop().unwrap_or_default();
        // A function pointer's parameters and result need only be declared, and a struct may
        // hold a pointer to a function taking itself; so may a reference's referent.
        let declares_only =
            matches!(t, Ty::Fn { .. }) || matches!(t, Ty::Optional(inner) if self.niche(inner));
        let entry = self.types.entry(name);
        entry.def = def;
        entry.holds = held;
        entry.declares_only = declares_only;
    }

    /// Whether C holds a `t` as a struct of its own, which can be declared before it is defined.
    fn is_a_c_struct(&self, t: &Ty) -> bool {
        match t {
            Ty::Named { sym, .. } => !self.is_enum(*sym),
            Ty::Optional(inner) => !self.niche(inner),
            Ty::Tuple(_) | Ty::Array { .. } | Ty::Fallible(_) | Ty::Range(_) => true,
            _ => false,
        }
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
        if self.define_mirror(sym, args, name, def) {
            return;
        }
        match self.table.get(sym) {
            Some(ItemSig::Struct(s)) => {
                let fields = self.table.field_types(sym, args, &s.fields);
                let names: Vec<String> = s.fields.iter().map(field_name).collect();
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
                let c = self.foreign_enum_c_name(sym).unwrap_or_else(|| int_name(*backing).into());
                let _ = writeln!(def, "typedef {c} {name};");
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

/// One C type the program uses, by its C name.
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct TypeDef {
    /// `typedef struct X X;`, so that anything can point at it before it is defined.
    pub forward: Option<String>,
    pub def: String,
    /// The types it holds by value, which are defined before it.
    pub holds: Vec<String>,
    /// Holds only pointers, and is defined after every other: a trait's table.
    pub late: bool,
    /// Needs only a declaration of what it names, where there is one: a function pointer.
    pub declares_only: bool,
}

/// The program's C types. Each file defines the ones it names (`section`), so that what one
/// module's file says does not depend on the types another module uses (T-0348).
#[derive(Default)]
pub struct Types {
    pub defs: HashMap<String, TypeDef>,
    /// What each definition being written holds by value so far, innermost last.
    pub holding: Vec<Vec<String>>,
    pub declared: std::collections::HashSet<String>,
    pub defined: HashMap<String, Ty>,
    pub pending: Vec<Ty>,
}

impl Types {
    pub fn entry(&mut self, name: &str) -> &mut TypeDef {
        self.defs.entry(name.to_owned()).or_default()
    }

    /// Notes that the definition being written holds a `name` by value.
    pub fn held(&mut self, name: &str) {
        if let Some(top) = self.holding.last_mut() {
            top.push(name.to_owned());
        }
    }
}

/// The types each of `defs`' definitions names, found once for every file that needs them,
/// with the definition itself: each file's section asks for both by name, by hash.
pub struct TypeDeps<'a>(FastMap<&'a str, (&'a TypeDef, Vec<&'a str>)>);

impl<'a> TypeDeps<'a> {
    pub fn of(defs: &'a BTreeMap<String, TypeDef>) -> TypeDeps<'a> {
        let names: FastSet<&str> = defs.keys().map(String::as_str).collect();
        TypeDeps(
            defs.iter()
                .map(|(k, d)| {
                    let mut named: Vec<&str> = crate::idents(&d.def)
                        .chain(d.forward.iter().flat_map(|f| crate::idents(f)))
                        .filter_map(|w| names.get(w).copied())
                        .collect();
                    named.sort_unstable();
                    named.dedup();
                    (k.as_str(), (d, named))
                })
                .collect(),
        )
    }

    /// `name` as the types' own key, which outlives any text it was found in.
    pub fn key(&self, name: &str) -> Option<&'a str> {
        self.0.get_key_value(written_with(name)).map(|(k, _)| *k)
    }
}

/// The type whose definition `name` is written with: itself, but for `dz_none__X`, which is
/// written with `X`'s. Text that names it needs `X`, and a `none` handed straight to a C function
/// pointer parameter names its type nowhere else (T-0702). Whoever looks a word up among the
/// types asks this: a file's types ([`section`]), and what of the last build's is kept (T-1556).
pub fn written_with(name: &str) -> &str {
    name.strip_prefix("dz_none__").unwrap_or(name)
}

/// The type definitions a file needs, of those `deps` holds: every type of `roots`, which the
/// file names, and every type their definitions name, the forward declarations first, then
/// each definition after what it holds by value, in an order fixed by their names, then the
/// trait tables.
pub fn section<'a>(deps: &TypeDeps<'a>, roots: impl IntoIterator<Item = &'a str>) -> String {
    let mut needed: FastSet<&str> = FastSet::default();
    let mut todo: Vec<&str> = roots.into_iter().collect();
    while let Some(n) = todo.pop() {
        if let Some((k, (_, named))) = deps.0.get_key_value(n) {
            if needed.insert(k) {
                todo.extend(named.iter().copied().filter(|w| !needed.contains(w)));
            }
        }
    }
    let mut order: Vec<&str> = needed.iter().copied().collect();
    order.sort_unstable();
    let def = |n: &str| deps.0[n].0;
    let mut out = String::new();
    for n in &order {
        if let Some(f) = &def(n).forward {
            out.push_str(f);
            out.push('\n');
        }
    }
    fn visit<'a>(
        deps: &TypeDeps<'a>,
        n: &'a str,
        needed: &FastSet<&'a str>,
        state: &mut FastMap<&'a str, bool>,
        out: &mut String,
    ) {
        if state.contains_key(n) {
            return;
        }
        state.insert(n, false);
        let Some((key, (d, _))) = deps.0.get_key_value(n) else { return };
        let mut holds: Vec<&str> = d.holds.iter().map(String::as_str).collect();
        holds.sort_unstable();
        for h in holds {
            let declared = deps.0.get(h).is_some_and(|(x, _)| x.forward.is_some());
            if needed.contains(h) && !(d.declares_only && declared) {
                if let Some((hk, _)) = deps.0.get_key_value(h) {
                    visit(deps, hk, needed, state, out);
                }
            }
        }
        if !d.late {
            out.push_str(&d.def);
        }
        state.insert(key, true);
    }
    let mut state: FastMap<&str, bool> = FastMap::default();
    for n in &order {
        visit(deps, n, &needed, &mut state, &mut out);
    }
    for n in &order {
        let d = def(n);
        if d.late {
            out.push_str(&d.def);
        }
    }
    out
}

/// Hashes `t` as far as a function's name (`Gen::mangle_exact`) tells types apart: not by
/// what a function type kills, say.
pub fn hash_as_named(t: &Ty, h: &mut impl std::hash::Hasher) {
    let mut all = |tag: u8, ts: &[&Ty]| {
        h.write_u8(tag);
        h.write_usize(ts.len());
        ts.iter().for_each(|t| hash_as_named(t, h));
    };
    match t {
        Ty::Ptr { inner, mutable } | Ty::OwnPtr { inner, mutable } => {
            all(2 + u8::from(*mutable), &[inner]);
        }
        Ty::Ref { inner, mutable } => all(4 + u8::from(*mutable), &[inner]),
        Ty::Optional(t) => all(6, &[t]),
        Ty::Fallible(t) => all(7, &[t]),
        Ty::Slice { elem, mutable } => all(u8::from(*mutable), &[elem]),
        Ty::ConstSlice(elem) => all(8, &[elem]),
        Ty::Range(t) => all(9, &[t]),
        Ty::Tuple(ts) => all(10, &ts.iter().collect::<Vec<_>>()),
        Ty::Fn { params, ret, view, .. } => {
            all(11 + u8::from(*view), &params.iter().chain([&**ret]).collect::<Vec<_>>());
        }
        Ty::Array { len, elem } => {
            all(13, &[elem]);
            h.write_u64(*len);
        }
        Ty::Named { sym, args } => {
            all(14, &args.iter().collect::<Vec<_>>());
            h.write_u32(sym.0);
        }
        Ty::Variant(sym, i, args) => {
            all(15, &args.iter().collect::<Vec<_>>());
            h.write_u32(sym.0);
            h.write_usize(*i);
        }
        Ty::Int(i) => h.write(i.name().as_bytes()),
        Ty::Float(f) => h.write(f.name().as_bytes()),
        other => {
            use std::hash::Hash as _;
            std::mem::discriminant(other).hash(h);
            if let Ty::Builtin(b) = other {
                std::mem::discriminant(b).hash(h);
            }
        }
    }
}

/// A field as C calls it: a C library's own name for its struct's, else [`names::field`].
pub fn field_name(f: &dz_check::FieldSig) -> String {
    if f.foreign {
        names::foreign_field(f.header_name())
    } else {
        names::field(&f.name)
    }
}

/// What C calls the struct or union `cpp` of `header`, a C one's: `struct Thing`, or `Vector2`
/// where a typedef names one with no name of its own. One that has none, a field's `struct { …
/// } playback;`, is the type of the field: C has no other word for it, and a struct of the
/// output's own, laid out the same, is another type.
pub(crate) fn c_struct_name(header: &dz_cppimport::Header, cpp: &str) -> Option<String> {
    if let Some(field) = cpp.strip_prefix("decltype(").and_then(|c| c.strip_suffix(')')) {
        if header.cpp {
            return None;
        }
        let (owner, field) = field.rsplit_once("::")?;
        let owner = c_struct_name(header, owner)?;
        // A field of one of these is reached from the struct with a name.
        return Some(match owner.strip_suffix(')') {
            Some(outer) => format!("{outer}.{field})"),
            None => format!("__typeof__((({owner}*)0)->{field})"),
        });
    }
    let name = cpp.strip_prefix("::")?;
    if name.contains("::") || name.contains('(') || name.contains('<') {
        return None;
    }
    let decl = header.decls.iter().find(|d| d.cpp == cpp && d.kind.is_type())?;
    let dz_cppimport::DeclKind::Struct { is_union, methods, opaque, .. } = &decl.kind else {
        return None;
    };
    // A C++ header is not C's to include: what it defines is laid out by the C output
    // itself (`wrap.rs`), and only a handle keeps the tag C knows it by.
    if !methods.is_empty() || (header.cpp && !*opaque) {
        return None;
    }
    // What a `va_list` parameter decays to on x86-64, `^mut __va_list_tag`: GCC's record
    // is built in and has no tag at file scope, so `struct __va_list_tag` there declares
    // another, and a warning says so. The type is named through `va_list`, which the
    // header saying it has included <stdarg.h> for. (MSVC's `va_list` is a `char*`.)
    if name == "__va_list_tag" {
        return Some("__typeof__((*(va_list*)0)[0])".to_owned());
    }
    if header.typedef_named.iter().any(|n| n == name) {
        Some(name.to_owned())
    } else {
        Some(format!("{} {name}", if *is_union { "union" } else { "struct" }))
    }
}
