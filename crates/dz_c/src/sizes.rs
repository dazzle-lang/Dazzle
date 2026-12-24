//! How big a Dazzle type is, and where its fields are, as the C output lays it out (T-0071):
//! what the editor shows on hover.
//!
//! Dazzle has no layout model of its own (spec §5.5): `T::size` is C's `sizeof` of the C the
//! output writes. So the editor asks the generator for that C, the definitions [`Gen::c_ty`]
//! writes for the type and everything it holds, and lays them out by C's rule: each field at
//! the next multiple of its alignment, the whole rounded up to the largest. A struct an
//! imported header declares is laid out as the compiler that read the header said
//! (`dz_cppimport::Layout`). What the reader does not know, it does not guess: a type it
//! cannot lay out has no layout.
//!
//! The reader is checked against C compilers by `crates/dz/tests/sizes.rs`, which lays out
//! every type of a generated program and asserts each size, alignment and offset in C.

use std::collections::HashMap;

use dz_hir::ty::Ty;

use crate::Gen;

/// A C type's size and alignment, in bytes, and where each of its fields starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub size: u64,
    pub align: u64,
    /// The fields as C names them, a struct's in order, with their offsets and sizes. The C
    /// output's own are there too: an allocator's table, `dz_vt`.
    pub fields: Vec<FieldAt>,
}

impl Layout {
    /// The field a Dazzle struct calls `name`, which C calls by the output's name for it.
    pub fn field(&self, name: &str) -> Option<&FieldAt> {
        let c = crate::names::field(name);
        self.fields.iter().find(|f| f.name == c)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldAt {
    pub name: String,
    pub offset: u64,
    pub size: u64,
}

/// What a target's C makes of its scalar types.
#[derive(Debug, Clone, Copy)]
pub struct Target {
    pub pointer: u64,
    /// `long`: a pointer's size on Linux and macOS, four bytes on Windows.
    pub long: u64,
    /// The most an 8-byte scalar is aligned to: 4 on 32-bit x86, 8 elsewhere.
    pub wide_align: u64,
}

impl Target {
    /// The machine `dz` runs on.
    pub fn host() -> Target {
        let pointer = std::mem::size_of::<usize>() as u64;
        let long = if cfg!(windows) { 4 } else { pointer };
        let wide_align = std::mem::align_of::<u64>() as u64;
        Target { pointer, long, wide_align }
    }
}

/// The layout of `ty` as the C output writes it, for `target`. `None` for a type with no C of
/// its own (`void`, a type parameter) or one the reader cannot lay out.
#[allow(clippy::too_many_arguments)]
pub fn layout_of(
    ws: &dz_project::Workspace,
    res: &dz_resolve::Resolution,
    table: &dz_check::TypeTable,
    hir: &dz_hir::Hir,
    mono: &dz_mono::Mono,
    map: &dz_span::SourceMap,
    placements: Option<&dz_flow::placement::Placements>,
    ty: &Ty,
    target: Target,
) -> Option<Layout> {
    if matches!(ty, Ty::Void | Ty::Never) || has_params(ty) {
        return None;
    }
    let mut g = Gen::new(ws, res, table, hir, mono, map, placements);
    let name = g.c_ty(ty);
    g.define_pending();
    if !g.unsupported.is_empty() {
        return None;
    }
    let mut reader = Reader::new(target);
    reader.foreign(ws);
    for def in g.types.defs.values() {
        reader.read(&def.def);
    }
    // The C type as a declaration reads it: `app_Sprite*` is a pointer, not a name.
    let mut tokens = Vec::new();
    lex(&format!("{name} x"), &mut tokens);
    let (ty, _) = declarator(&tokens)?;
    reader.of(&ty, 0)
}

/// Whether `ty` names a type parameter or `Self` anywhere, which has no C until it is
/// instantiated.
fn has_params(ty: &Ty) -> bool {
    ty.has_params() || ty.mentions_self()
}

/// C type definitions, read from the text the C output writes, and laid out.
pub struct Reader {
    target: Target,
    /// Each definition by name: a struct or union's fields, or what a `typedef` names.
    defs: HashMap<String, Def>,
    /// What an imported header lays out, by the names C knows it by.
    known: HashMap<String, Layout>,
    /// Inside `#pragma pack(push, 1)`.
    packed: bool,
}

#[derive(Debug, Clone)]
enum Def {
    Record { union: bool, packed: bool, fields: Vec<Decl> },
    Alias(CTy),
}

/// A declaration inside a struct: its type, its name, and an `_Alignas`.
#[derive(Debug, Clone)]
struct Decl {
    ty: CTy,
    name: String,
    align_as: Option<u64>,
}

#[derive(Debug, Clone)]
enum CTy {
    /// A pointer of any kind, a function pointer included.
    Pointer,
    /// A type by its name: a scalar, or a struct, union or typedef defined elsewhere.
    Named(String),
    Array(Box<CTy>, u64),
    /// A struct or union written in place, as the C output writes a union's variants.
    Inline {
        union: bool,
        fields: Vec<Decl>,
    },
}

impl Reader {
    pub fn new(target: Target) -> Reader {
        let mut known = HashMap::new();
        let p = target.pointer;
        // The runtime's own types (`runtime.rs`'s header), which the definitions name.
        let two_words = |a: &str, b: &str| Layout {
            size: 2 * p,
            align: p,
            fields: vec![
                FieldAt { name: a.into(), offset: 0, size: p },
                FieldAt { name: b.into(), offset: p, size: p },
            ],
        };
        known.insert("dz_str".to_owned(), two_words("ptr", "len"));
        known.insert("dz_view_fn".to_owned(), two_words("code", "env"));
        Reader { target, defs: HashMap::new(), known, packed: false }
    }

    /// The structs every imported C header declares, by the names C knows them by: `struct
    /// Name`, and `Name` where a `typedef` names it (`Gen::foreign_c_name`).
    pub fn foreign(&mut self, ws: &dz_project::Workspace) {
        for m in ws.modules() {
            let Some(foreign) = &m.foreign else { continue };
            for (cpp, l) in &foreign.header.layouts {
                let names = match cpp.strip_prefix("::") {
                    Some(name) if name.contains("::") || name.contains('<') => continue,
                    Some(name) => {
                        vec![name.to_owned(), format!("struct {name}"), format!("union {name}")]
                    }
                    None => crate::types::c_struct_name(&foreign.header, cpp).into_iter().collect(),
                };
                let layout = Layout {
                    size: l.size,
                    align: l.align,
                    fields: (l.fields.iter())
                        .filter(|f| f.bits == 0)
                        .map(|f| FieldAt {
                            name: f.name.clone(),
                            offset: f.offset_bits / 8,
                            size: f.size,
                        })
                        .collect(),
                };
                for c in names {
                    self.known.entry(c).or_insert_with(|| layout.clone());
                }
            }
        }
    }

    /// Reads every definition in `text`, C as the output writes it: structs, unions and
    /// `typedef`s; whatever else is there, functions, constants, prototypes and the
    /// preprocessor's lines but `#pragma pack`, is passed over.
    pub fn read(&mut self, text: &str) {
        let tokens = self.tokens(text);
        let mut i = 0;
        while i < tokens.len() {
            i = self.statement(&tokens, i);
        }
    }

    /// The text's tokens, with `#pragma pack` kept as two of its own.
    fn tokens(&self, text: &str) -> Vec<Tok> {
        let mut out = Vec::new();
        let mut lines = text.lines();
        while let Some(line) = lines.next() {
            let t = line.trim_start();
            if let Some(directive) = t.strip_prefix('#') {
                let d: String = directive.chars().filter(|c| !c.is_whitespace()).collect();
                if d.starts_with("pragmapack(push,1)") || d == "pragmapack(1)" {
                    out.push(Tok::PackOn);
                } else if d.starts_with("pragmapack(pop)") || d == "pragmapack()" {
                    out.push(Tok::PackOff);
                }
                // A directive continued on the next line.
                let mut last = line;
                while last.trim_end().ends_with('\\') {
                    match lines.next() {
                        Some(l) => last = l,
                        None => break,
                    }
                }
                continue;
            }
            lex(line, &mut out);
        }
        out
    }

    /// One top-level statement from `i`, read if it defines a type; the index after it.
    fn statement(&mut self, t: &[Tok], i: usize) -> usize {
        match &t[i] {
            Tok::PackOn => {
                self.packed = true;
                return i + 1;
            }
            Tok::PackOff => {
                self.packed = false;
                return i + 1;
            }
            Tok::Punct(';') => return i + 1,
            _ => {}
        }
        if t[i].is("typedef") {
            return self.typedef(t, i + 1);
        }
        if (t[i].is("struct") || t[i].is("union")) && t.get(i + 2).is_some_and(|x| x.is_punct('{'))
        {
            if let Some(Tok::Word(name)) = t.get(i + 1) {
                let union = t[i].is("union");
                let (fields, after) = self.fields(t, i + 3);
                self.define(name.clone(), union, fields);
                return skip_to_semicolon(t, after);
            }
        }
        skip_statement(t, i)
    }

    fn define(&mut self, name: String, union: bool, fields: Option<Vec<Decl>>) {
        if let Some(fields) = fields {
            self.defs.insert(name, Def::Record { union, packed: self.packed, fields });
        }
    }

    /// A `typedef` from `i`, after the word: `typedef struct X X;`, which defines nothing,
    /// `typedef struct X { … } Y;`, an alias, or a function pointer.
    fn typedef(&mut self, t: &[Tok], i: usize) -> usize {
        if (t.get(i).is_some_and(|x| x.is("struct") || x.is("union")))
            && t.get(i + 2).is_some_and(|x| x.is_punct('{'))
        {
            let union = t[i].is("union");
            let (fields, after) = self.fields(t, i + 3);
            // `} Y;`, and the tag `X` too.
            if let (Some(Tok::Word(alias)), Some(fields)) = (t.get(after), &fields) {
                self.define(alias.clone(), union, Some(fields.clone()));
            }
            if let Some(Tok::Word(tag)) = t.get(i + 1) {
                self.define(tag.clone(), union, fields);
            }
            return skip_to_semicolon(t, after);
        }
        let end = skip_to_semicolon(t, i);
        let words = &t[i..end.saturating_sub(1).max(i)];
        if let Some((ty, name)) = declarator(words) {
            // `typedef struct X X;` names what it is.
            if !matches!(&ty, CTy::Named(n) if *n == format!("struct {name}") || *n == format!("union {name}"))
            {
                self.defs.insert(name, Def::Alias(ty));
            }
        }
        end
    }

    /// A struct's or union's fields from `i`, just after its `{`, to its `}`; and the index
    /// after the `}`. `None` for fields the reader cannot read.
    fn fields(&self, t: &[Tok], mut i: usize) -> (Option<Vec<Decl>>, usize) {
        let mut out = Vec::new();
        let mut ok = true;
        loop {
            match t.get(i) {
                None => return (None, i),
                Some(x) if x.is_punct('}') => return (ok.then_some(out), i + 1),
                _ => {}
            }
            // `_Alignas(N)` before a field.
            let mut align_as = None;
            if t[i].is("_Alignas") {
                if let (Some(Tok::Num(n)), Some(_)) = (t.get(i + 2), t.get(i + 3)) {
                    align_as = Some(*n);
                }
                i += 4;
            }
            // A struct or union written in place, then its name.
            if (t.get(i).is_some_and(|x| x.is("struct") || x.is("union")))
                && t.get(i + 1).is_some_and(|x| x.is_punct('{'))
            {
                let union = t[i].is("union");
                let (inner, after) = self.fields(t, i + 2);
                let end = skip_to_semicolon(t, after);
                match (inner, t.get(after)) {
                    (Some(fields), Some(Tok::Word(name))) => out.push(Decl {
                        ty: CTy::Inline { union, fields },
                        name: name.clone(),
                        align_as,
                    }),
                    _ => ok = false,
                }
                i = end;
                continue;
            }
            let end = skip_to_semicolon(t, i);
            match declarator(&t[i..end - 1]) {
                Some((ty, name)) => out.push(Decl { ty, name, align_as }),
                None => ok = false,
            }
            i = end;
        }
    }

    /// The layout of the C type named `name`: a scalar, a definition read, or one the header
    /// gave.
    pub fn layout(&self, name: &str) -> Option<Layout> {
        self.layout_in(name, 0)
    }

    fn layout_in(&self, name: &str, depth: u32) -> Option<Layout> {
        if depth > 64 {
            return None;
        }
        if let Some((size, align)) = self.scalar(name) {
            return Some(Layout { size, align, fields: Vec::new() });
        }
        if let Some(l) = self.known.get(name) {
            return Some(l.clone());
        }
        let bare = name.strip_prefix("struct ").or_else(|| name.strip_prefix("union "));
        match self.defs.get(bare.unwrap_or(name)) {
            Some(Def::Alias(ty)) => self.of(ty, depth + 1),
            Some(Def::Record { union, packed, fields }) => {
                self.record(*union, *packed, fields, depth + 1)
            }
            None => bare.and_then(|b| self.known.get(b).cloned()),
        }
    }

    fn of(&self, ty: &CTy, depth: u32) -> Option<Layout> {
        match ty {
            CTy::Pointer => {
                let p = self.target.pointer;
                Some(Layout { size: p, align: p, fields: Vec::new() })
            }
            CTy::Named(n) => self.layout_in(n, depth),
            CTy::Array(elem, n) => {
                let e = self.of(elem, depth)?;
                Some(Layout { size: e.size * n, align: e.align, fields: Vec::new() })
            }
            CTy::Inline { union, fields } => self.record(*union, false, fields, depth),
        }
    }

    fn record(&self, union: bool, packed: bool, fields: &[Decl], depth: u32) -> Option<Layout> {
        let (mut end, mut align) = (0u64, 1u64);
        let mut out = Vec::new();
        for f in fields {
            let l = self.of(&f.ty, depth)?;
            let natural = if packed { 1 } else { l.align };
            let a = f.align_as.map_or(natural, |n| n.max(natural));
            let offset = if union { 0 } else { round_up(end, a) };
            out.push(FieldAt { name: f.name.clone(), offset, size: l.size });
            end = if union { end.max(l.size) } else { offset + l.size };
            align = align.max(a);
        }
        Some(Layout { size: round_up(end, align), align, fields: out })
    }

    /// C's scalar types, as the output and the runtime's header spell them.
    fn scalar(&self, name: &str) -> Option<(u64, u64)> {
        let p = self.target.pointer;
        let wide = |size: u64| (size, size.min(self.target.wide_align));
        Some(match name {
            "bool" | "_Bool" | "char" | "signed char" | "unsigned char" | "int8_t" | "uint8_t" => {
                (1, 1)
            }
            "short" | "unsigned short" | "int16_t" | "uint16_t" => (2, 2),
            "int" | "unsigned" | "unsigned int" | "int32_t" | "uint32_t" | "float" => (4, 4),
            "int64_t" | "uint64_t" | "long long" | "unsigned long long" | "double" => wide(8),
            "long" | "unsigned long" => wide(self.target.long),
            "size_t" | "ptrdiff_t" | "intptr_t" | "uintptr_t" => (p, p),
            _ => return None,
        })
    }
}

fn round_up(n: u64, to: u64) -> u64 {
    n.div_ceil(to.max(1)) * to.max(1)
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Word(String),
    Num(u64),
    Punct(char),
    PackOn,
    PackOff,
}

impl Tok {
    fn is(&self, w: &str) -> bool {
        matches!(self, Tok::Word(x) if x == w)
    }

    fn is_punct(&self, c: char) -> bool {
        matches!(self, Tok::Punct(x) if *x == c)
    }
}

/// One line's tokens; a string or character literal, which the C output writes only in a
/// constant or a body, is passed over.
fn lex(line: &str, out: &mut Vec<Tok>) {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i] as char;
        if c == '/' && b.get(i + 1) == Some(&b'/') {
            return;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            // `__typeof__((…)->u)`, a struct C has no name for, is one word.
            if &line[s..i] == "__typeof__" {
                let mut depth = 0;
                while i < b.len() {
                    depth += i32::from(b[i] == b'(') - i32::from(b[i] == b')');
                    i += 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
            out.push(Tok::Word(line[s..i].to_owned()));
            continue;
        }
        if c.is_ascii_digit() {
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric()) {
                i += 1;
            }
            let digits: String = line[s..i].chars().take_while(char::is_ascii_digit).collect();
            out.push(Tok::Num(digits.parse().unwrap_or(0)));
            continue;
        }
        if c == '"' || c == '\'' {
            i += 1;
            while i < b.len() && b[i] as char != c {
                i += if b[i] == b'\\' { 2 } else { 1 };
            }
            i += 1;
            out.push(Tok::Punct('"'));
            continue;
        }
        if !c.is_whitespace() {
            out.push(Tok::Punct(c));
        }
        i += 1;
    }
}

/// The index after the `;` that ends the statement at `i`, past any braces and parentheses.
fn skip_to_semicolon(t: &[Tok], mut i: usize) -> usize {
    let mut depth = 0i32;
    while i < t.len() {
        match t[i] {
            Tok::Punct('{' | '(' | '[') => depth += 1,
            Tok::Punct('}' | ')' | ']') => depth -= 1,
            Tok::Punct(';') if depth <= 0 => return i + 1,
            _ => {}
        }
        i += 1;
    }
    i
}

/// The index after a statement that defines no type: a prototype or a constant ends at its
/// `;`, a function at the `}` closing its body.
fn skip_statement(t: &[Tok], mut i: usize) -> usize {
    let mut depth = 0i32;
    let mut saw_eq = false;
    while i < t.len() {
        match t[i] {
            Tok::Punct('(' | '[') => depth += 1,
            Tok::Punct(')' | ']') => depth -= 1,
            Tok::Punct('=') if depth == 0 => saw_eq = true,
            Tok::Punct(';') if depth == 0 => return i + 1,
            Tok::Punct('{') if depth == 0 => {
                let mut braces = 0i32;
                while i < t.len() {
                    match t[i] {
                        Tok::Punct('{') => braces += 1,
                        Tok::Punct('}') => {
                            braces -= 1;
                            if braces == 0 {
                                // An initialiser goes on to its `;`; a body ends here.
                                return if saw_eq { skip_to_semicolon(t, i + 1) } else { i + 1 };
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
                return i;
            }
            _ => {}
        }
        i += 1;
    }
    i
}

/// A declaration's type and name, from its tokens without the `;`: `const uint8_t* ptr`,
/// `int64_t v[4]`, `void (*code)(void)`, `struct Foo f`. `None` for one the reader cannot
/// read, as one with several names.
fn declarator(t: &[Tok]) -> Option<(CTy, String)> {
    // A function pointer: `R (*name)(…)`.
    if let Some(at) = t.windows(2).position(|w| w[0].is_punct('(') && w[1].is_punct('*')) {
        if let Some(Tok::Word(name)) = t.get(at + 2) {
            return Some((CTy::Pointer, name.clone()));
        }
        return None;
    }
    if t.iter().any(|x| x.is_punct(',') || x.is_punct(':') || x.is_punct('(')) {
        return None;
    }
    // Array lengths after the name, innermost last.
    let mut end = t.len();
    let mut lens = Vec::new();
    while end >= 3 && t[end - 1].is_punct(']') {
        let Tok::Num(n) = t[end - 2] else { return None };
        if !t[end - 3].is_punct('[') {
            return None;
        }
        lens.push(n);
        end -= 3;
    }
    let Some(Tok::Word(name)) = t.get(end.checked_sub(1)?) else { return None };
    let ty_toks = &t[..end - 1];
    let pointer = ty_toks.iter().any(|x| x.is_punct('*'));
    let words: Vec<&str> = ty_toks
        .iter()
        .filter_map(|x| match x {
            Tok::Word(w) if w != "const" && w != "volatile" => Some(w.as_str()),
            _ => None,
        })
        .collect();
    if words.is_empty() {
        return None;
    }
    let mut ty = if pointer { CTy::Pointer } else { CTy::Named(words.join(" ")) };
    for n in lens.into_iter().rev() {
        ty = CTy::Array(Box::new(ty), n);
    }
    Some((ty, name.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const T64: Target = Target { pointer: 8, long: 8, wide_align: 8 };

    fn laid(text: &str, name: &str) -> Layout {
        let mut r = Reader::new(T64);
        r.read(text);
        r.layout(name).unwrap_or_else(|| panic!("no layout for {name}"))
    }

    fn offsets(l: &Layout) -> Vec<(&str, u64)> {
        l.fields.iter().map(|f| (f.name.as_str(), f.offset)).collect()
    }

    #[test]
    fn a_struct_puts_each_field_at_its_alignment() {
        let l =
            laid("struct app_P {\n    uint8_t a;\n    int64_t b;\n    uint16_t c;\n};\n", "app_P");
        assert_eq!((l.size, l.align), (24, 8));
        assert_eq!(offsets(&l), [("a", 0), ("b", 8), ("c", 16)]);
    }

    #[test]
    fn a_union_holds_its_variants_at_its_start() {
        let text = "struct app_V_v0 { int64_t x; };\nstruct app_V {\n    uint32_t tag;\n    union {\n        app_V_v0 v0;\n        char unused;\n    } u;\n};\n";
        let l = laid(text, "app_V");
        assert_eq!((l.size, l.align), (16, 8));
        assert_eq!(offsets(&l), [("tag", 0), ("u", 8)]);
    }

    #[test]
    fn typedefs_pointers_arrays_and_the_runtime_types() {
        let text = "typedef struct opt_i32 opt_i32;\nstruct opt_i32 { bool has; int32_t value; };\nstatic inline DZ_UNUSED opt_i32 dz_none__opt_i32(void) { opt_i32 o; o.has = false; return o; }\ntypedef int64_t (*fn1_i64_i64)(int64_t);\nstruct arr3_u8 { uint8_t v[3]; };\nstruct app_S { dz_str name; const void* dz_vt; arr3_u8 bytes; fn1_i64_i64 f; opt_i32 o; };\n";
        let l = laid(text, "app_S");
        assert_eq!(offsets(&l), [("name", 0), ("dz_vt", 16), ("bytes", 24), ("f", 32), ("o", 40)]);
        assert_eq!((l.size, l.align), (48, 8));
    }

    #[test]
    fn a_packed_struct_and_an_aligned_field() {
        let text = "#pragma pack(push, 1)\nstruct app_K {\n    uint8_t a;\n    int32_t b;\n};\n#pragma pack(pop)\nstruct app_M {\n    _Alignas(16) unsigned char dzw_pad0[4];\n};\n";
        let k = laid(text, "app_K");
        assert_eq!((k.size, k.align, offsets(&k)), (5, 1, vec![("a", 0), ("b", 1)]));
        let m = laid(text, "app_M");
        assert_eq!((m.size, m.align), (16, 16));
    }

    #[test]
    fn what_it_cannot_read_has_no_layout() {
        let mut r = Reader::new(T64);
        r.read("struct app_X { struct Unknown u; };\n");
        assert_eq!(r.layout("app_X"), None);
    }
}
