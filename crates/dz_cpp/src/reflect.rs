//! Reflection's type table (spec §13).
//!
//! Every emitter interns the types the program reflects on as it meets them — `typeof`
//! names one — and the table is written last, into
//! `dz_typeinfo.cpp`, once the closure over fields and element types is known. Ids are
//! handed out in the order types are met, so an id written into one module's C++ stays
//! right however many types are added after it.
//!
//! The table is filled in the first time it is read, by the constructor of a function-local
//! static: the generated structs have constructors, so it cannot be a constant aggregate,
//! and a global constructor would break §16.4. Offsets come from `offsetof`, so the C++
//! compiler is the one that knows the layout.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write;

use dz_check::{ItemSig, TypeTable};
use dz_hir::ty::{FloatTy, IntTy, Ty};
use dz_resolve::{SymbolId, SymbolKind};

use super::{namespace_close, namespace_open, quote_cpp, sanitize, Emitter};

/// The types reflected on so far, by id.
#[derive(Default)]
pub(crate) struct Reflection {
    /// Each entry's type, and whether it is a generic itself rather than a type: its name
    /// with no arguments, `typeof<List>()` (spec §13.1).
    types: Vec<(Ty, bool)>,
    /// Each type's C++ spelling, which names it uniquely, to its id; a generic, which has
    /// none, by its symbol. Ids count from one: zero is a `Type` nothing gave a type to.
    ids: HashMap<String, u32>,
    /// User code names `Type`, so the table's lookup must exist even if empty: a `Type`
    /// nothing gave a type to still links, and panics when asked.
    needed: bool,
}

impl Reflection {
    pub(crate) fn is_needed(&self) -> bool {
        self.needed || !self.types.is_empty()
    }

    /// How much has asked for the table so far, to tell which module asked (T-0197).
    pub(crate) fn size(&self) -> (bool, usize) {
        (self.needed, self.types.len())
    }

    fn intern(&mut self, key: String, ty: Ty, open: bool) -> u32 {
        self.needed = true;
        if let Some(id) = self.ids.get(&key) {
            return *id;
        }
        self.types.push((ty, open));
        let id = self.types.len() as u32;
        self.ids.insert(key, id);
        id
    }
}

impl<'a> Emitter<'a> {
    /// The id of `ty` in the type table, adding it when it is new.
    pub(crate) fn reflect_id(&mut self, ty: &Ty) -> u32 {
        let key = self.table_spelling(ty);
        self.reflect.borrow_mut().intern(key, ty.clone(), false)
    }

    /// The id of the generic `sym` itself.
    fn reflect_generic_id(&mut self, sym: SymbolId) -> u32 {
        let key = format!("generic {sym:?}");
        self.reflect.borrow_mut().intern(key, Ty::plain(sym), true)
    }

    /// A type was spelled in user code: when it is `Type`, the program may ask it something.
    pub(crate) fn names_reflect_type(&mut self, sym: SymbolId) {
        if self.module != self.res.prelude && self.res.lookup(self.res.prelude, "Type") == Some(sym)
        {
            self.reflect.borrow_mut().needed = true;
        }
    }

    /// A type's C++ spelling as seen from the standard library's namespace, where the table
    /// is written — the same whichever module met the type, so it keys the type too.
    fn table_spelling(&mut self, ty: &Ty) -> String {
        let saved = self.module;
        self.module = self.res.prelude;
        let s = self.cpp_ty(ty);
        self.module = saved;
        s
    }

    fn std_cpp(&mut self, name: &str) -> String {
        match self.res.lookup(self.res.prelude, name) {
            Some(sym) => self.cpp_ty(&Ty::plain(sym)),
            None => "void".to_owned(),
        }
    }

    /// `typeof<T>()`, and `typeof<List>()` for a generic itself (spec §13.1).
    pub(crate) fn reflect_expr(&mut self, ty: &Ty, open: bool) -> String {
        let id = match ty {
            Ty::Named { sym, .. } if open => self.reflect_generic_id(*sym),
            _ => self.reflect_id(ty),
        };
        let t = self.std_cpp("Type");
        format!("([]() {{ {t} id_; id_.m_index = {id}u; return id_; }}())")
    }

    /// `std`'s `dz_type_row(index)`, reading the table (spec §13.5).
    pub(crate) fn type_row(&mut self, index: &str) -> String {
        let t = self.std_cpp("TypeRow");
        format!("(*static_cast<const {t}*>(::dz::rt::reflect_entry({index})))")
    }
}

/// One `FieldInfo` of the table, before it is written.
struct FieldRow {
    name: String,
    ty: u32,
    /// C++ expression for the offset.
    offset: String,
    vis: &'static str,
    owning: bool,
    tag: String,
}

struct VariantRow {
    name: String,
    /// C++ expression for the value.
    value: String,
    fields: Vec<FieldRow>,
}

#[derive(Default)]
struct TypeRow {
    name: String,
    module: String,
    size: String,
    align: String,
    kind: &'static str,
    fields: Vec<FieldRow>,
    variants: Vec<VariantRow>,
    /// What it holds, when it holds one type.
    element: Option<u32>,
    length: u64,
    mutable: bool,
    tag_offset: String,
    /// An instance of a generic, or a generic itself.
    is_generic: bool,
    /// The generic an instance is of; `None` for the entry itself.
    generic: Option<u32>,
    arguments: Vec<u32>,
    /// A slice's or a `List`'s data and length, as offsets into a value.
    sequence: Option<(String, String)>,
    /// A `using` for a C++ spelling the row's expressions cannot write in place.
    alias: Option<String>,
}

/// The types `type_info = "all"` puts in the table whether or not anything names them
/// (spec §13.2): every non-generic struct, union and enum the program declares.
pub(crate) fn seed_all(
    e: &mut Emitter<'_>,
    files: &HashMap<dz_project::ModuleId, Vec<dz_resolve::ParsedFile>>,
) {
    let mut seeds: Vec<SymbolId> = Vec::new();
    for pfs in files.values() {
        for pf in pfs {
            for item in &pf.ast.items {
                let name = match &item.kind {
                    dz_ast::ItemKind::Struct(s) if s.generics.params.is_empty() => &s.name,
                    dz_ast::ItemKind::Union(u) if u.generics.params.is_empty() => &u.name,
                    dz_ast::ItemKind::Enum(en) => &en.name,
                    _ => continue,
                };
                let Some(module) = e.res.file_module.get(&pf.file) else { continue };
                if let Some(sym) = e.res.lookup(*module, &name.name) {
                    seeds.push(sym);
                }
            }
        }
    }
    seeds.sort();
    for sym in seeds {
        e.reflect_id(&Ty::plain(sym));
    }
}

/// `dz_typeinfo.cpp`: the table, and `::dz::rt::reflect_entry`, which reads it.
pub(crate) fn table_file(e: &mut Emitter<'_>, headers: &[String]) -> String {
    // The closure: describing a type interns what it is made of, which may add more.
    let mut rows: Vec<TypeRow> = Vec::new();
    let mut i = 0;
    while i < e.reflect.borrow().types.len() {
        let (ty, open) = e.reflect.borrow().types[i].clone();
        let row = match &ty {
            Ty::Named { sym, .. } if open => describe_generic(e, *sym),
            _ => describe(e, &ty, i),
        };
        rows.push(row);
        i += 1;
    }

    // `Type` was named and no type ever given one: only the lookup is needed, to link.
    if rows.is_empty() {
        return "// Generated by the Dazzle compiler: the type table (spec §13). Do not edit.\n\
             #include \"dz_runtime.h\"\n\nnamespace dz {\nnamespace rt {\n\
             const void* reflect_entry(uint32_t) {\n    ::dz::rt::panic(\"a `Type` that names no type\", \
             ::dz::rt::SourceLocation{\"<type table>\", \"Type\", 0, 0});\n}\n\
             }  // namespace rt\n}  // namespace dz\n"
            .to_owned();
    }

    let row_ty = e.std_cpp("TypeRow");
    let type_ty = e.std_cpp("Type");
    let field = e.std_cpp("FieldInfo");
    let variant = e.std_cpp("VariantInfo");
    let kind = e.std_cpp("TypeKind");
    let vis = e.std_cpp("Visibility");

    let mut strings: Vec<String> = Vec::new();
    let intern = |s: &str, strings: &mut Vec<String>| -> String {
        let n = strings.len();
        strings.push(s.to_owned());
        format!("::dz::rt::str(dz_s{n}, {})", s.len())
    };

    let field_count: usize = rows
        .iter()
        .map(|r| r.fields.len() + r.variants.iter().map(|v| v.fields.len()).sum::<usize>())
        .sum();
    let variant_count: usize = rows.iter().map(|r| r.variants.len()).sum();
    let argument_count: usize = rows.iter().map(|r| r.arguments.len()).sum();

    let mut fill = String::new();
    let mut next_field = 0usize;
    let mut next_variant = 0usize;
    let mut next_argument = 0usize;
    let write_fields = |fields: &[FieldRow],
                        fill: &mut String,
                        strings: &mut Vec<String>,
                        next_field: &mut usize|
     -> String {
        let start = *next_field;
        for f in fields {
            let n = *next_field;
            let name = intern(&f.name, strings);
            let tag = intern(&f.tag, strings);
            let _ = writeln!(
                fill,
                "        f[{n}].m_name = {name}; f[{n}].m_type.m_index = {}u; f[{n}].m_offset = {}; \
                 f[{n}].m_visibility = {vis}::{}; f[{n}].m_owning = {}; f[{n}].m_tag = {tag};",
                f.ty, f.offset, f.vis, f.owning
            );
            *next_field += 1;
        }
        if fields.is_empty() {
            format!("::dz::rt::Slice<const {field}>()")
        } else {
            format!("::dz::rt::Slice<const {field}>(&f[{start}], {})", fields.len())
        }
    };
    for (id, r) in rows.iter().enumerate() {
        let name = intern(&r.name, &mut strings);
        let module = intern(&r.module, &mut strings);
        let fields = write_fields(&r.fields, &mut fill, &mut strings, &mut next_field);
        let variants = if r.variants.is_empty() {
            format!("::dz::rt::Slice<const {variant}>()")
        } else {
            let start = next_variant;
            for v in &r.variants {
                let n = next_variant;
                let vname = intern(&v.name, &mut strings);
                let vfields = write_fields(&v.fields, &mut fill, &mut strings, &mut next_field);
                let _ = writeln!(
                    fill,
                    "        v[{n}].m_name = {vname}; v[{n}].m_value = static_cast<int64_t>({}); v[{n}].m_fields = {vfields};",
                    v.value
                );
                next_variant += 1;
            }
            format!("::dz::rt::Slice<const {variant}>(&v[{start}], {})", r.variants.len())
        };
        let arguments = if r.arguments.is_empty() {
            format!("::dz::rt::Slice<const {type_ty}>()")
        } else {
            let start = next_argument;
            for a in &r.arguments {
                let _ = writeln!(fill, "        g[{next_argument}].m_index = {a}u;");
                next_argument += 1;
            }
            format!("::dz::rt::Slice<const {type_ty}>(&g[{start}], {})", r.arguments.len())
        };
        let (data_offset, count_offset) = match &r.sequence {
            Some((data, count)) => (data.as_str(), count.as_str()),
            None => ("0", "0"),
        };
        let _ = writeln!(
            fill,
            "        t[{id}].name = {name}; t[{id}].module_name = {module}; t[{id}].size = {}; \
             t[{id}].align = {}; t[{id}].kind = {kind}::{};\n        t[{id}].fields = {fields}; \
             t[{id}].variants = {variants}; t[{id}].has_element = {}; t[{id}].element.m_index = {}u; \
             t[{id}].length = {}u;\n        t[{id}].mutable_ = {}; t[{id}].tag_offset = {}; \
             t[{id}].is_generic = {}; t[{id}].generic.m_index = {}u; t[{id}].arguments = {arguments};\n        \
             t[{id}].is_sequence = {}; t[{id}].data_offset = {data_offset}; \
             t[{id}].count_offset = {count_offset};",
            r.size,
            r.align,
            r.kind,
            r.element.is_some(),
            r.element.unwrap_or(0),
            r.length,
            r.mutable,
            if r.tag_offset.is_empty() { "0" } else { &r.tag_offset },
            r.is_generic,
            r.generic.unwrap_or(id as u32 + 1),
            r.sequence.is_some(),
        );
    }

    let mut out = String::from(
        "// Generated by the Dazzle compiler: the type table (spec §13). Do not edit.\n",
    );
    for h in headers {
        let _ = writeln!(out, "#include \"{h}\"");
    }
    // `offsetof` on a type with constructors or a base is only conditionally supported, and
    // clang and g++ both support it for every layout Dazzle emits; the warning says nothing
    // about this program (invariant 7).
    out.push_str(
        "\n#if defined(__GNUC__)\n#pragma GCC diagnostic ignored \"-Winvalid-offsetof\"\n#endif\n\n",
    );
    out.push_str(&namespace_open("std"));
    for (n, s) in strings.iter().enumerate() {
        let _ = writeln!(out, "static const uint8_t dz_s{n}[] = {};", quote_cpp(s));
    }
    for alias in rows.iter().filter_map(|r| r.alias.as_ref()) {
        let _ = writeln!(out, "{alias}");
    }
    let types = rows.len().max(1);
    let fields = field_count.max(1);
    let variants = variant_count.max(1);
    let arguments = argument_count.max(1);
    let _ = write!(
        out,
        "\nstruct DzTypeTable {{\n    {row_ty} t[{types}];\n    {field} f[{fields}];\n    {variant} v[{variants}];\n    \
         {type_ty} g[{arguments}];\n\
         \n    DzTypeTable() {{\n{fill}    }}\n}};\n\n\
         const void* dz_type_table_entry(uint32_t id) {{\n    static DzTypeTable table;\n    \
         if (id - 1u >= {count}u) {{\n        ::dz::rt::panic(\"a `Type` that names no type\", \
         ::dz::rt::SourceLocation{{\"<type table>\", \"Type\", 0, 0}});\n    }}\n    return &table.t[id - 1u];\n}}\n",
        count = rows.len()
    );
    out.push_str(&namespace_close("std"));
    let _ = writeln!(
        out,
        "\nnamespace dz {{\nnamespace rt {{\nconst void* reflect_entry(uint32_t id) {{ return ::dz::{}::dz_type_table_entry(id); }}\n}}  // namespace rt\n}}  // namespace dz",
        sanitize("std")
    );
    out
}

/// One type's row, interning the types it is made of.
fn describe(e: &mut Emitter<'_>, ty: &Ty, id: usize) -> TypeRow {
    let mut cpp = e.table_spelling(ty);
    // `offsetof` is a macro, so a tuple's commas would make its type two arguments.
    let mut alias = None;
    if cpp.contains(',') {
        let name = format!("dz_t{id}");
        alias = Some(format!("using {name} = {cpp};"));
        cpp = name;
    }
    let mut row = TypeRow {
        alias,
        name: dz_check::type_name(e.res, ty),
        size: format!("sizeof({cpp})"),
        align: format!("alignof({cpp})"),
        ..TypeRow::default()
    };
    let usize_ty = Ty::Int(IntTy::Usize);
    let field = |name: &str, ty: u32, offset: String| FieldRow {
        name: name.to_owned(),
        ty,
        offset,
        vis: "Public",
        owning: false,
        tag: String::new(),
    };
    row.kind = match ty {
        Ty::Void | Ty::Never | Ty::Error => {
            row.size = "0".to_owned();
            row.align = "1".to_owned();
            "Void"
        }
        Ty::Bool => "Bool",
        Ty::Char => "Char",
        Ty::Int(i) => int_kind(*i),
        Ty::IntLit => "I32",
        Ty::Float(FloatTy::F32) => "F32",
        Ty::Float(FloatTy::F64) | Ty::FloatLit => "F64",
        Ty::Str | Ty::ConstStr => {
            let p = e.reflect_id(&Ty::ptr(false, Ty::Int(IntTy::U8)));
            let n = e.reflect_id(&usize_ty);
            row.fields = vec![
                field("ptr", p, "offsetof(::dz::rt::str, ptr)".to_owned()),
                field("byte_len", n, "offsetof(::dz::rt::str, len)".to_owned()),
            ];
            "Str"
        }
        Ty::CStr | Ty::ConstCStr | Ty::RawCStr => "Cstr",
        Ty::Ptr { mutable, inner } | Ty::OwnPtr { mutable, inner } | Ty::Ref { mutable, inner } => {
            if matches!(ty, Ty::Ref { .. }) {
                row.size = "sizeof(void*)".to_owned();
                row.align = "alignof(void*)".to_owned();
                if e.table_is_trait(inner) {
                    row.size = format!("sizeof({cpp})");
                    row.align = format!("alignof({cpp})");
                    return TypeRow { kind: "TraitObject", ..row };
                }
            }
            row.element = Some(e.reflect_id(inner));
            row.mutable = *mutable;
            "Pointer"
        }
        Ty::Slice { .. } | Ty::ConstSlice(_) => {
            let (mutable, elem) = match ty {
                Ty::Slice { mutable, elem } => (*mutable, elem),
                Ty::ConstSlice(elem) => (false, elem),
                _ => unreachable!("matched above"),
            };
            row.element = Some(e.reflect_id(elem));
            row.mutable = mutable;
            let p = e.reflect_id(&Ty::ptr(mutable, (**elem).clone()));
            let n = e.reflect_id(&usize_ty);
            let (data, len) = (format!("offsetof({cpp}, ptr)"), format!("offsetof({cpp}, len)"));
            row.fields = vec![field("ptr", p, data.clone()), field("len", n, len.clone())];
            row.sequence = Some((data, len));
            "Slice"
        }
        Ty::Array { len, elem } => {
            row.element = Some(e.reflect_id(elem));
            row.length = *len;
            "Array"
        }
        Ty::Optional(inner) => {
            let element = e.reflect_id(inner);
            row.element = Some(element);
            let b = e.reflect_id(&Ty::Bool);
            row.fields = vec![
                field("value", element, format!("offsetof({cpp}, value)")),
                field("has", b, format!("offsetof({cpp}, has)")),
            ];
            "Optional"
        }
        Ty::Tuple(parts) => {
            for (k, p) in parts.iter().enumerate() {
                let id = e.reflect_id(p);
                row.fields.push(field(&k.to_string(), id, format!("offsetof({cpp}, v{k})")));
            }
            "Tuple"
        }
        Ty::Fn { .. } => "Function",
        Ty::Named { sym, args } => return describe_named(e, row, &cpp, *sym, args),
        // Values the language provides, the payload of one union variant, a range, a
        // fallible result: described by their size, with nothing to walk.
        _ => "Struct",
    };
    row
}

fn int_kind(i: IntTy) -> &'static str {
    match i {
        IntTy::I8 => "I8",
        IntTy::I16 => "I16",
        IntTy::I32 => "I32",
        IntTy::I64 => "I64",
        IntTy::Isize => "Isize",
        IntTy::U8 => "U8",
        IntTy::U16 => "U16",
        IntTy::U32 => "U32",
        IntTy::U64 => "U64",
        IntTy::Usize => "Usize",
    }
}

impl<'a> Emitter<'a> {
    fn table_is_trait(&self, t: &Ty) -> bool {
        matches!(t, Ty::Named { sym, .. } if self.res.symbol(*sym).kind == SymbolKind::Trait)
    }
}

/// `n` as C++ that is warning-clean on both compilers: a value of the unsigned 64-bit range
/// is written unsigned and stored as the bits `VariantInfo::value` holds, and `i64::MIN`,
/// whose magnitude no signed literal has, as an expression.
fn int64_literal(n: i128) -> String {
    if n == i64::MIN as i128 {
        "(-9223372036854775807ll - 1)".to_owned()
    } else if n < 0 {
        format!("({n}ll)")
    } else {
        format!("{n}ull")
    }
}

fn describe_named(
    e: &mut Emitter<'_>,
    mut row: TypeRow,
    cpp: &str,
    sym: SymbolId,
    args: &[Ty],
) -> TypeRow {
    let symbol = e.res.symbol(sym);
    let foreign = e.ws.module(symbol.module).foreign.is_some();
    row.module = if foreign { String::new() } else { e.ws.module(symbol.module).name.clone() };
    let table: &TypeTable = e.table;
    let params = table.type_params(sym);
    if !params.is_empty() {
        row.is_generic = true;
        row.generic = Some(e.reflect_generic_id(sym));
        // A pack is one argument in the compiler, a tuple of its types, and as many
        // arguments as it holds to the program (spec §8.7).
        let pack = params.last().is_some_and(|p| p.param.pack) && args.len() == params.len();
        for (i, a) in args.iter().enumerate() {
            match a {
                Ty::Tuple(parts) if pack && i + 1 == args.len() => {
                    for part in parts {
                        row.arguments.push(e.reflect_id(part));
                    }
                }
                _ => row.arguments.push(e.reflect_id(a)),
            }
        }
    }
    // `std`'s `List` is read with `count` and `element`, as a slice is (spec §13.1).
    if e.res.lookup(e.res.prelude, "List") == Some(sym) {
        if let [element] = args {
            row.element = Some(e.reflect_id(element));
            row.sequence =
                Some((format!("offsetof({cpp}, m_data)"), format!("offsetof({cpp}, m_len)")));
        }
    }
    match table.get(sym).cloned() {
        Some(ItemSig::Struct(sig)) => {
            row.kind = "Struct";
            let types = table.field_types(sym, args, &sig.fields);
            for (f, t) in sig.fields.iter().zip(types) {
                if f.bitfield {
                    continue;
                }
                let id = e.reflect_id(&t);
                let (owning, tag) = field_ast(e, f.declared_in.unwrap_or(sym), &f.name);
                row.fields.push(FieldRow {
                    name: f.name.clone(),
                    ty: id,
                    offset: format!("offsetof({cpp}, {})", member(e, sym, &f.name)),
                    vis: vis_name(f.vis),
                    owning,
                    tag,
                });
            }
        }
        Some(ItemSig::Enum { backing, variants, values, .. }) => {
            row.kind = "Enum";
            row.element = Some(e.reflect_id(&Ty::Int(backing)));
            // A Dazzle enum's values are read off the C++ enum, so they are exactly what is
            // stored. An imported one's are the numbers libclang read from the header
            // (T-0048): `Type::Variant` is not a spelling every C enum has (a `typedef enum
            // { … } Foo` names none), and the number needs none.
            for (i, v) in variants.iter().enumerate() {
                let value = match values.get(i).copied().flatten() {
                    Some(n) if foreign => int64_literal(n),
                    _ => format!("{cpp}::{}", sanitize(&v.name)),
                };
                row.variants.push(VariantRow { name: v.name.clone(), value, fields: Vec::new() });
            }
        }
        Some(ItemSig::Union { variants, .. }) => {
            row.kind = "Union";
            row.element = Some(e.reflect_id(&Ty::Int(IntTy::U32)));
            row.tag_offset = format!("offsetof({cpp}, kind)");
            for v in &variants {
                let vname = sanitize(&v.name);
                let base = format!("offsetof({cpp}, {vname})");
                let mut fields = Vec::new();
                match v.carries {
                    Some(carried) => {
                        let id = e.reflect_id(&Ty::plain(carried));
                        fields.push(FieldRow {
                            name: e.res.symbol(carried).name.clone(),
                            ty: id,
                            offset: base.clone(),
                            vis: "Public",
                            owning: false,
                            tag: String::new(),
                        });
                    }
                    None => {
                        let types = table.field_types(sym, args, &v.fields);
                        for (f, t) in v.fields.iter().zip(types) {
                            let id = e.reflect_id(&t);
                            let (owning, tag) = variant_field_ast(e, sym, &v.name, &f.name);
                            fields.push(FieldRow {
                                name: f.name.clone(),
                                ty: id,
                                offset: format!(
                                    "{base} + offsetof({cpp}::{vname}_t, {})",
                                    sanitize(&f.name)
                                ),
                                vis: "Public",
                                owning,
                                tag,
                            });
                        }
                    }
                }
                row.variants.push(VariantRow {
                    name: v.name.clone(),
                    value: format!("{cpp}::Kind::{vname}"),
                    fields,
                });
            }
        }
        // A trait is not a value: only a pointer or reference to one has a size, and that
        // pointer is described by its own row.
        _ => {
            row.kind = "TraitObject";
            row.size = "0".to_owned();
            row.align = "1".to_owned();
        }
    }
    row
}

/// The row of a generic itself, `typeof<List>()`: a name, a module and a kind, and nothing
/// a value would have (spec §13.1).
fn describe_generic(e: &mut Emitter<'_>, sym: SymbolId) -> TypeRow {
    let symbol = e.res.symbol(sym);
    TypeRow {
        name: symbol.name.clone(),
        module: e.ws.module(symbol.module).name.clone(),
        size: "0".to_owned(),
        align: "1".to_owned(),
        kind: if symbol.kind == SymbolKind::Union { "Union" } else { "Struct" },
        is_generic: true,
        ..TypeRow::default()
    }
}

/// A struct field's C++ member name: an imported one keeps the header's spelling.
fn member(e: &Emitter<'_>, sym: SymbolId, name: &str) -> String {
    if e.ws.module(e.res.symbol(sym).module).foreign.is_some() {
        name.to_owned()
    } else {
        sanitize(name)
    }
}

fn vis_name(v: dz_ast::Vis) -> &'static str {
    match v {
        dz_ast::Vis::Private => "Private",
        dz_ast::Vis::Protected => "Protected",
        dz_ast::Vis::Module => "Module",
        dz_ast::Vis::Public => "Public",
    }
}

/// A struct field's `own` and tag, read from its declaration.
fn field_ast(e: &Emitter<'_>, owner: SymbolId, name: &str) -> (bool, String) {
    let Some((file, decl)) = e.struct_asts.get(&owner) else { return (false, String::new()) };
    for m in &decl.members {
        if let dz_ast::MemberKind::Field(f) = &m.kind {
            if f.name.name == name {
                return (f.is_own, tag_text(e, *file, f.tag));
            }
        }
    }
    (false, String::new())
}

fn variant_field_ast(
    e: &Emitter<'_>,
    owner: SymbolId,
    variant: &str,
    name: &str,
) -> (bool, String) {
    let Some((file, decl)) = e.union_asts.get(&owner) else { return (false, String::new()) };
    for v in &decl.variants {
        if v.name.name != variant {
            continue;
        }
        for f in &v.fields {
            if f.name.name == name {
                return (f.is_own, tag_text(e, *file, f.tag));
            }
        }
    }
    (false, String::new())
}

/// A tag's text without its backticks.
fn tag_text(e: &Emitter<'_>, file: dz_span::FileId, tag: Option<dz_span::Span>) -> String {
    let Some(span) = tag else { return String::new() };
    let text = &e.map.get(file).text()[span.range()];
    text.trim_start_matches('`').trim_end_matches('`').to_owned()
}

pub(crate) type Shared = RefCell<Reflection>;
