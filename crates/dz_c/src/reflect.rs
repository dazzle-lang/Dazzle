//! Reflection's type table (spec §13), as the C++ backend's `reflect.rs` writes it.
//!
//! `typeof<T>()` interns `T` as it is met and is its id; the table is written last, into
//! `dz_glue.c`, once the closure over fields and element types is known. It is filled the
//! first time it is read, once for the process, and `dz_reflect_entry(id)` reads it. Offsets
//! come from `offsetof`, so the C compiler is the one that knows the layout.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use dz_check::ItemSig;
use dz_hir::ty::{FloatTy, IntTy, Ty};
use dz_project::ModuleId;
use dz_resolve::{ParsedFile, SymbolId, SymbolKind};

use crate::ir::Expr;
use crate::types::field_name;
use crate::Gen;

/// The types reflected on so far, by id.
#[derive(Default)]
pub struct Reflection {
    /// Each entry's type, and whether it is a generic itself rather than a type: its name
    /// with no arguments, `typeof<List>()` (spec §13.1).
    types: Vec<(Ty, bool)>,
    /// Each type's C name, which names it uniquely, to its id; a generic by its symbol. Ids
    /// count from one: zero is a `Type` nothing gave a type to.
    ids: HashMap<String, u32>,
    /// Each entry's id: its place counted from one, or, where `by_name`, what its key hashes to.
    nums: Vec<u32>,
    /// In code that can be swapped (`hot.rs`) a type keeps its id from one version to the next,
    /// whatever else the program names: a `Type` the state holds is one of the version before.
    pub(crate) by_name: bool,
    /// Each field's tag, by its type, its variant (empty for a struct's) and its name, read
    /// from the declarations: the type table does not hold it.
    facts: HashMap<(SymbolId, String, String), String>,
    /// The C functions whose text holds a type's id ([`crate::Store::type_readers`]).
    pub readers: HashSet<String>,
}

impl Reflection {
    /// Nothing named a type for the table.
    pub fn is_empty(&self) -> bool {
        self.types.is_empty()
    }

    fn intern(&mut self, key: String, ty: Ty, open: bool) -> u32 {
        if let Some(id) = self.ids.get(&key) {
            return *id;
        }
        self.types.push((ty, open));
        let id = match self.by_name {
            true => self.hashed(&key),
            false => self.types.len() as u32,
        };
        self.nums.push(id);
        self.ids.insert(key, id);
        id
    }

    /// `key` by FNV-1a, and again until no other type has it; never zero, which names no type.
    fn hashed(&self, key: &str) -> u32 {
        let mut h = 0x811c_9dc5u32;
        loop {
            for b in key.bytes() {
                h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
            }
            if h != 0 && !self.nums.contains(&h) {
                return h;
            }
        }
    }
}

/// Every field's `own` and tag, from the declarations in `files`.
pub fn read_facts(g: &mut Gen<'_>, files: &HashMap<ModuleId, Vec<ParsedFile>>, seed_all: bool) {
    let tag = |g: &Gen<'_>, file: dz_span::FileId, span: Option<dz_span::Span>| -> String {
        let Some(span) = span else { return String::new() };
        let Some(f) = g.map.try_get(file) else { return String::new() };
        dz_lex::raw_string_body(&f.text()[span.range()]).to_owned()
    };
    let mut seeds: Vec<SymbolId> = Vec::new();
    for (mid, pfs) in files {
        for pf in pfs {
            for item in &pf.ast.items {
                match &item.kind {
                    dz_ast::ItemKind::Struct(s) => {
                        let Some(sym) = g.res.lookup_own(*mid, pf.file, &s.name.name) else {
                            continue;
                        };
                        if s.generics.params.is_empty() {
                            seeds.push(sym);
                        }
                        for m in &s.members {
                            if let dz_ast::MemberKind::Field(f) = &m.kind {
                                let t = tag(g, pf.file, f.tag);
                                g.reflect
                                    .facts
                                    .insert((sym, String::new(), f.name.name.clone()), t);
                            }
                        }
                    }
                    dz_ast::ItemKind::Union(u) => {
                        let Some(sym) = g.res.lookup_own(*mid, pf.file, &u.name.name) else {
                            continue;
                        };
                        if u.generics.params.is_empty() {
                            seeds.push(sym);
                        }
                        for v in &u.variants {
                            for f in &v.fields {
                                let t = tag(g, pf.file, f.tag);
                                g.reflect
                                    .facts
                                    .insert((sym, v.name.name.clone(), f.name.name.clone()), t);
                            }
                        }
                    }
                    dz_ast::ItemKind::Enum(en) => {
                        if let Some(sym) = g.res.lookup_own(*mid, pf.file, &en.name.name) {
                            seeds.push(sym);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    // `type_info = "all"` puts every non-generic struct, union and enum the program declares
    // in the table, whether or not anything names it (spec §13.2).
    if seed_all {
        seeds.sort();
        for sym in seeds {
            g.reflect_id(&Ty::plain(sym));
        }
    }
}

/// One `FieldInfo` of the table, before it is written.
struct FieldRow {
    name: String,
    ty: u32,
    offset: String,
    vis: &'static str,
    owning: bool,
    tag: String,
}

struct VariantRow {
    name: String,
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
    element: Option<u32>,
    length: u64,
    mutable: bool,
    tag_offset: String,
    is_generic: bool,
    generic: Option<u32>,
    arguments: Vec<u32>,
    sequence: Option<(String, String)>,
}

impl Gen<'_> {
    /// The id of `ty` in the type table, adding it when it is new.
    pub fn reflect_id(&mut self, ty: &Ty) -> u32 {
        let key = self.mangle(ty);
        self.reflect.intern(key, ty.clone(), false)
    }

    fn reflect_generic_id(&mut self, sym: SymbolId) -> u32 {
        let key = match self.reflect.by_name {
            true => format!("generic {}", self.mangle(&Ty::plain(sym))),
            false => format!("generic {sym:?}"),
        };
        self.reflect.intern(key, Ty::plain(sym), true)
    }

    /// `typeof<T>()`, and `typeof<List>()` for a generic itself (spec §13.1).
    pub fn reflect_expr(&mut self, ty: &Ty, open: bool) -> Expr {
        let id = match ty {
            Ty::Named { sym, .. } if open => self.reflect_generic_id(*sym),
            _ => self.reflect_id(ty),
        };
        let t = self.std_c("Type");
        Expr::Compound(t, vec![Expr::raw(format!("{id}u"))])
    }

    /// `std`'s `dz_type_row(index)`, reading the table (spec §13.5): a `&TypeRow`, so a
    /// pointer to the row.
    pub fn type_row(&mut self, index: Expr) -> Expr {
        let t = self.std_c("TypeRow");
        Expr::Cast(format!("{t}*"), Box::new(Expr::call("dz_reflect_entry", vec![index])))
    }

    fn std_c(&mut self, name: &str) -> String {
        match self.res.lookup(self.res.prelude, name) {
            Some(sym) => self.c_ty(&Ty::plain(sym)),
            None => "void".to_owned(),
        }
    }

    /// The value of variant `variant` of `std`'s enum `name`.
    fn std_variant(&mut self, name: &str, variant: &str) -> String {
        let Some(sym) = self.res.lookup(self.res.prelude, name) else { return "0".into() };
        let index = match self.table.get(sym) {
            Some(ItemSig::Enum { variants, .. }) => {
                variants.iter().position(|v| v.name == variant).unwrap_or(0)
            }
            _ => 0,
        };
        self.enum_value(sym, index).text()
    }

    fn c_text(&mut self, s: &str) -> String {
        if s.is_empty() {
            return "dz_str_of(\"\", 0)".to_owned();
        }
        let lit = self.string_literal(s);
        format!("dz_str_of({lit}, {})", s.len())
    }
}

/// `dz_reflect_entry`, and the table it reads, for `dz_glue.c`.
pub fn table(g: &mut Gen<'_>) -> String {
    // The closure: describing a type interns what it is made of, which may add more.
    let mut rows: Vec<TypeRow> = Vec::new();
    let mut i = 0;
    while i < g.reflect.types.len() {
        let (ty, open) = g.reflect.types[i].clone();
        let row = match &ty {
            Ty::Named { sym, .. } if open => describe_generic(g, *sym),
            _ => describe(g, &ty),
        };
        rows.push(row);
        i += 1;
    }
    let mut out = String::from("\n// --- the type table (spec §13)\n");
    if rows.is_empty() && g.reflect.by_name {
        out.push_str(
            "static const void* dz_tt_row(uint32_t id) {\n    (void)id;\n    return NULL;\n}\n",
        );
        return out;
    }
    if rows.is_empty() {
        out.push_str(
            "const void* dz_reflect_entry(uint32_t id) {\n    (void)id;\n    dz_panic(\"a `Type` that names no type\");\n    return NULL;\n}\n",
        );
        return out;
    }
    let row_c = g.std_c("TypeRow");
    let field_c = g.std_c("FieldInfo");
    let variant_c = g.std_c("VariantInfo");
    let type_c = g.std_c("Type");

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
    let write_fields = |g: &mut Gen<'_>,
                        fields: &[FieldRow],
                        fill: &mut String,
                        next: &mut usize,
                        at: &str| {
        let start = *next;
        for f in fields {
            let n = *next;
            let name = g.c_text(&f.name);
            let tag = g.c_text(&f.tag);
            let vis = g.std_variant("Visibility", f.vis);
            let _ = writeln!(
                fill,
                "    dz_tt_f[{n}].m_name = {name}; dz_tt_f[{n}].m_type.m_index = {}u; \
                     dz_tt_f[{n}].m_offset = {}; dz_tt_f[{n}].m_visibility = {vis}; \
                     dz_tt_f[{n}].m_owning = {}; dz_tt_f[{n}].m_tag = {tag};",
                f.ty, f.offset, f.owning
            );
            *next += 1;
        }
        if !fields.is_empty() {
            let _ =
                writeln!(fill, "    {at}.ptr = &dz_tt_f[{start}]; {at}.len = {};", fields.len());
        }
    };
    for (id, r) in rows.iter().enumerate() {
        let t = format!("dz_tt_t[{id}]");
        write_fields(g, &r.fields, &mut fill, &mut next_field, &format!("{t}.fields"));
        if !r.variants.is_empty() {
            let start = next_variant;
            for v in &r.variants {
                let n = next_variant;
                let vname = g.c_text(&v.name);
                write_fields(
                    g,
                    &v.fields,
                    &mut fill,
                    &mut next_field,
                    &format!("dz_tt_v[{n}].m_fields"),
                );
                let _ = writeln!(
                    fill,
                    "    dz_tt_v[{n}].m_name = {vname}; dz_tt_v[{n}].m_value = (int64_t)({});",
                    v.value
                );
                next_variant += 1;
            }
            let _ = writeln!(
                fill,
                "    {t}.variants.ptr = &dz_tt_v[{start}]; {t}.variants.len = {};",
                r.variants.len()
            );
        }
        if !r.arguments.is_empty() {
            let start = next_argument;
            for a in &r.arguments {
                let _ = writeln!(fill, "    dz_tt_g[{next_argument}].m_index = {a}u;");
                next_argument += 1;
            }
            let _ = writeln!(
                fill,
                "    {t}.arguments.ptr = &dz_tt_g[{start}]; {t}.arguments.len = {};",
                r.arguments.len()
            );
        }
        let name = g.c_text(&r.name);
        let module = g.c_text(&r.module);
        let kind = g.std_variant("TypeKind", r.kind);
        let (data_offset, count_offset) = match &r.sequence {
            Some((data, count)) => (data.as_str(), count.as_str()),
            None => ("0", "0"),
        };
        let _ = writeln!(
            fill,
            "    {t}.name = {name}; {t}.module_name = {module}; {t}.size = {}; {t}.align = {}; \
             {t}.kind = {kind};\n    {t}.has_element = {}; {t}.element.m_index = {}u; \
             {t}.length = {}u; {t}.mutable = {}; {t}.tag_offset = {};\n    {t}.is_generic = {}; \
             {t}.generic.m_index = {}u; {t}.is_sequence = {}; {t}.data_offset = {data_offset}; \
             {t}.count_offset = {count_offset};",
            r.size,
            r.align,
            r.element.is_some(),
            r.element.unwrap_or(0),
            r.length,
            r.mutable,
            if r.tag_offset.is_empty() { "0" } else { &r.tag_offset },
            r.is_generic,
            r.generic.unwrap_or(g.reflect.nums[id]),
            r.sequence.is_some(),
        );
    }
    // The fields', variants' and arguments' arrays are read only through the rows that point
    // into them, and filled only for a program that has such types: `DZ_UNUSED`, or
    // `-Wall` warns of each one nothing fills.
    let _ = write!(
        out,
        "static {row_c} dz_tt_t[{types}];\nDZ_UNUSED static {field_c} dz_tt_f[{fields}];\n\
         DZ_UNUSED static {variant_c} dz_tt_v[{variants}];\nDZ_UNUSED static {type_c} dz_tt_g[{arguments}];\n\
         static int dz_tt_once;\n\n\
         static void dz_tt_fill(void) {{\n{fill}}}\n\n",
        types = rows.len(),
        fields = field_count.max(1),
        variants = variant_count.max(1),
        arguments = argument_count.max(1),
    );
    if g.reflect.by_name {
        out.push_str(
            "static const void* dz_tt_row(uint32_t id) {\n    dz_run_once(&dz_tt_once, dz_tt_fill);\n    \
             switch (id) {\n",
        );
        for (at, id) in g.reflect.nums.iter().enumerate() {
            let _ = writeln!(out, "        case {id}u: return &dz_tt_t[{at}];");
        }
        out.push_str("        default: return NULL;\n    }\n}\n");
        return out;
    }
    let _ = write!(
        out,
        "const void* dz_reflect_entry(uint32_t id) {{\n    dz_run_once(&dz_tt_once, dz_tt_fill);\n    \
         if (id - 1u >= {count}u) {{\n        dz_panic(\"a `Type` that names no type\");\n    }}\n    \
         return &dz_tt_t[id - 1u];\n}}\n",
        count = rows.len(),
    );
    out
}

fn field(name: &str, ty: u32, offset: String) -> FieldRow {
    FieldRow { name: name.to_owned(), ty, offset, vis: "Public", owning: false, tag: String::new() }
}

/// One type's row, interning the types it is made of.
fn describe(g: &mut Gen<'_>, ty: &Ty) -> TypeRow {
    let c = match ty {
        Ty::Void | Ty::Never | Ty::Error => String::new(),
        // A trait has no C type: only a reference to one does, which has a row of its own.
        Ty::Named { sym, .. } if g.res.symbol(*sym).kind == SymbolKind::Trait => String::new(),
        Ty::IntLit => g.c_ty(&Ty::Int(IntTy::I32)),
        Ty::FloatLit => g.c_ty(&Ty::Float(FloatTy::F64)),
        _ => g.c_ty(ty),
    };
    let mut row = TypeRow {
        name: dz_check::type_name(g.res, ty),
        size: format!("sizeof({c})"),
        align: format!("_Alignof({c})"),
        ..TypeRow::default()
    };
    let usize_ty = Ty::Int(IntTy::Usize);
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
            let p = g.reflect_id(&Ty::ptr(false, Ty::Int(IntTy::U8)));
            let n = g.reflect_id(&usize_ty);
            row.fields = vec![
                field("ptr", p, "offsetof(dz_str, ptr)".to_owned()),
                field("byte_len", n, "offsetof(dz_str, len)".to_owned()),
            ];
            "Str"
        }
        Ty::CStr | Ty::ConstCStr | Ty::RawCStr => "Cstr",
        Ty::Ptr { mutable, inner } | Ty::OwnPtr { mutable, inner } | Ty::Ref { mutable, inner } => {
            if matches!(ty, Ty::Ref { .. }) {
                row.size = "sizeof(void*)".to_owned();
                row.align = "_Alignof(void*)".to_owned();
                if matches!(&**inner, Ty::Named { sym, .. } if g.res.symbol(*sym).kind == SymbolKind::Trait)
                {
                    row.size = format!("sizeof({c})");
                    row.align = format!("_Alignof({c})");
                    return TypeRow { kind: "TraitObject", ..row };
                }
            }
            row.element = Some(g.reflect_id(inner));
            row.mutable = *mutable;
            "Pointer"
        }
        Ty::Slice { .. } | Ty::ConstSlice(_) => {
            let (mutable, elem) = match ty {
                Ty::Slice { mutable, elem } => (*mutable, elem),
                Ty::ConstSlice(elem) => (false, elem),
                _ => unreachable!("matched above"),
            };
            row.element = Some(g.reflect_id(elem));
            row.mutable = mutable;
            let p = g.reflect_id(&Ty::ptr(mutable, (**elem).clone()));
            let n = g.reflect_id(&usize_ty);
            let (data, len) = (format!("offsetof({c}, ptr)"), format!("offsetof({c}, len)"));
            row.fields = vec![field("ptr", p, data.clone()), field("len", n, len.clone())];
            row.sequence = Some((data, len));
            "Slice"
        }
        Ty::Array { len, elem } => {
            row.element = Some(g.reflect_id(elem));
            row.length = *len;
            "Array"
        }
        // A function pointer is its own optional, with no `has` to point at (T-0381): a
        // function, which `has_value` and `value_of` refuse rather than read wrongly.
        Ty::Optional(inner) if g.niche(inner) => {
            // A reference is its own optional too (T-0573): still an optional, whose one
            // field is the reference at offset 0, null when it holds none; `has_value`
            // reads a row with no `has` that way.
            if matches!(**inner, Ty::Ref { .. }) {
                let element = g.reflect_id(inner);
                row.element = Some(element);
                row.fields = vec![field("value", element, "0".to_owned())];
                return TypeRow { kind: "Optional", ..row };
            }
            row.element = Some(g.reflect_id(inner));
            "Function"
        }
        Ty::Optional(inner) => {
            let element = g.reflect_id(inner);
            row.element = Some(element);
            let b = g.reflect_id(&Ty::Bool);
            row.fields = vec![
                field("value", element, format!("offsetof({c}, value)")),
                field("has", b, format!("offsetof({c}, has)")),
            ];
            "Optional"
        }
        Ty::Tuple(parts) => {
            for (k, p) in parts.iter().enumerate() {
                let id = g.reflect_id(p);
                row.fields.push(field(&k.to_string(), id, format!("offsetof({c}, v{k})")));
            }
            "Tuple"
        }
        Ty::Fn { .. } => "Function",
        Ty::Named { sym, args } => return describe_named(g, row, &c, *sym, args),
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

fn describe_named(
    g: &mut Gen<'_>,
    mut row: TypeRow,
    c: &str,
    sym: SymbolId,
    args: &[Ty],
) -> TypeRow {
    let symbol = g.res.symbol(sym);
    let foreign = g.ws.module(symbol.module).foreign.is_some();
    row.module = if foreign { String::new() } else { g.ws.module(symbol.module).name.clone() };
    let params = g.table.type_params(sym);
    if !params.is_empty() {
        row.is_generic = true;
        row.generic = Some(g.reflect_generic_id(sym));
        // A pack is one argument in the compiler, a tuple of its types, and as many
        // arguments as it holds to the program (spec §8.7).
        let pack = params.last().is_some_and(|p| p.param.pack) && args.len() == params.len();
        for (i, a) in args.iter().enumerate() {
            match a {
                Ty::Tuple(parts) if pack && i + 1 == args.len() => {
                    for part in parts {
                        let id = g.reflect_id(part);
                        row.arguments.push(id);
                    }
                }
                _ => {
                    let id = g.reflect_id(a);
                    row.arguments.push(id);
                }
            }
        }
    }
    // `std`'s `List` is read with `count` and `element`, as a slice is (spec §13.1).
    if g.res.lookup(g.res.prelude, "List") == Some(sym) {
        if let [element] = args {
            row.element = Some(g.reflect_id(element));
            row.sequence =
                Some((format!("offsetof({c}, m_data)"), format!("offsetof({c}, m_len)")));
        }
    }
    match g.table.get(sym).cloned() {
        Some(ItemSig::Struct(sig)) => {
            row.kind = "Struct";
            let types = g.table.field_types(sym, args, &sig.fields);
            for (f, t) in sig.fields.iter().zip(types) {
                if f.bitfield {
                    continue;
                }
                let id = g.reflect_id(&t);
                let owner = f.declared_in.unwrap_or(sym);
                let tag = g
                    .reflect
                    .facts
                    .get(&(owner, String::new(), f.name.clone()))
                    .cloned()
                    .unwrap_or_default();
                let member = field_name(f);
                row.fields.push(FieldRow {
                    name: f.name.clone(),
                    ty: id,
                    offset: format!("offsetof({c}, {member})"),
                    vis: vis_name(f.vis),
                    owning: matches!(t, Ty::OwnPtr { .. }),
                    tag,
                });
            }
        }
        Some(ItemSig::Enum { backing, variants, .. }) => {
            row.kind = "Enum";
            row.element = Some(g.reflect_id(&Ty::Int(backing)));
            for (i, v) in variants.iter().enumerate() {
                let value = g.enum_value(sym, i).text();
                row.variants.push(VariantRow { name: v.name.clone(), value, fields: Vec::new() });
            }
        }
        Some(ItemSig::Union { variants, .. }) => {
            row.kind = "Union";
            row.element = Some(g.reflect_id(&Ty::Int(IntTy::U32)));
            row.tag_offset = format!("offsetof({c}, tag)");
            for (i, v) in variants.iter().enumerate() {
                let held = !g.table.payload_types(sym, args, v).is_empty();
                let base = if held {
                    format!("offsetof({c}, u.v{i})")
                } else {
                    format!("offsetof({c}, u)")
                };
                let mut fields = Vec::new();
                match v.carries {
                    Some(carried) => {
                        let id = g.reflect_id(&Ty::plain(carried));
                        fields.push(field(&g.res.symbol(carried).name.clone(), id, base.clone()));
                    }
                    None => {
                        let payload = g.c_ty(&Ty::Variant(sym, i, args.to_vec()));
                        let types = g.table.field_types(sym, args, &v.fields);
                        for (f, t) in v.fields.iter().zip(types) {
                            let id = g.reflect_id(&t);
                            let tag = g
                                .reflect
                                .facts
                                .get(&(sym, v.name.clone(), f.name.clone()))
                                .cloned()
                                .unwrap_or_default();
                            fields.push(FieldRow {
                                name: f.name.clone(),
                                ty: id,
                                offset: format!("{base} + offsetof({payload}, {})", field_name(f)),
                                vis: "Public",
                                owning: matches!(t, Ty::OwnPtr { .. }),
                                tag,
                            });
                        }
                    }
                }
                row.variants.push(VariantRow {
                    name: v.name.clone(),
                    value: format!("{i}"),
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
fn describe_generic(g: &mut Gen<'_>, sym: SymbolId) -> TypeRow {
    let symbol = g.res.symbol(sym);
    TypeRow {
        name: symbol.name.clone(),
        module: g.ws.module(symbol.module).name.clone(),
        size: "0".to_owned(),
        align: "1".to_owned(),
        kind: if symbol.kind == SymbolKind::Union { "Union" } else { "Struct" },
        is_generic: true,
        ..TypeRow::default()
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
