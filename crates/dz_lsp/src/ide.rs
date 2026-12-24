//! Editor queries: hover, go to definition, references and rename, completion, signature
//! help, inlay hints, the outline, workspace symbols, formatting.
//!
//! Everything here is a pure function of an [`Analysis`] (or of one file's text) and a
//! position, with no protocol types in sight, so each query is tested directly against a
//! real program rather than through a client.
//!
//! The typed tree does the heavy lifting. Every expression already knows its type and what
//! it names — a [`LocalId`], a [`SymbolId`], a field index — so "what is under the cursor"
//! is a search for the innermost expression there, not a second resolver (spec §17.1).
//! Names outside bodies (a type in a signature, an import) have no expression, and fall
//! back to the lookup name resolution itself uses, so the two cannot disagree.
//!
//! The server analyses in [`dz_driver::Mode::Editor`], so a tree, symbols and types exist
//! even while the buffer has a syntax error; the queries simply see less of the program.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use dz_ast::{
    CfgElse, CfgIf, Field, FnDecl, Ident, Item, ItemKind, Member, MemberKind, SourceFileAst, Type,
    TypeKind, Vis, FORMAT_MACROS, INTRINSICS,
};
use dz_check::{type_name, type_name_in_file, FieldSig, FnSig, ItemSig, TypeTable, VariantSig};
use dz_diag::Diagnostics;
use dz_driver::Analysis;
use dz_flow::placement::{Decision, Site};
use dz_flow::ties::BodyKillsCache;
use dz_hir::ty::Ty;
use dz_hir::{
    BlockId, Body, BodyOwner, Callee, ExprId, ExprKind, Hir, Local, LocalId, LocalKind, OrClause,
    StmtKind,
};
use dz_lex::{Comment, Token, TokenKind};
use dz_project::ModuleId;
use dz_resolve::{
    MemberSort, Resolution, SymbolId, SymbolKind, BUILTIN_FNS, BUILTIN_TYPES, TYPE_QUERIES,
};
use dz_span::{FileId, SourceMap, Span};

mod api;
mod context;
mod index;
pub use api::{api_modules, ApiItem, ApiModule};

// ---------------------------------------------------------------------------
// one file on its own
// ---------------------------------------------------------------------------

/// One buffer, lexed and parsed without a project — enough for the outline and formatting,
/// which must work on files no manifest lists.
pub struct Parsed {
    pub map: SourceMap,
    pub file: FileId,
    pub ast: SourceFileAst,
    pub comments: Vec<Comment>,
    pub diagnostics: Diagnostics,
}

pub fn parse(path: &Path, text: &str) -> Parsed {
    let mut map = SourceMap::new();
    let file = map.add(path.to_owned(), text.to_owned());
    let lexed = dz_lex::lex(file, text);
    let parsed = dz_parse::parse(file, text, &lexed.tokens);
    let mut diagnostics = lexed.diagnostics;
    diagnostics.extend(parsed.diagnostics);
    diagnostics.sort_by_position();
    Parsed { map, file, ast: parsed.ast, comments: lexed.comments, diagnostics }
}

/// The formatted text, or `None` when the source has syntax errors: formatting it would drop
/// whatever did not parse (invariant 10). `None` too where the formatter would change more
/// than the layout, a fault of its own.
pub fn format(parsed: &Parsed) -> Option<String> {
    if parsed.diagnostics.has_errors() {
        return None;
    }
    // In the project's own `[fmt]`, as `dz fmt` lays it out, so saving in the editor and
    // running `dz fmt` agree; a wrong table is `dz check`'s to report (D-0133).
    let file = parsed.map.get(parsed.file);
    let mut map = dz_span::SourceMap::new();
    let mut diags = dz_diag::Diagnostics::default();
    let cfg = dz_project::fmt_config_near(file.path(), &mut map, &mut diags);
    let style = if diags.has_errors() {
        dz_fmt::Style::default()
    } else {
        dz_fmt::Style { max_width: cfg.max_width, compact_arms: cfg.compact_arms }
    };
    dz_fmt::format_checked(file, &parsed.ast, &parsed.comments, style).ok()
}

/// A standard-library pseudo-path (`<std>/text/string.dz`) names nothing an editor can open or
/// change.
fn is_pseudo(path: &Path) -> bool {
    path.to_string_lossy().starts_with('<')
}

/// The embedded file at `pseudo` (`<std>/math/vec3.dz`) that the analysis parsed and checked, if
/// this build includes it. Looked up through the parsed files, not the source map: the map
/// may hold an embedded text more than once, and only one of those ids has a tree,
/// declarations and bodies.
pub fn embedded_file(a: &Analysis, pseudo: &str) -> Option<FileId> {
    a.files
        .values()
        .flatten()
        .map(|f| f.file)
        .find(|&f| a.map.get(f).path().to_string_lossy().replace('\\', "/") == pseudo)
}

/// The links in the manifest at `manifest`, in the manifest's file: a recipe's
/// `import = ["raylib.h"]` to the header the include search found, a `cpp = "raylib"` to the
/// same header, and a `path` to the dependency's manifest (spec §17.4). Each with a tooltip.
pub fn manifest_links(a: &Analysis, manifest: &Path) -> Vec<(FileId, Span, PathBuf, String)> {
    let Some(ws) = a.ws.as_ref() else { return Vec::new() };
    let same = |p: &Path| match (p.canonicalize(), manifest.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => p == manifest,
    };
    let header_of = |recipe: &str| {
        ws.modules().find(|m| m.name == recipe).and_then(|m| m.foreign.as_ref()).map(|f| &f.header)
    };
    let mut out = Vec::new();
    for m in ws.modules().filter(|m| m.foreign.is_none() && !m.embedded && same(&m.manifest_path)) {
        for d in m.deps.iter().filter(|d| !d.implicit && d.source_span != Span::DUMMY) {
            let target = ws.module(d.module);
            if target.embedded {
                continue;
            }
            match &target.foreign {
                Some(f) => out.push((
                    m.manifest,
                    d.source_span,
                    f.header.path.clone(),
                    format!("the header `{}`", f.header.requested.join("`, `")),
                )),
                None => out.push((
                    m.manifest,
                    d.source_span,
                    target.manifest_path.clone(),
                    format!("module `{}`", target.name),
                )),
            }
        }
        for lib in &m.cpp.libs {
            let Some(header) = header_of(&lib.name) else { continue };
            for (name, span) in &lib.import {
                // Each entry to the file the include search found for it.
                let Some(i) = header.requested.iter().position(|r| r == name) else { continue };
                let Some(path) = header.paths.get(i) else { continue };
                out.push((m.manifest, *span, path.clone(), format!("the header `{name}`")));
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// declarations: the outline, and what hover shows
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DeclKind {
    Function,
    Method,
    Ctor,
    Struct,
    Union,
    Enum,
    Trait,
    Impl,
    Const,
    Macro,
    Field,
    Variant,
    TypeAlias,
}

/// A declaration as the user wrote it.
#[derive(Clone, Debug)]
pub struct Decl {
    pub name: String,
    pub kind: DeclKind,
    pub name_span: Span,
    pub span: Span,
    /// The declaration's source up to its body, on one line: `pub fn at(&self, i: usize) -> ^T`.
    /// Quoted from the source rather than rebuilt from types, so hover shows exactly what
    /// was written (principle 4, §1).
    pub header: String,
    /// The `///` comment above it, markers removed.
    pub docs: String,
    /// For an `impl`: the type it is for, and the trait it implements, by name.
    pub impl_for: Option<String>,
    pub impl_trait: Option<String>,
    pub children: Vec<Decl>,
}

impl Decl {
    fn new(kind: DeclKind, name: &Ident, span: Span, header: String, docs: String) -> Decl {
        Decl {
            name: name.name.clone(),
            kind,
            name_span: name.span,
            span,
            header,
            docs,
            impl_for: None,
            impl_trait: None,
            children: Vec::new(),
        }
    }
}

/// Every declaration in a file, members nested under their type.
pub fn decls(text: &str, ast: &SourceFileAst) -> Vec<Decl> {
    let mut items = Vec::new();
    for item in &ast.items {
        every_branch(
            item,
            &|i: &Item| match &i.kind {
                ItemKind::CfgIf(c) => Some(c),
                _ => None,
            },
            &mut items,
        );
    }
    items.into_iter().filter_map(|item| item_decl(text, item)).collect()
}

/// A declaration, or — for an `#if` — the declarations in every one of its branches, so the
/// outline shows what the file says whichever flags are set (spec §12.10).
fn every_branch<'a, T>(
    x: &'a T,
    cfg: &dyn Fn(&'a T) -> Option<&'a CfgIf<T>>,
    out: &mut Vec<&'a T>,
) {
    let Some(c) = cfg(x) else {
        out.push(x);
        return;
    };
    let mut next = Some(c);
    while let Some(c) = next {
        for y in &c.then {
            every_branch(y, cfg, out);
        }
        next = match &c.otherwise {
            Some(CfgElse::If(n)) => Some(n),
            Some(CfgElse::Else { items, .. }) => {
                for y in items {
                    every_branch(y, cfg, out);
                }
                None
            }
            None => None,
        };
    }
}

fn item_decl(text: &str, item: &Item) -> Option<Decl> {
    let docs = doc_text(text, &item.docs);
    let mut d = match &item.kind {
        // Expanded by `decls` before it gets here.
        ItemKind::CfgIf(_) => return None,
        ItemKind::Fn(f) => fn_decl(text, f, DeclKind::Function, docs),
        ItemKind::Struct(s) => {
            let header = braced_header(text, s.span, s.name.span);
            let mut d = Decl::new(DeclKind::Struct, &s.name, s.span, header, docs);
            d.children = members(text, &s.members);
            d
        }
        ItemKind::Union(u) => {
            let header = braced_header(text, u.span, u.name.span);
            let mut d = Decl::new(DeclKind::Union, &u.name, u.span, header, docs);
            d.children = u
                .variants
                .iter()
                .map(|v| {
                    let header = self::header(text, v.name.span.start, v.span.end);
                    let mut vd = Decl::new(
                        DeclKind::Variant,
                        &v.name,
                        v.span,
                        header,
                        doc_text(text, &v.docs),
                    );
                    vd.children =
                        v.fields.iter().map(|f| field_decl(text, f, String::new())).collect();
                    vd
                })
                .collect();
            // Among the variants, as the union declares them (spec §7.5).
            d.children.extend(members(text, &u.methods));
            d.children.sort_by_key(|c| c.span.start);
            d
        }
        ItemKind::Enum(e) => {
            let header = braced_header(text, e.span, e.name.span);
            let mut d = Decl::new(DeclKind::Enum, &e.name, e.span, header, docs);
            d.children = e
                .variants
                .iter()
                .map(|v| {
                    let header = self::header(text, v.name.span.start, v.span.end);
                    Decl::new(DeclKind::Variant, &v.name, v.span, header, doc_text(text, &v.docs))
                })
                .collect();
            d
        }
        ItemKind::Trait(t) => {
            let header = braced_header(text, t.span, t.name.span);
            let mut d = Decl::new(DeclKind::Trait, &t.name, t.span, header, docs);
            d.children = members(text, &t.items);
            d
        }
        ItemKind::Impl(i) => {
            let head = header(text, i.span.start, brace_after(text, i.span, i.self_ty.span.end));
            let trait_name =
                i.trait_path.as_ref().and_then(|p| p.segments.last()).map(|s| s.name.name.clone());
            Decl {
                name: head.clone(),
                kind: DeclKind::Impl,
                name_span: i.trait_path.as_ref().map_or(i.self_ty.span, |p| p.span),
                span: i.span,
                header: head,
                docs,
                impl_for: type_base(&i.self_ty),
                impl_trait: trait_name,
                children: members(text, &i.items),
            }
        }
        ItemKind::Const(c) => {
            let header = capped(header(text, c.span.start, c.span.end));
            Decl::new(DeclKind::Const, &c.name, c.span, header, docs)
        }
        ItemKind::Static(st) => {
            let header = capped(header(text, st.span.start, st.span.end));
            Decl::new(DeclKind::Const, &st.name, st.span, header, docs)
        }
        ItemKind::Macro(m) => {
            let header = header(text, m.span.start, m.body.start);
            Decl::new(DeclKind::Macro, &m.name, m.span, header, docs)
        }
        ItemKind::MacroInvocation(_) | ItemKind::Error => return None,
    };
    with_vis(&mut d, item.vis);
    Some(d)
}

fn members(text: &str, members: &[Member]) -> Vec<Decl> {
    let mut all = Vec::new();
    // A method copied in from an `impl World { … }` block is in that block's outline, in its
    // own file, and not in the struct's (spec §7.3, D-0139).
    for m in members.iter().filter(|m| m.file.is_none()) {
        every_branch(
            m,
            &|x: &Member| match &x.kind {
                MemberKind::CfgIf(c) => Some(c),
                _ => None,
            },
            &mut all,
        );
    }
    all.into_iter()
        .filter_map(|m| {
            let docs = doc_text(text, &m.docs);
            let mut d = match &m.kind {
                // Expanded above.
                MemberKind::CfgIf(_) => return None,
                MemberKind::Field(f) => field_decl(text, f, docs),
                MemberKind::Fn(f) => fn_decl(text, f, DeclKind::Method, docs),
                MemberKind::Ctor(f) => fn_decl(text, f, DeclKind::Ctor, docs),
                MemberKind::TypeAlias { name, .. } => {
                    let header = header(text, m.span.start, m.span.end);
                    Decl::new(DeclKind::TypeAlias, name, m.span, header, docs)
                }
                MemberKind::Const(c) => {
                    let header = capped(header(text, c.span.start, c.span.end));
                    Decl::new(DeclKind::Const, &c.name, c.span, header, docs)
                }
                // Not in the outline yet: what `dz` shows for ties is open (T-0107).
                MemberKind::Tie(_) | MemberKind::Error => return None,
            };
            with_vis(&mut d, m.vis);
            Some(d)
        })
        .collect()
}

fn fn_decl(text: &str, f: &FnDecl, kind: DeclKind, docs: String) -> Decl {
    let end = f.body.as_ref().map_or(f.span.end, |b| b.span.start);
    Decl::new(kind, &f.name, f.span, header(text, f.span.start, end), docs)
}

fn field_decl(text: &str, f: &Field, docs: String) -> Decl {
    Decl::new(DeclKind::Field, &f.name, f.span, header(text, f.span.start, f.span.end), docs)
}

fn with_vis(d: &mut Decl, vis: Vis) {
    let prefix = match vis {
        Vis::Private => return,
        Vis::Protected => "protected ",
        Vis::Module => "pub(module) ",
        Vis::Public => "pub ",
    };
    if !d.header.starts_with("pub") && !d.header.starts_with("protected") {
        d.header.insert_str(0, prefix);
    }
}

/// The source between two offsets, whitespace collapsed onto one line.
fn header(text: &str, start: u32, end: u32) -> String {
    let src = text.get(start as usize..end.max(start) as usize).unwrap_or("");
    let line = src.split_whitespace().collect::<Vec<_>>().join(" ");
    line.trim_end_matches('{').trim_end().to_owned()
}

/// A type-like declaration's header: everything up to the `{` that opens its body.
fn braced_header(text: &str, span: Span, name: Span) -> String {
    header(text, span.start, brace_after(text, span, name.end))
}

fn brace_after(text: &str, span: Span, from: u32) -> u32 {
    text.get(from as usize..span.end as usize)
        .and_then(|s| s.find('{'))
        .map_or(span.end, |i| from + i as u32)
}

/// A constant's initialiser can be arbitrarily long; hover wants the gist.
fn capped(s: String) -> String {
    const MAX: usize = 160;
    if s.chars().count() <= MAX {
        return s;
    }
    let mut out: String = s.chars().take(MAX).collect();
    out.push_str(" …");
    out
}

fn doc_text(text: &str, docs: &[Span]) -> String {
    docs.iter()
        .map(|s| {
            let line = text.get(s.range()).unwrap_or("");
            let line = line.strip_prefix("///").unwrap_or(line);
            line.strip_prefix(' ').unwrap_or(line).trim_end()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `Buffer` for `Buffer<T>`, `&Buffer<T>` and `^Buffer<T>`: what an `impl` is for, by name.
fn type_base(t: &Type) -> Option<String> {
    match &t.kind {
        TypeKind::Path(p) => p.segments.last().map(|s| s.name.name.clone()),
        TypeKind::Ptr { inner, .. }
        | TypeKind::OwnPtr { inner, .. }
        | TypeKind::Ref { inner, .. } => type_base(inner),
        _ => None,
    }
}

fn code(s: &str) -> String {
    format!("```dazzle\n{s}\n```")
}

fn render(d: &Decl) -> String {
    let mut s = code(&d.header);
    if !d.docs.is_empty() {
        s.push_str("\n\n---\n\n");
        s.push_str(&doxygen(&d.docs));
    }
    s
}

/// A documentation comment as Markdown, understanding Doxygen's commands.
///
/// Dazzle writes `///` and C and C++ headers write whatever they like, but both use Doxygen
/// to say what a parameter is for and what a function returns — and an editor showing
/// `@param width the window width` verbatim is showing markup, not documentation. The
/// commands below are the ones that carry meaning worth laying out; anything else is passed
/// through untouched, so no comment is ever made worse by being rendered.
///
/// Both spellings of every command are accepted (`@param` and `\param`), as Doxygen does.
pub fn doxygen(docs: &str) -> String {
    let DocParts { body, params, returns } = doc_parts(docs);
    let mut out = body.join("\n").trim().to_owned();
    if !params.is_empty() {
        out.push_str("\n\n**Parameters**\n");
        for (name, desc) in &params {
            let desc = desc.trim();
            if desc.is_empty() {
                out.push_str(&format!("\n- `{name}`"));
            } else {
                out.push_str(&format!("\n- `{name}` — {desc}"));
            }
        }
    }
    if !returns.is_empty() {
        let text = returns.join(" ");
        out.push_str(&format!("\n\n**Returns** {}", text.trim()));
    }
    out.trim().to_owned()
}

/// What each `@param` of a documentation comment says, by parameter name: what signature
/// help shows beside the argument being typed (D-0171).
pub fn doxygen_params(docs: &str) -> Vec<(String, String)> {
    doc_parts(docs).params.into_iter().map(|(n, d)| (n, d.trim().to_owned())).collect()
}

/// A documentation comment read into its prose, its `@param`s and its `@return`s.
struct DocParts {
    body: Vec<String>,
    params: Vec<(String, String)>,
    returns: Vec<String>,
}

fn doc_parts(docs: &str) -> DocParts {
    let mut body: Vec<String> = Vec::new();
    let mut params: Vec<(String, String)> = Vec::new();
    let mut returns: Vec<String> = Vec::new();
    // Which list the following indented continuation lines belong to.
    enum At {
        Body,
        Param,
        Return,
    }
    let mut at = At::Body;
    let mut in_code = false;

    for line in docs.lines() {
        let t = line.trim_start();
        if in_code {
            if matches!(command(t), Some(("endcode" | "endverbatim", _))) {
                in_code = false;
                body.push("```".to_owned());
            } else {
                body.push(line.to_owned());
            }
            continue;
        }
        let Some((cmd, rest)) = command(t) else {
            // A continuation of whatever command came last.
            match (&at, t.is_empty()) {
                (_, true) => {
                    at = At::Body;
                    body.push(String::new());
                }
                (At::Param, _) => {
                    if let Some(last) = params.last_mut() {
                        last.1.push(' ');
                        last.1.push_str(t);
                    }
                }
                (At::Return, _) => {
                    if let Some(last) = returns.last_mut() {
                        last.push(' ');
                        last.push_str(t);
                    }
                }
                (At::Body, _) => body.push(line.to_owned()),
            }
            continue;
        };
        match cmd {
            // `@param[in] name description` — the direction is Doxygen's own bookkeeping.
            "param" => {
                let rest = rest.trim_start_matches('[').trim_start();
                let rest = match rest.find(']') {
                    Some(i) => rest[i + 1..].trim_start(),
                    None => rest,
                };
                let (name, desc) = split_word(rest);
                params.push((name.to_owned(), desc.to_owned()));
                at = At::Param;
            }
            "return" | "returns" | "result" => {
                returns.push(rest.to_owned());
                at = At::Return;
            }
            "brief" | "short" | "details" | "summary" => {
                body.push(rest.to_owned());
                at = At::Body;
            }
            "note" | "warning" | "remark" | "remarks" | "attention" | "since" | "deprecated" => {
                let label = format!("{}{}", cmd[..1].to_uppercase(), &cmd[1..]);
                body.push(format!("**{label}:** {rest}"));
                at = At::Body;
            }
            "see" | "sa" => {
                body.push(format!("**See:** {rest}"));
                at = At::Body;
            }
            "code" | "verbatim" => {
                in_code = true;
                body.push("```".to_owned());
            }
            // `@p name`, `@c thing`, `@a arg`: this word is code.
            "p" | "c" | "a" | "e" | "em" => {
                let (word, tail) = split_word(rest);
                body.push(format!("`{word}` {tail}").trim_end().to_owned());
            }
            _ => body.push(line.to_owned()),
        }
    }
    if in_code {
        body.push("```".to_owned());
    }
    DocParts { body, params, returns }
}

/// A Doxygen command at the start of a line, in either spelling, and what follows it.
fn command(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix('@').or_else(|| line.strip_prefix('\\'))?;
    let end = rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len());
    if end == 0 {
        return None;
    }
    Some((&rest[..end], rest[end..].trim_start()))
}

fn split_word(s: &str) -> (&str, &str) {
    match s.find(char::is_whitespace) {
        Some(i) => (&s[..i], s[i..].trim_start()),
        None => (s, ""),
    }
}

// ---------------------------------------------------------------------------
// what a name means
// ---------------------------------------------------------------------------

/// Hover and go-to-definition for one position.
pub struct Info {
    /// The name (or expression) the answer is about, to highlight.
    pub span: Span,
    pub definition: Option<(FileId, Span)>,
    /// Markdown.
    pub hover: Option<String>,
}

/// Something a name can refer to.
enum Ref<'a> {
    Local(&'a Body, LocalId),
    /// The field a `#for` names, by the loop's condition (spec §13.6).
    LoopField(&'a Body, ExprId),
    Symbol(SymbolId),
    /// A struct field, by declaration order.
    Field(SymbolId, usize),
    /// A field of a union variant's payload: union, variant, field.
    VariantField(SymbolId, usize, usize),
    /// A union or enum variant.
    Variant(SymbolId, usize),
    Ctor(SymbolId, usize),
    Method(SymbolId, String),
}

/// What the name under the cursor is: a declaration's own name, or a use of one.
enum Target<'a> {
    Decl(FileId, Decl),
    Ref(Ref<'a>),
}

enum Adt {
    Struct(SymbolId),
    Variant(SymbolId, usize),
}

/// The declaration a value's members come from, reaching through `&`, `^`, `own ^` and `?`
/// the way `.` does (spec §5.2).
fn adt_of(ty: &Ty) -> Option<Adt> {
    match ty {
        Ty::Named { sym, .. } => Some(Adt::Struct(*sym)),
        Ty::Variant(s, v, _) => Some(Adt::Variant(*s, *v)),
        Ty::Ref { inner, .. }
        | Ty::Ptr { inner, .. }
        | Ty::OwnPtr { inner, .. }
        | Ty::Optional(inner) => adt_of(inner),
        _ => None,
    }
}

fn peel(ty: &Ty) -> &Ty {
    match ty {
        Ty::Ref { inner, .. }
        | Ty::Ptr { inner, .. }
        | Ty::OwnPtr { inner, .. }
        | Ty::Optional(inner) => peel(inner),
        _ => ty,
    }
}

fn is_name(kind: TokenKind) -> bool {
    matches!(kind, TokenKind::Ident | TokenKind::SelfValue | TokenKind::SelfType)
}

fn name_token_at(tokens: &[Token], offset: u32) -> Option<usize> {
    tokens.iter().position(|t| is_name(t.kind) && t.span.start <= offset && offset <= t.span.end)
}

/// Hover and definition for the name (or expression) at `offset`.
pub fn info_at(a: &Analysis, file: FileId, offset: u32) -> Option<Info> {
    // `#machine` is the macro, not any of the code it wrote, which all points here too
    // (spec §12.6).
    if let Some(r) = a
        .expansions
        .iter()
        .find(|r| r.file == file && r.name_span.start <= offset && offset <= r.name_span.end)
    {
        return Some(Info {
            span: r.name_span,
            definition: Some((r.def_file, r.def_span)),
            hover: Some(code(&format!("macro {} -> {}", r.name, r.kind.name()))),
        });
    }
    let q = Query::new(a)?;
    let text = a.map.get(file).text();
    let tokens = dz_lex::lex(file, text).tokens;
    // `#profile` is the compiler's, declared nowhere, and stands for no value to give a type.
    if let Some(i) = name_token_at(&tokens, offset).filter(|i| *i > 0) {
        let (hash, name) = (&tokens[i - 1], &tokens[i]);
        if hash.kind == TokenKind::Hash && &text[name.span.range()] == "profile" {
            let about = "Runs the block, and in a build with `--profile` times it as a zone, by \
                         its name, in the report and on the trace (spec §16.7).";
            let shown = code("#profile(name: const &str) { … }");
            let hover = Some(format!("{shown}\n\n{about}"));
            return Some(Info { span: hash.span.to(name.span), definition: None, hover });
        }
    }
    let Some(i) = name_token_at(&tokens, offset) else {
        // Not on a name: say what type the expression here has.
        let (body, e) = q.exprs_at(file, offset).into_iter().next()?;
        let expr = body.expr(e);
        let site = sites_of(a, body).and_then(|sites| sites.iter().find(|s| s.call == e));
        let hover = Some(code(&type_name_in_file(q.res, file, &expr.ty)));
        return Some(Info {
            span: expr.span,
            definition: None,
            hover: with_note(with_memory(hover, site), captures(body, e)),
        });
    };
    if let Some(info) = module_info(&q, file, &tokens, text, i) {
        return Some(info);
    }
    let Some(target) = q.target_at(file, &tokens, text, i) else {
        // A name an imported header has and the import left out: why, as its error says
        // (T-0015). The error is the one place that worked out where it was looked for.
        let name = tokens[i].text(text);
        let said = dz_resolve::left_out_note(name, "");
        let note = a.diags.iter().filter(|d| d.primary_span() == Some((file, tokens[i].span)));
        let note = note
            .flat_map(|d| &d.notes)
            .filter_map(|n| n.strip_prefix("note: "))
            .find(|n| n.starts_with(&said));
        if let Some(note) = note {
            let hover = Some(note.to_owned());
            return Some(Info { span: tokens[i].span, definition: None, hover });
        }
        // A member of a type the language provides (`e.message` on an `Error`) has no
        // declaration to show or go to, but the checker still typed it.
        let ty = member_access(&q, file, &tokens, i)?;
        let name = tokens[i].text(text);
        return Some(Info {
            span: tokens[i].span,
            definition: None,
            hover: Some(code(&format!("{name}: {}", type_name_in_file(q.res, file, &ty)))),
        });
    };
    // Where the memory goes, for the variable an allocation initialises and for the call
    // that allocates (spec §14.6): shown on hover, not inline, so the code reads as written.
    let site = match &target {
        Target::Ref(Ref::Local(body, l)) => local_site(a, body, *l),
        _ => None,
    }
    .or_else(|| callee_site(a, file, text, tokens[i].span));
    let hover = with_memory(q.target_hover(&target), site);
    Some(Info {
        span: tokens[i].span,
        definition: q.target_definition(&target),
        hover: with_note(hover, staying_note(a, &q, &target)),
    })
}

// ---------------------------------------------------------------------------
// where memory goes, on hover
// ---------------------------------------------------------------------------

/// Where memory goes, when the project places it at all: `[build] regions = false` puts
/// every value on the heap, so there is nothing to say.
fn placed(a: &Analysis) -> Option<&dz_flow::placement::Placements> {
    let ws = a.ws.as_ref()?;
    if !ws.module(ws.root).build.regions {
        return None;
    }
    a.placements()
}

/// The allocations `body` makes and where each goes.
fn sites_of<'a>(a: &'a Analysis, body: &Body) -> Option<&'a [Site]> {
    Some(&placed(a)?.body(&body.owner)?.sites)
}

/// Which by-value parameters stay in the call, for a hover on a function or on one of its
/// parameters (T-0336): the function only reads, borrows, copies or drops what it is given
/// there, so a caller may build it in its own region (spec §14.6). Placement's own summary
/// ([`dz_flow::placement::Staying`]), not worked out again here, so the hover says what the
/// build does. A parameter the function keeps says nothing: its `sends`, its `in x@home`
/// result or its storing into `self` already says where it goes.
fn staying_note<'a>(a: &Analysis, q: &Query<'a>, target: &Target<'a>) -> Option<String> {
    let table = q.table?;
    let (body, only) = match target {
        Target::Ref(Ref::Local(body, l)) if body.local(*l).kind == LocalKind::Param => {
            (*body, Some(*l))
        }
        Target::Decl(_, d) if matches!(d.kind, DeclKind::Function | DeclKind::Method) => {
            (function_body(q, q.target_definition(target)?)?, None)
        }
        Target::Ref(Ref::Symbol(s)) if q.res.symbol(*s).kind == SymbolKind::Fn => {
            (function_body(q, q.target_definition(target)?)?, None)
        }
        Target::Ref(Ref::Method(..)) => (function_body(q, q.target_definition(target)?)?, None),
        _ => return None,
    };
    let lines: Vec<String> = placed(a)?
        .staying()
        .staying_locals(table, body)
        .into_iter()
        .filter(|l| only.is_none_or(|o| o == *l))
        .map(|l| {
            format!(
                "`{}`: stays in the call; what a caller passes keeps the caller's region",
                body.local(l).name
            )
        })
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n\n"))
}

/// The body of the function or method whose name is at `(file, name)`: the innermost one
/// whose declaration holds it.
fn function_body<'a>(q: &Query<'a>, (file, name): (FileId, Span)) -> Option<&'a Body> {
    q.hir?
        .bodies_and_closures()
        .map(|(_, b)| b)
        .filter(|b| {
            b.file == file
                && b.span.start <= name.start
                && name.end <= b.span.end
                && matches!(
                    b.owner,
                    BodyOwner::Fn(_) | BodyOwner::Method { .. } | BodyOwner::ImplMethod { .. }
                )
        })
        .min_by_key(|b| b.span.len())
}

/// What the closure at `e` captures, and how, for its hover (spec §7.8).
fn captures(body: &Body, e: ExprId) -> Option<String> {
    let ExprKind::Closure { index, .. } = &body.expr(e).kind else { return None };
    let c = body.closures.get(*index)?;
    let names: Vec<String> =
        c.params[..c.captures].iter().map(|l| capture_name(c.local(*l))).collect();
    Some(match names.is_empty() {
        true => "captures nothing".to_owned(),
        false => format!("captures {}", names.join(", ")),
    })
}

/// A capture as the closure holds it, `&total` or `&mut total`.
fn capture_name(l: &dz_hir::Local) -> String {
    match &l.ty {
        Ty::Ref { mutable: true, .. } => format!("`&mut {}`", l.name),
        _ => format!("`&{}`", l.name),
    }
}

/// `hover`, with `note` after it as a section of its own.
fn with_note(hover: Option<String>, note: Option<String>) -> Option<String> {
    let Some(note) = note else { return hover };
    Some(match hover {
        Some(h) => format!("{h}\n\n---\n\n{note}"),
        None => note,
    })
}

/// The allocation a `let` binds `local` to, when its initialiser is one.
fn local_site<'a>(a: &'a Analysis, body: &Body, local: LocalId) -> Option<&'a Site> {
    let sites = sites_of(a, body)?;
    body.stmts.iter().find_map(|stmt| match stmt.kind {
        dz_hir::StmtKind::Let { local: Some(l), init: Some(init) } if l == local => {
            sites.iter().find(|s| s.call == init)
        }
        _ => None,
    })
}

/// The allocation whose callee's own name is `name`: `List` in `List<i32>()`, `from` in
/// `String::from(s)`, `push_new` in `xs.push_new()` — not an argument, nor a type argument.
fn callee_site<'a>(a: &'a Analysis, file: FileId, text: &str, name: Span) -> Option<&'a Site> {
    let hir = a.hir.as_ref()?;
    for (_, body) in hir.bodies_and_closures().filter(|(_, b)| b.file == file) {
        let Some(sites) = sites_of(a, body) else { continue };
        for site in sites {
            if !(site.span.start <= name.start && name.end <= site.span.end) {
                continue;
            }
            let Some(written) = text.get(site.span.range()) else { continue };
            let head = &written[..written.find(['(', '{', '<']).unwrap_or(written.len())];
            let head = head.trim_end();
            let ident = head.len()
                - head
                    .chars()
                    .rev()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .map(char::len_utf8)
                    .sum::<usize>();
            let start = site.span.start + ident as u32;
            if name.start == start && name.end == site.span.start + head.len() as u32 {
                return Some(site);
            }
        }
    }
    None
}

/// `hover`, with where the memory of `site` goes after it, and what that means.
fn with_memory(hover: Option<String>, site: Option<&Site>) -> Option<String> {
    let Some(site) = site else { return hover };
    let meaning = match &site.decision {
        Decision::Region { .. } | Decision::Shared { .. } => {
            " — freed all at once when that scope ends"
        }
        Decision::Result { .. } => {
            " — built in the caller's memory, so returning it copies nothing"
        }
        Decision::Home { .. } => " — allocated from the container it is stored into",
        Decision::Arena { .. } | Decision::Heap { .. } => "",
    };
    let mut note = format!("**Memory:** {}{meaning}.", site.decision.label());
    if site.per_instance {
        note.push_str(
            " In an instance whose drop of it only frees, its drop does not run: the \
             region's release frees it.",
        );
    } else if site.drop_skipped {
        note.push_str(" Its drop does not run: the region's release frees it.");
    }
    with_note(hover, Some(note))
}

/// A dependency key, or a public dependency along a path — `rl` in `rl::DrawLine`, `units`
/// in `phys::units::Meters` — which has no declaration of its own: it goes to the header a
/// `cpp` dependency imports or the manifest of a project, and says which (spec §3.2, §17.4).
fn module_info(q: &Query, file: FileId, tokens: &[Token], text: &str, i: usize) -> Option<Info> {
    if tokens.get(i + 1).map(|t| t.kind) != Some(TokenKind::ColonColon) {
        return None;
    }
    let mut start = i;
    while start >= 2
        && tokens[start - 1].kind == TokenKind::ColonColon
        && is_name(tokens[start - 2].kind)
    {
        start -= 2;
    }
    let path: Vec<&str> = (start..=i).step_by(2).map(|j| tokens[j].text(text)).collect();
    let (m, used) = q.res.module_prefix(file, &path)?;
    if used != path.len() {
        return None;
    }
    let ws = q.a.ws.as_ref()?;
    let module = ws.module(m);
    let key = tokens[i].text(text);
    let (definition, what) = match &module.foreign {
        Some(f) => {
            // The file the first header was found at, among those the header module read.
            let first = f.header.paths.first();
            let id = f
                .files
                .iter()
                .copied()
                .find(|id| first.is_some_and(|p| q.a.map.get(*id).path() == p.as_path()))
                .or_else(|| f.files.first().copied());
            let names: Vec<String> = f.header.requested.iter().map(|h| format!("`{h}`")).collect();
            (
                id.map(|id| (id, Span::new(0, 0))),
                format!("the C or C++ headers {}", names.join(", ")),
            )
        }
        None if module.embedded => (None, "the standard library".to_owned()),
        None => (
            Some((module.manifest, Span::new(0, 0))),
            format!("module `{}`, `{}`", module.name, module.manifest_path.display()),
        ),
    };
    Some(Info {
        span: tokens[i].span,
        definition,
        hover: Some(format!("**dependency** `{key}` — {what}")),
    })
}

/// The type of `base.name` when `tokens[i]` is that `name`: the member access expression
/// the checker built, which starts at the base and ends at the name.
fn member_access(q: &Query, file: FileId, tokens: &[Token], i: usize) -> Option<Ty> {
    if i == 0 || tokens[i - 1].kind != TokenKind::Dot {
        return None;
    }
    let name = tokens[i].span;
    q.exprs_at(file, name.start)
        .into_iter()
        .map(|(b, e)| b.expr(e))
        .find(|e| e.span.end == name.end && e.span.start < name.start)
        .map(|e| e.ty.clone())
}

/// Every place the name at `offset` is written that means the same thing, across the project:
/// what references, highlighting and rename share.
///
/// A struct and its constructors are one thing — they share a name, and renaming one must
/// rename the other — and so are a trait method and the methods implementing it.
pub fn references(
    a: &Analysis,
    file: FileId,
    offset: u32,
    include_declaration: bool,
) -> Vec<(FileId, Span)> {
    let Some(q) = Query::new(a) else { return Vec::new() };
    let text = a.map.get(file).text();
    let tokens = dz_lex::lex(file, text).tokens;
    let Some(i) = name_token_at(&tokens, offset) else { return Vec::new() };
    let Some(key) = q.target_at(file, &tokens, text, i).and_then(|t| q.key(&t)) else {
        return Vec::new();
    };
    q.occurrences(key, tokens[i].text(text), include_declaration)
}

// ---------------------------------------------------------------------------
// implementations and the call hierarchy (T-0289)
// ---------------------------------------------------------------------------

/// What a call can reach, so a call and a declaration can be matched: a free function, a
/// type's or a trait's function by its name without an overload's `#n`, a constructor.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum Callable {
    Fn(SymbolId),
    Member(SymbolId, String),
    Ctor(SymbolId, usize),
}

fn base_name(key: &str) -> &str {
    key.split('#').next().unwrap_or(key)
}

/// What calls to a body's function name. An implementation's method is called through its
/// trait, so it is the trait's function.
fn callable_of(table: &TypeTable, owner: &BodyOwner) -> Option<Callable> {
    Some(match owner {
        BodyOwner::Fn(s) => Callable::Fn(*s),
        BodyOwner::Method { owner, name } | BodyOwner::TraitDefaults { owner, name } => {
            Callable::Member(*owner, base_name(name).to_owned())
        }
        BodyOwner::Ctor { owner, index } => Callable::Ctor(*owner, *index),
        BodyOwner::ImplMethod { imp, name } => {
            let trait_sym = table.impls().get(*imp as usize)?.trait_ref.trait_sym;
            Callable::Member(trait_sym, base_name(name).to_owned())
        }
        _ => return None,
    })
}

/// What a call reaches, as declared. `None` for a call through a function value.
fn callable_called(callee: &Callee) -> Option<Callable> {
    Some(match callee {
        Callee::Fn { sym, .. } => Callable::Fn(*sym),
        Callee::Method { owner, name, .. }
        | Callee::BaseMethod { owner, name, .. }
        | Callee::Assoc { owner, name, .. } => Callable::Member(*owner, base_name(name).to_owned()),
        Callee::TraitFn { trait_sym, name, .. } => {
            Callable::Member(*trait_sym, base_name(name).to_owned())
        }
        Callee::Ctor { owner, index } => Callable::Ctor(*owner, *index),
        Callee::Value(_) => return None,
    })
}

/// A function as the call hierarchy shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct CallItem {
    /// `update`, `World::spawn`, `Actor` for a constructor.
    pub name: String,
    pub kind: CallKind,
    pub file: FileId,
    /// The whole declaration, and its name.
    pub span: Span,
    pub name_span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallKind {
    Function,
    Method,
    Constructor,
}

/// A body's declaration as a [`CallItem`].
fn call_item(res: &Resolution, table: &TypeTable, body: &Body) -> CallItem {
    let named = |s: &SymbolId| res.symbol(*s).name.clone();
    let (name, kind) = match &body.owner {
        BodyOwner::Fn(s) => (named(s), CallKind::Function),
        BodyOwner::Method { owner, name } | BodyOwner::TraitDefaults { owner, name } => {
            (format!("{}::{}", named(owner), base_name(name)), CallKind::Method)
        }
        BodyOwner::Ctor { owner, .. } => (named(owner), CallKind::Constructor),
        BodyOwner::ImplMethod { imp, name } => {
            let on = table
                .impls()
                .get(*imp as usize)
                .map_or_else(|| "impl".to_owned(), |i| type_name(res, &i.self_ty));
            (format!("{on}::{}", base_name(name)), CallKind::Method)
        }
        BodyOwner::Drop(s) => (format!("{}::drop", named(s)), CallKind::Method),
        BodyOwner::Copy(s) => (format!("{}::clone", named(s)), CallKind::Method),
        other => (format!("{other:?}"), CallKind::Function),
    };
    let root = body.block(body.root).span;
    let span =
        Span::new(body.span.start.min(root.start) as usize, root.end.max(body.span.end) as usize);
    CallItem { name, kind, file: body.file, span, name_span: body.span }
}

/// The function whose name is at `offset`, declared or called, with its body: what the call
/// hierarchy starts from.
fn function_at<'a>(q: &Query<'a>, file: FileId, offset: u32) -> Option<&'a Body> {
    let text = q.a.map.get(file).text();
    let tokens = dz_lex::lex(file, text).tokens;
    let i = name_token_at(&tokens, offset)?;
    let (def_file, def_span) =
        q.target_at(file, &tokens, text, i).and_then(|t| q.target_definition(&t))?;
    q.hir?.bodies_and_closures().map(|(_, b)| b).find(|b| {
        b.file == def_file
            && b.span == def_span
            && matches!(
                b.owner,
                BodyOwner::Fn(_)
                    | BodyOwner::Method { .. }
                    | BodyOwner::Ctor { .. }
                    | BodyOwner::ImplMethod { .. }
                    | BodyOwner::TraitDefaults { .. }
                    | BodyOwner::Drop(_)
                    | BodyOwner::Copy(_)
            )
    })
}

/// The function at `offset`, as the call hierarchy's first item.
pub fn call_item_at(a: &Analysis, file: FileId, offset: u32) -> Option<CallItem> {
    let q = Query::new(a)?;
    Some(call_item(q.res, q.table?, function_at(&q, file, offset)?))
}

/// Every function with a call to the one at `offset`, and where in it each call is.
pub fn incoming_calls(a: &Analysis, file: FileId, offset: u32) -> Vec<(CallItem, Vec<Span>)> {
    let Some(q) = Query::new(a) else { return Vec::new() };
    let (Some(table), Some(hir)) = (q.table, q.hir) else { return Vec::new() };
    let Some(target) = function_at(&q, file, offset).and_then(|b| callable_of(table, &b.owner))
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (_, body) in hir.bodies_and_closures() {
        let calls: Vec<Span> = body
            .exprs
            .iter()
            .filter_map(|e| match &e.kind {
                ExprKind::Call { callee, .. } => {
                    (callable_called(callee).as_ref() == Some(&target)).then_some(e.span)
                }
                _ => None,
            })
            .collect();
        if !calls.is_empty() {
            out.push((call_item(q.res, table, body), calls));
        }
    }
    out
}

/// Every function the one at `offset` calls, and where in it each call is. A trait's
/// function with no body of its own goes to the trait's declaration of it.
pub fn outgoing_calls(a: &Analysis, file: FileId, offset: u32) -> Vec<(CallItem, Vec<Span>)> {
    let Some(q) = Query::new(a) else { return Vec::new() };
    let (Some(table), Some(hir)) = (q.table, q.hir) else { return Vec::new() };
    let Some(body) = function_at(&q, file, offset) else { return Vec::new() };
    let mut order: Vec<Callable> = Vec::new();
    let mut spans: HashMap<Callable, Vec<Span>> = HashMap::new();
    for e in &body.exprs {
        let ExprKind::Call { callee, .. } = &e.kind else { continue };
        let Some(c) = callable_called(callee) else { continue };
        if !spans.contains_key(&c) {
            order.push(c.clone());
        }
        spans.entry(c).or_default().push(e.span);
    }
    let mut out = Vec::new();
    for c in order {
        // Its own body where it has one. A trait's function is the trait's declaration of
        // it, not one of the implementations a call through the trait may reach.
        let declared = hir.bodies_and_closures().map(|(_, b)| b).find(|b| {
            !matches!(b.owner, BodyOwner::ImplMethod { .. })
                && callable_of(table, &b.owner).as_ref() == Some(&c)
        });
        let item = match declared {
            Some(b) => call_item(q.res, table, b),
            None => {
                let Callable::Member(owner, name) = &c else { continue };
                let Some(sig) = table.struct_sig(*owner).and_then(|s| s.methods.get(name)) else {
                    continue;
                };
                let file = q.res.symbol(*owner).file;
                CallItem {
                    name: format!("{}::{name}", q.res.symbol(*owner).name),
                    kind: CallKind::Method,
                    file,
                    span: sig.span,
                    name_span: sig.span,
                }
            }
        };
        out.push((item, spans.remove(&c).unwrap_or_default()));
    }
    out
}

/// Where what is named at `offset` is implemented: a trait's `impl`s, a trait function's
/// implementations, the structs that inherit a struct, a method's overrides.
pub fn implementations(a: &Analysis, file: FileId, offset: u32) -> Vec<(FileId, Span)> {
    let Some(q) = Query::new(a) else { return Vec::new() };
    let (Some(table), Some(hir)) = (q.table, q.hir) else { return Vec::new() };
    let text = a.map.get(file).text();
    let tokens = dz_lex::lex(file, text).tokens;
    let Some(i) = name_token_at(&tokens, offset) else { return Vec::new() };
    let Some(target) = q.target_at(file, &tokens, text, i) else { return Vec::new() };

    // Every struct that inherits `base`, through any number of others.
    let derived = |base: SymbolId| -> Vec<SymbolId> {
        (0..q.res.symbols.len() as u32)
            .map(SymbolId)
            .filter(|s| {
                let mut at = table.struct_sig(*s).and_then(|sig| sig.base);
                let mut seen = 0;
                while let Some(b) = at {
                    if b == base {
                        return true;
                    }
                    seen += 1;
                    if seen > 64 {
                        return false; // a cycle, reported elsewhere
                    }
                    at = table.struct_sig(b).and_then(|sig| sig.base);
                }
                false
            })
            .collect()
    };
    let named = |s: SymbolId| {
        let sym = q.res.symbol(s);
        (sym.file, q.name_span(sym.file, sym.span, &sym.name))
    };

    // A type: a trait's implementations, or the structs inheriting a struct.
    let symbol = match &target {
        Target::Ref(Ref::Symbol(s)) => Some(*s),
        Target::Decl(f, d) => (0..q.res.symbols.len() as u32)
            .map(SymbolId)
            .find(|s| named(*s) == (*f, d.name_span) && q.res.symbol(*s).name == d.name),
        _ => None,
    };
    if let Some(s) = symbol {
        match q.res.symbol(s).kind {
            SymbolKind::Trait => {
                return table
                    .impls()
                    .iter()
                    .filter(|imp| imp.trait_ref.trait_sym == s)
                    .map(|imp| (imp.file, imp.span))
                    .collect();
            }
            SymbolKind::Struct => return derived(s).into_iter().map(named).collect(),
            _ => {}
        }
    }

    // A function: a trait's, implemented in each `impl`; a struct's, overridden below it.
    let Some(def) = q.target_definition(&target) else { return Vec::new() };
    let member = hir
        .bodies_and_closures()
        .map(|(_, b)| b)
        .find(|b| (b.file, b.span) == def)
        .and_then(|b| callable_of(table, &b.owner))
        .or_else(|| {
            // A trait's function with no body: found by its declaration.
            let (owner, name) = q.res.symbols.iter().enumerate().find_map(|(i, s)| {
                (s.kind == SymbolKind::Trait && s.file == def.0).then_some(())?;
                let sig = table.struct_sig(SymbolId(i as u32))?;
                let (name, _) = sig.methods.iter().find(|(_, m)| m.span == def.1)?;
                Some((SymbolId(i as u32), base_name(name).to_owned()))
            })?;
            Some(Callable::Member(owner, name))
        });
    let Some(Callable::Member(owner, name)) = member else { return Vec::new() };
    let below = derived(owner);
    hir.bodies_and_closures()
        .map(|(_, b)| b)
        .filter(|b| match &b.owner {
            BodyOwner::ImplMethod { imp, name: n } => {
                base_name(n) == name
                    && table
                        .impls()
                        .get(*imp as usize)
                        .is_some_and(|i| i.trait_ref.trait_sym == owner)
            }
            BodyOwner::Method { owner: o, name: n } => base_name(n) == name && below.contains(o),
            _ => false,
        })
        .map(|b| (b.file, b.span))
        .collect()
}

/// Why a rename cannot start here, or the name it would change.
pub fn prepare_rename(a: &Analysis, file: FileId, offset: u32) -> Result<Span, String> {
    let q = Query::new(a).ok_or("the project could not be analysed")?;
    let text = a.map.get(file).text();
    let tokens = dz_lex::lex(file, text).tokens;
    let i = name_token_at(&tokens, offset).ok_or("there is no name here to rename")?;
    let tok = tokens[i];
    if tok.kind != TokenKind::Ident {
        return Err("`self` and `Self` are keywords, not names".to_owned());
    }
    let name = tok.text(text);
    if name == "_" {
        return Err("`_` is no name: it says nothing is kept here".to_owned());
    }
    let key = q
        .target_at(file, &tokens, text, i)
        .and_then(|t| q.key(&t))
        .ok_or_else(|| format!("`{name}` does not name anything declared in this project"))?;
    let is_main = |s: &dz_resolve::Symbol| {
        name == "main" && s.kind == SymbolKind::Fn && (s.file, s.span) == key
    };
    if q.res.symbols.iter().any(is_main) {
        return Err("`main` is where the program starts, by that name (spec §7.2)".to_owned());
    }
    let declared = a.map.get(key.0).path();
    if is_pseudo(declared) {
        return Err(format!("`{name}` is declared by the prelude, which cannot be edited"));
    }
    // A C or C++ library's name is its header's, and what else includes it is not known.
    if declared.extension().is_some_and(|x| x != "dz") {
        let header = declared.file_name().unwrap_or_default().to_string_lossy();
        return Err(format!("`{name}` is declared in `{header}`, which is not Dazzle's to change"));
    }
    if not_ours(declared) {
        return Err(format!(
            "`{name}` is declared in {}, a fetched dependency, which is not yours to change",
            declared.display()
        ));
    }
    Ok(tok.span)
}

/// Every span to replace with `new_name`.
pub fn rename(
    a: &Analysis,
    file: FileId,
    offset: u32,
    new_name: &str,
) -> Result<Vec<(FileId, Span)>, String> {
    prepare_rename(a, file, offset)?;
    let mut chars = new_name.chars();
    let starts_well = chars.next().is_some_and(|c| c == '_' || c.is_alphabetic());
    if !starts_well || !chars.all(is_ident_char) {
        return Err(format!("`{new_name}` is not a name"));
    }
    if dz_lex::keyword(new_name).is_some() || dz_lex::RESERVED.contains(&new_name) {
        return Err(format!("`{new_name}` is a keyword"));
    }
    Ok(references(a, file, offset, true))
}

/// Whether the file is a fetched library's, known by its commit and shared between projects.
pub fn not_ours(path: &Path) -> bool {
    let Ok(path) = std::fs::canonicalize(path) else { return false };
    let cache = dz_project::user_cache_dir().and_then(|c| std::fs::canonicalize(c).ok());
    dz_project::fetch::is_pinned_checkout(&path) || cache.is_some_and(|c| path.starts_with(c))
}

/// Each file `spans` are in, with `new` written at them: the file as it is on disk otherwise,
/// line endings and all (invariant 2).
pub fn renamed_texts(
    a: &Analysis,
    spans: &[(FileId, Span)],
    new: &str,
) -> BTreeMap<FileId, String> {
    let mut places = spans.to_vec();
    // The last first, so the offsets before it stay true.
    places.sort_by_key(|(f, s)| std::cmp::Reverse((f.0, s.start)));
    places.dedup();
    let mut texts = BTreeMap::new();
    for (file, span) in places {
        texts
            .entry(file)
            .or_insert_with(|| a.map.get(file).text().to_owned())
            .replace_range(span.range(), new);
    }
    texts
}

/// Why a rename is not made.
pub enum Broken<'a> {
    /// The program has errors it did not have; the first of them.
    Error(&'a dz_diag::Diagnostic),
    /// The place, in the text before the rename, that now means something else.
    Meaning(FileId, Span),
}

/// What a rename would break: `after` is `before` with [`renamed_texts`] in place of the files,
/// which is where a name already taken, and a use the rename did not find, are errors.
pub fn rename_breaks<'a>(
    before: &Analysis,
    after: &'a Analysis,
    spans: &[(FileId, Span)],
    new: &str,
) -> Option<Broken<'a>> {
    // Each error by its code and its line, which a rename moves neither of: not by how many
    // there are, since a rename may mend one and cause another (T-0830).
    let key = |a: &Analysis, d: &dz_diag::Diagnostic| {
        let at = d.labels.first().map(|l| {
            let f = a.map.get(l.file);
            (f.path().to_path_buf(), f.location(l.span.start as usize).line)
        });
        (d.code, at)
    };
    let error = |d: &&dz_diag::Diagnostic| d.severity == dz_diag::Severity::Error;
    let had: Vec<_> = before.diags.iter().filter(error).map(|d| key(before, d)).collect();
    if let Some(d) = after.diags.iter().filter(error).find(|d| !had.contains(&key(after, d))) {
        return Some(Broken::Error(d));
    }
    rename_changes_meaning(before, after, spans, new).map(|(f, s)| Broken::Meaning(f, s))
}

/// Whether every name still means what it did once `spans`, each occurrence of one thing,
/// have become `new` in `after`: the thing is still named in those places, and in no other. A
/// name in an inner block hides one outside it with no error (spec §7.1), so a program that
/// still checks may print something else (T-0830). The place, in `before`'s text, that
/// changed its meaning.
fn rename_changes_meaning(
    before: &Analysis,
    after: &Analysis,
    spans: &[(FileId, Span)],
    new: &str,
) -> Option<(FileId, Span)> {
    let mut places: Vec<(FileId, Span)> = spans.to_vec();
    places.sort_by_key(|(f, s)| (f.0, s.start));
    places.dedup();
    let old_len = |(_, s): &(FileId, Span)| s.end - s.start;
    // Where a place of `before` is in `after`: the ones before it in its file have changed
    // their length.
    let moved = |file: FileId, offset: u32| -> u32 {
        places
            .iter()
            .filter(|(f, s)| *f == file && s.start < offset)
            .fold(offset, |at, p| at + new.len() as u32 - old_len(p))
    };
    let in_after = |file: FileId| -> Option<FileId> {
        let path = before.map.get(file).path();
        after.map.iter().position(|f| f.path() == path).map(|i| FileId(i as u32))
    };
    let first = places.first()?;
    let Some(file) = in_after(first.0) else { return Some(*first) };
    let mut now: Vec<(FileId, u32)> = references(after, file, moved(first.0, first.1.start), true)
        .into_iter()
        .map(|(f, s)| (f, s.start))
        .collect();
    now.sort_by_key(|(f, s)| (f.0, *s));
    now.dedup();
    for p in &places {
        let at = in_after(p.0).map(|f| (f, moved(p.0, p.1.start)));
        match at.and_then(|at| now.iter().position(|n| *n == at)) {
            Some(i) => {
                now.remove(i);
            }
            None => return Some(*p),
        }
    }
    // Another place names it too: one that said `new` already, and meant something else.
    let (f, start) = *now.first()?;
    let path = after.map.get(f).path();
    let file = before.map.iter().position(|x| x.path() == path);
    let file = file.map_or(first.0, |i| FileId(i as u32));
    let start = places.iter().filter(|(x, _)| *x == file).fold(start, |at, p| {
        if moved(p.0, p.1.start) < start {
            at + old_len(p) - new.len() as u32
        } else {
            at
        }
    });
    Some((file, Span { start, end: start + new.len() as u32 }))
}

/// A type's methods, each in the file it is written in.
type Methods = Rc<Vec<(FileId, Decl)>>;

struct Query<'a> {
    a: &'a Analysis,
    res: &'a Resolution,
    hir: Option<&'a Hir>,
    table: Option<&'a TypeTable>,
    decls: RefCell<HashMap<FileId, Rc<index::DeclIndex>>>,
    bodies: RefCell<HashMap<FileId, Rc<index::BodyIndex<'a>>>>,
    methods: RefCell<HashMap<SymbolId, Methods>>,
}

impl<'a> Query<'a> {
    fn new(a: &'a Analysis) -> Option<Query<'a>> {
        Some(Query {
            a,
            res: a.resolution.as_ref()?,
            hir: a.hir.as_ref(),
            table: a.table.as_ref(),
            decls: RefCell::default(),
            bodies: RefCell::default(),
            methods: RefCell::default(),
        })
    }

    fn decls(&self, file: FileId) -> Rc<Vec<Decl>> {
        self.outline(file).tree.clone()
    }

    fn outline(&self, file: FileId) -> Rc<index::DeclIndex> {
        if let Some(d) = self.decls.borrow().get(&file) {
            return d.clone();
        }
        let text = self.a.map.get(file).text();
        let found = self.a.files.values().flatten().find(|f| f.file == file);
        let d = found.map(|f| decls(text, &f.ast)).unwrap_or_default();
        let d = Rc::new(index::DeclIndex::new(Rc::new(d)));
        self.decls.borrow_mut().insert(file, d.clone());
        d
    }

    fn bodies(&self, file: FileId) -> Rc<index::BodyIndex<'a>> {
        let new = || Rc::new(index::BodyIndex::new(file, self.hir, self.table, self.res));
        self.bodies.borrow_mut().entry(file).or_insert_with(new).clone()
    }

    fn all_files(&self) -> Vec<FileId> {
        let mut files: Vec<FileId> = self.a.files.values().flatten().map(|f| f.file).collect();
        files.sort();
        files
    }

    fn module_of(&self, file: FileId) -> Option<ModuleId> {
        self.a.files.iter().find(|(_, fs)| fs.iter().any(|f| f.file == file)).map(|(m, _)| *m)
    }

    /// The declaration named at `span`, or failing that the innermost one around it.
    fn decl_at(&self, file: FileId, span: Span) -> Option<Decl> {
        let decls = self.outline(file);
        let named = decls.named(span, |_| true).map(|(d, _)| d);
        named.or_else(|| decls.around(span).min_by_key(|d| d.span.len())).cloned()
    }

    /// The name span of the declaration called `name` around `span`. The checker records
    /// some declarations by their whole extent (a field with its type and default); the
    /// editor wants the name, and references need one spelling per declaration.
    fn name_span(&self, file: FileId, span: Span, name: &str) -> Span {
        let decls = self.outline(file);
        let around = decls.around(span).filter(|d| d.name == name);
        around.min_by_key(|d| d.span.len()).map_or(span, |d| d.name_span)
    }

    fn fields(&self, s: SymbolId) -> Option<&'a [FieldSig]> {
        self.table?.struct_sig(s).map(|sig| sig.fields.as_slice())
    }

    fn variants(&self, s: SymbolId) -> Option<&'a [VariantSig]> {
        match self.table?.get(s)? {
            ItemSig::Union { variants, .. } | ItemSig::Enum { variants, .. } => Some(variants),
            _ => None,
        }
    }

    /// Every typed expression in `file` containing `offset`, innermost first.
    fn exprs_at(&self, file: FileId, offset: u32) -> Vec<(&'a Body, ExprId)> {
        let found = self.bodies(file).exprs.at(offset).into_iter();
        let mut found: Vec<_> = found.map(|(_, at)| at).collect();
        found.sort_by_key(|(b, e)| b.expr(*e).span.len());
        found
    }

    /// The struct a method body belongs to, whose fields are in scope bare (spec §7.3).
    fn self_type(&self, body: &Body) -> Option<SymbolId> {
        let local = body.locals.iter().find(|l| l.name == "self")?;
        match adt_of(&local.ty)? {
            Adt::Struct(s) => Some(s),
            Adt::Variant(..) => None,
        }
    }

    /// [`adt_of`], with `Self` standing for the type whose body this is.
    fn adt_in(&self, body: &Body, ty: &Ty) -> Option<Adt> {
        adt_of(ty).or_else(|| match peel(ty) {
            Ty::SelfTy => self.self_type(body).map(Adt::Struct),
            _ => None,
        })
    }

    /// What an expression names, most specific first.
    fn expr_refs(&self, body: &'a Body, e: ExprId) -> Vec<Ref<'a>> {
        match &body.expr(e).kind {
            ExprKind::Local(l) => vec![Ref::Local(body, *l)],
            // The loop may be in the body around a closure's.
            ExprKind::FieldIndex(id) | ExprKind::FieldName(id) => {
                let loops = self.bodies(body.file).field_loops.at(body.expr(e).span.start);
                let of = |(b, c): &(&'a Body, ExprId)| matches!(&b.expr(*c).kind, ExprKind::Fields { field, .. } if field.id == *id);
                let found = loops.into_iter().map(|(_, l)| l).rfind(of);
                found.map(|(b, c)| Ref::LoopField(b, c)).into_iter().collect()
            }
            ExprKind::Const(s) | ExprKind::Static(s) | ExprKind::FnItem { sym: s, .. } => {
                vec![Ref::Symbol(*s)]
            }
            ExprKind::Field { base, index } => match self.adt_in(body, body.ty(*base)) {
                Some(Adt::Struct(s)) => vec![Ref::Field(s, *index)],
                Some(Adt::Variant(s, v)) => vec![Ref::VariantField(s, v, *index)],
                None => Vec::new(),
            },
            ExprKind::StructLit { ty, fields } => {
                let mut refs = vec![Ref::Symbol(*ty)];
                refs.extend((0..fields.len()).map(|i| Ref::Field(*ty, i)));
                refs
            }
            ExprKind::EnumVariant { owner, index } => vec![Ref::Variant(*owner, *index)],
            ExprKind::AssocConst { owner, name } => vec![Ref::Method(*owner, name.clone())],
            // `Event::Sound(5)`: the value is the struct, whole, whose own call has its refs.
            ExprKind::UnionVariant { owner, index, whole: true, .. } => {
                vec![Ref::Variant(*owner, *index)]
            }
            ExprKind::UnionVariant { owner, index, payload, whole: false } => {
                let mut refs = vec![Ref::Variant(*owner, *index)];
                refs.extend((0..payload.len()).map(|i| Ref::VariantField(*owner, *index, i)));
                refs
            }
            ExprKind::Call { callee, .. } => match callee {
                Callee::Fn { sym, .. } => vec![Ref::Symbol(*sym)],
                Callee::Method { owner, name, .. }
                // `UiElement::draw(self)` names the base's method, and that is the one
                // hover, definition and references should all land on (spec §7.3).
                | Callee::BaseMethod { owner, name, .. }
                | Callee::Assoc { owner, name, .. }
                | Callee::TraitFn { trait_sym: owner, name, .. } => {
                    vec![Ref::Method(*owner, name.clone())]
                }
                // The constructor, or the type when it has none written.
                Callee::Ctor { owner, index } => vec![Ref::Ctor(*owner, *index), Ref::Symbol(*owner)],
                Callee::Value(_) => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    /// What the name token `tokens[i]` means.
    fn target_at(
        &self,
        file: FileId,
        tokens: &[Token],
        text: &str,
        i: usize,
    ) -> Option<Target<'a>> {
        let tok = tokens[i];
        let name = tok.text(text);
        let offset = tok.span.start;

        // A declaration's own name.
        let here = self.outline(file);
        if let Some((d, _)) = here.named(tok.span, index::has_a_name) {
            return Some(Target::Decl(file, d.clone()));
        }

        // A name the typed tree keeps by its own span, or that no expression stands for: these
        // before the expressions, since one around it may use the same name for another thing.
        if let Some(r) = self.pattern_ref(file, tok.span, name) {
            return Some(Target::Ref(r));
        }

        // A local where it is bound.
        let locals = self.bodies(file).locals.at(offset);
        if let Some((_, (body, l))) = locals.iter().find(|(_, (b, l))| b.local(*l).name == name) {
            return Some(Target::Ref(Ref::Local(body, *l)));
        }

        // A `#for`'s field, where the loop names it.
        let loops = self.bodies(file);
        let mut loops = loops.field_loops.items();
        if let Some((b, c)) = loops.find(
            |(b, c)| matches!(b.expr(*c).kind, ExprKind::Fields { name, .. } if name == tok.span),
        ) {
            return Some(Target::Ref(Ref::LoopField(b, c)));
        }

        // A name inside checked code. The innermost expression containing the cursor is not
        // always the one the name belongs to — in `Buffer<Tracked>(3)` it is the constructor
        // call around `Tracked` — so an expression only answers for a name it actually uses.
        for (body, e) in self.exprs_at(file, offset) {
            for r in self.expr_refs(body, e) {
                if self.name(&r).as_deref() == Some(name) && self.definition(&r).is_some() {
                    return Some(Target::Ref(r));
                }
            }
        }

        // A name written where there is no expression: a type, an import, a `::` path.
        self.path_ref(file, tokens, i, text)
            .filter(|r| self.definition(r).is_some())
            .map(Target::Ref)
    }

    /// What the name at `span` means where it is a `case`'s variant, an argument's label, or
    /// part of a signature's clause, `kills xs@items`.
    fn pattern_ref(&self, file: FileId, span: Span, name: &str) -> Option<Ref<'a>> {
        let bodies = self.bodies(file);
        if let Some((body, l)) = bodies.labels.get(&span) {
            return self.labelled(body, l);
        }
        for (head, (body, subject, arm)) in bodies.cases.at(span.start) {
            // Before the arm's block, whose own names are its own.
            if head.end < span.end {
                continue;
            }
            let Some(Adt::Struct(owner)) = self.adt_in(body, body.ty(subject)) else { continue };
            let of_name = |v: &&usize| {
                self.variants(owner).and_then(|vs| vs.get(**v)).is_some_and(|v| v.name == name)
            };
            let bound = arm.binding.is_some_and(|b| body.local(b).span == span);
            if let Some(v) = arm.variants.iter().find(of_name).filter(|_| !bound) {
                return Some(Ref::Variant(owner, *v));
            }
        }
        let mut heads = bodies.heads.at(span.start).into_iter();
        heads
            .find_map(|(_, body)| self.clause_ref(body, span, name))
            .or_else(|| self.tie_ref(file, span, name))
    }

    /// The parameter an argument's label names.
    fn labelled(&self, body: &'a Body, label: &dz_hir::ArgLabel) -> Option<Ref<'a>> {
        let call = label.call?;
        let ExprKind::Call { callee, .. } = &body.expr(call).kind else { return None };
        let key = body.method_key(call);
        let is = |owner: &BodyOwner| match (callee, owner) {
            (Callee::Fn { sym, .. }, BodyOwner::Fn(s)) => sym == s,
            (Callee::Ctor { owner, index }, BodyOwner::Ctor { owner: o, index: i }) => {
                owner == o && index == i
            }
            (
                Callee::Method { owner, name, .. }
                | Callee::BaseMethod { owner, name, .. }
                | Callee::Assoc { owner, name, .. }
                | Callee::TraitFn { trait_sym: owner, name, .. },
                BodyOwner::Method { owner: o, name: n }
                | BodyOwner::TraitDefaults { owner: o, name: n },
            ) => owner == o && key.unwrap_or(name) == n,
            _ => false,
        };
        let (_, callee) = self.hir?.bodies().find(|(_, b)| is(&b.owner))?;
        let first = callee.params.first().is_some_and(|l| callee.local(*l).name == "self");
        let param = callee.params.get(label.param as usize + usize::from(first))?;
        (callee.local(*param).name == label.name).then_some(Ref::Local(callee, *param))
    }

    /// A parameter, or a field of one, in a clause of the function `body` is.
    fn clause_ref(&self, body: &'a Body, span: Span, name: &str) -> Option<Ref<'a>> {
        // Written before the function's block; a function with none has no place to compare.
        let block = body.block(body.root).span;
        let past = body.span.start < block.start && block.start <= span.start;
        if matches!(body.owner, BodyOwner::Closure { .. }) || span.start < body.span.start || past {
            return None;
        }
        let (sig, _) = dz_flow::ties::declared(body, self.table?, self.res)?;
        let path = dz_flow::ties::clause_paths(&sig)
            .find(|p| p.span.start <= span.start && span.end <= p.span.end)?;
        let mut params = body.params.iter().copied();
        if let Some(l) = params.find(|l| body.local(*l).name == path.root.name) {
            if path.root.span == span {
                return path.module.is_empty().then_some(Ref::Local(body, l));
            }
            let ty = match peel(&body.local(l).ty) {
                Ty::SelfTy => Ty::plain(self.self_type(body)?),
                ty => ty.clone(),
            };
            return self.step_ref(path, ty, span, name);
        }
        // A static, whose own name is a name like any other.
        if !path.module.is_empty() || path.root.span == span {
            return None;
        }
        let module = self.module_of(body.file)?;
        let at = self.res.lookup_in_file(module, body.file, &path.root.name)?;
        match self.table?.get(at)? {
            ItemSig::Static(ty) => self.step_ref(path, ty.clone(), span, name),
            _ => None,
        }
    }

    /// The field a step of `path` names, `ty` being what its root is.
    fn step_ref(
        &self,
        path: &dz_ast::TiePath,
        mut ty: Ty,
        span: Span,
        name: &str,
    ) -> Option<Ref<'a>> {
        for step in &path.steps {
            match step {
                dz_ast::TieStep::Field(f) => {
                    let Adt::Struct(owner) = adt_of(&ty)? else { return None };
                    let i = self.fields(owner)?.iter().position(|x| x.name == f.name)?;
                    if f.span == span {
                        return (f.name == name).then_some(Ref::Field(owner, i));
                    }
                    ty = self.fields(owner)?[i].ty.clone();
                }
                // What a container of one type holds, `units[*]` of a `List<Unit>`.
                dz_ast::TieStep::Elements(_) => {
                    ty = match peel(&ty) {
                        Ty::Slice { elem, .. } | Ty::Array { elem, .. } => (**elem).clone(),
                        Ty::Named { args, .. } if args.len() == 1 => args[0].clone(),
                        _ => return None,
                    }
                }
                _ => return None,
            }
        }
        None
    }

    /// A field named by a `tie` of the type declared around it, `tie @items = m_data` (spec
    /// §6.7).
    fn tie_ref(&self, file: FileId, span: Span, name: &str) -> Option<Ref<'a>> {
        let table = self.table?;
        for &owner in &self.bodies(file).tied {
            let Some(sig) = table.struct_sig(owner) else { continue };
            let mut paths = sig.ties.iter().chain(&sig.keyed_tie).flat_map(|t| &t.paths);
            let around =
                |p: &&dz_ast::TiePath| p.span.start <= span.start && span.end <= p.span.end;
            if let Some(path) = paths.find(around) {
                let i = sig.fields.iter().position(|f| f.name == path.root.name)?;
                if path.root.span == span {
                    return Some(Ref::Field(owner, i));
                }
                return self.step_ref(path, sig.fields[i].ty.clone(), span, name);
            }
        }
        None
    }

    fn target_definition(&self, t: &Target<'a>) -> Option<(FileId, Span)> {
        match t {
            Target::Decl(file, d) => Some((*file, d.name_span)),
            Target::Ref(r) => self.definition(r),
        }
    }

    fn target_hover(&self, t: &Target<'a>) -> Option<String> {
        match t {
            Target::Decl(file, d) => {
                let shown = render(d);
                Some(match self.decl_ref(*file, d).and_then(|r| self.memory_notes(&r)) {
                    Some(notes) => format!("{shown}\n\n{notes}"),
                    None => shown,
                })
            }
            Target::Ref(r) => self.hover(r),
        }
    }

    /// What a declaration's own name means, as a use of it would: a type, or a field of the
    /// struct around it.
    fn decl_ref(&self, file: FileId, d: &Decl) -> Option<Ref<'a>> {
        let symbol_at = |span: Span| {
            (0..self.res.symbols.len() as u32).map(SymbolId).find(|s| {
                let sym = self.res.symbol(*s);
                sym.file == file && sym.span == span
            })
        };
        match d.kind {
            DeclKind::Struct | DeclKind::Union | DeclKind::Enum => {
                Some(Ref::Symbol(symbol_at(d.name_span)?))
            }
            DeclKind::Field => {
                let decls = self.outline(file);
                let (_, parent) = decls.named(d.name_span, index::has_a_name)?;
                let owner = symbol_at(parent?.name_span)?;
                let i = self.fields(owner)?.iter().position(|f| f.name == d.name)?;
                Some(Ref::Field(owner, i))
            }
            _ => None,
        }
    }

    /// One identity per thing a name can mean: its declaration, with a constructor standing
    /// for its struct and an implementing method for the trait method it implements.
    fn key(&self, t: &Target<'a>) -> Option<(FileId, Span)> {
        // A variant that carries the struct of its name is written with that name alone, so the
        // two are one name (spec §7.5).
        let carried = match t {
            Target::Ref(Ref::Variant(s, v)) => self.variants(*s)?.get(*v)?.carries,
            Target::Decl(f, d) if d.kind == DeclKind::Variant => self.carried(*f, d),
            _ => None,
        };
        if let Some(s) = carried {
            let sym = self.res.symbol(s);
            return Some((sym.file, sym.span));
        }
        let (file, span) = match t {
            Target::Ref(Ref::Ctor(s, _)) => {
                let sym = self.res.symbol(*s);
                (sym.file, sym.span)
            }
            _ => self.target_definition(t)?,
        };
        let decls = self.outline(file);
        let Some((d, parent)) = decls.named(span, index::has_a_name) else {
            return Some((file, span));
        };
        match (d.kind, parent) {
            (DeclKind::Ctor, Some(p)) => Some((file, p.name_span)),
            (DeclKind::Method, Some(p)) if p.kind == DeclKind::Struct => {
                Some(self.first_declared(file, p.name_span, &d.name).unwrap_or((file, span)))
            }
            (DeclKind::Method, Some(p)) if p.kind == DeclKind::Impl => {
                // The trait the checker resolved for this `impl`, not one of its name
                // (T-0024).
                let resolved = self.table.and_then(|t| {
                    t.impls().iter().find(|i| i.file == file && i.span == p.name_span)
                });
                if let Some(imp) = resolved {
                    let found = self.decl_of(imp.trait_ref.trait_sym).and_then(|(f, td)| {
                        let m = td.children.iter().find(|c| c.name == d.name)?;
                        Some((f, m.name_span))
                    });
                    return Some(found.unwrap_or((file, span)));
                }
                let Some(trait_name) = &p.impl_trait else { return Some((file, span)) };
                for f in self.all_files() {
                    for td in self.decls(f).iter() {
                        if td.kind == DeclKind::Trait && &td.name == trait_name {
                            if let Some(m) = td.children.iter().find(|c| c.name == d.name) {
                                return Some((f, m.name_span));
                            }
                        }
                    }
                }
                Some((file, span))
            }
            _ => Some((file, span)),
        }
    }

    /// The struct the variant declared by `d` carries.
    fn carried(&self, file: FileId, d: &Decl) -> Option<SymbolId> {
        let symbols = self.res.symbols.iter().enumerate();
        symbols
            .filter(|(_, s)| s.file == file && s.kind == SymbolKind::Union)
            .filter_map(|(i, _)| self.variants(SymbolId(i as u32)))
            .flatten()
            .find(|v| d.span.start <= v.span.start && v.span.end <= d.span.end)?
            .carries
    }

    /// Where the method an `override` replaces is first declared: they are one name, up to the
    /// base that says `virtual` (spec §7.3).
    fn first_declared(&self, file: FileId, owner: Span, name: &str) -> Option<(FileId, Span)> {
        let table = self.table?;
        let symbols = self.res.symbols.iter();
        let at = symbols.enumerate().find(|(_, s)| s.file == file && s.span == owner)?.0;
        let mut sig = table.struct_sig(SymbolId(at as u32))?;
        let dispatch = |sig: &dz_check::StructSig, wanted: dz_ast::Dispatch| {
            sig.methods.iter().any(|(n, m)| base_name(n) == name && m.dispatch == wanted)
        };
        if !dispatch(sig, dz_ast::Dispatch::Override) {
            return None;
        }
        // A cycle of bases is reported elsewhere.
        for _ in 0..64 {
            let base = sig.base?;
            sig = table.struct_sig(base)?;
            if dispatch(sig, dz_ast::Dispatch::Virtual) {
                let (file, d) = self.methods_of(base).iter().find(|(_, d)| d.name == name)?.clone();
                return Some((file, d.name_span));
            }
        }
        None
    }

    fn occurrences(
        &self,
        key: (FileId, Span),
        name: &str,
        include_declaration: bool,
    ) -> Vec<(FileId, Span)> {
        let mut out = Vec::new();
        for f in self.all_files() {
            let source = self.a.map.get(f);
            // The prelude is only searched for its own names.
            if is_pseudo(source.path()) && f != key.0 {
                continue;
            }
            let text = source.text();
            let tokens = dz_lex::lex(f, text).tokens;
            for (j, t) in tokens.iter().enumerate() {
                if !is_name(t.kind) || t.text(text) != name {
                    continue;
                }
                let same =
                    self.target_at(f, &tokens, text, j).and_then(|t| self.key(&t)) == Some(key);
                if same && (include_declaration || (f, t.span) != key) {
                    out.push((f, t.span));
                }
            }
        }
        out
    }

    /// A name found only as a token: `Foo`, `alias::Foo`, `Foo::member`.
    fn path_ref(&self, file: FileId, tokens: &[Token], i: usize, text: &str) -> Option<Ref<'a>> {
        let module = self.module_of(file)?;
        let name = tokens[i].text(text);
        // `f::Type`, the type of a `#for`'s field.
        if tokens.get(i + 1).map(|t| t.kind) == Some(TokenKind::ColonColon)
            && tokens.get(i + 2).is_some_and(|t| t.text(text) == "Type")
        {
            if let Some((b, c)) = self.loop_field(file, tokens[i].span.start, name) {
                return Some(Ref::LoopField(b, c));
            }
        }
        if i >= 2 && tokens[i - 1].kind == TokenKind::ColonColon && is_name(tokens[i - 2].kind) {
            // Every segment before this one, so `rl::shapes::Rectangle` walks the public
            // dependency `shapes` of `rl` (spec §3.2).
            let mut start = i - 2;
            while start >= 2
                && tokens[start - 1].kind == TokenKind::ColonColon
                && is_name(tokens[start - 2].kind)
            {
                start -= 2;
            }
            let before: Vec<&str> =
                (start..i - 1).step_by(2).map(|j| tokens[j].text(text)).collect();
            if let Some((m, used)) = self.res.module_prefix(file, &before) {
                if used == before.len() {
                    return self.res.lookup(m, name).map(Ref::Symbol);
                }
            }
            // `rl::Color::Red`, `Layer::Ui`: whatever the segments before name, then its member —
            // or, inside a C++ namespace, the declaration it holds.
            let (owner, used) = self.res.path_item(module, file, &before)?;
            if used != before.len() {
                return None;
            }
            if let Some(inner) = self.res.inner(owner, name) {
                return Some(Ref::Symbol(inner));
            }
            return Some(self.member_ref(owner, name));
        }
        // A `.member` the checker did not resolve has no answer a name lookup could give.
        if i >= 1 && tokens[i - 1].kind == TokenKind::Dot {
            return None;
        }
        self.res.lookup_in_file(module, file, name).map(Ref::Symbol)
    }

    fn member_ref(&self, owner: SymbolId, name: &str) -> Ref<'a> {
        if let Some(i) = self.variants(owner).and_then(|vs| vs.iter().position(|v| v.name == name))
        {
            return Ref::Variant(owner, i);
        }
        if let Some(i) = self.fields(owner).and_then(|fs| fs.iter().position(|f| f.name == name)) {
            return Ref::Field(owner, i);
        }
        Ref::Method(owner, name.to_owned())
    }

    /// The innermost `#for` around `offset` whose field is called `name`, by its condition.
    fn loop_field(&self, file: FileId, offset: u32, name: &str) -> Option<(&'a Body, ExprId)> {
        let around = self.bodies(file).field_loops.at(offset);
        let called = |(b, c): &(&'a Body, ExprId)| self.field_name(b, *c) == Some(name);
        around.into_iter().map(|(_, l)| l).rfind(called)
    }

    /// What the `#for` with this condition calls its field.
    fn field_name(&self, b: &'a Body, cond: ExprId) -> Option<&'a str> {
        let ExprKind::Fields { name, .. } = &b.expr(cond).kind else { return None };
        self.a.map.get(b.file).text().get(name.range())
    }

    /// `f: Serialize in T::fields`, as its loop declares it.
    fn field_header(&self, b: &'a Body, cond: ExprId) -> Option<String> {
        let ExprKind::Fields { bounds, .. } = &b.expr(cond).kind else { return None };
        let table = self.table?;
        let bounds: Vec<String> =
            bounds.iter().map(|t| dz_check::trait_ref_name(self.res, table, t)).collect();
        let bounds = match bounds.is_empty() {
            true => String::new(),
            false => format!(": {}", bounds.join(" + ")),
        };
        // As written: `Self` in a trait has the trait's name as a type.
        let over = self.a.map.get(b.file).text().get(b.expr(cond).span.range())?;
        Some(format!("{}{bounds} in {over}", self.field_name(b, cond)?))
    }

    fn name(&self, r: &Ref<'a>) -> Option<String> {
        Some(match r {
            Ref::Local(b, l) => b.local(*l).name.clone(),
            Ref::LoopField(b, c) => self.field_name(b, *c)?.to_owned(),
            Ref::Symbol(s) | Ref::Ctor(s, _) => self.res.symbol(*s).name.clone(),
            Ref::Field(s, i) => self.fields(*s)?.get(*i)?.name.clone(),
            Ref::VariantField(s, v, i) => self.variants(*s)?.get(*v)?.fields.get(*i)?.name.clone(),
            Ref::Variant(s, v) => self.variants(*s)?.get(*v)?.name.clone(),
            Ref::Method(_, n) => n.clone(),
        })
    }

    fn definition(&self, r: &Ref<'a>) -> Option<(FileId, Span)> {
        let file_of = |s: &SymbolId| self.res.symbol(*s).file;
        let (file, span) = match r {
            Ref::Local(b, l) => return Some((b.file, b.local(*l).span)),
            Ref::LoopField(b, c) => {
                let ExprKind::Fields { name, .. } = b.expr(*c).kind else { return None };
                return Some((b.file, name));
            }
            Ref::Symbol(s) => (file_of(s), self.res.symbol(*s).span),
            Ref::Field(s, i) => (file_of(s), self.fields(*s)?.get(*i)?.span),
            Ref::VariantField(s, v, i) => {
                (file_of(s), self.variants(*s)?.get(*v)?.fields.get(*i)?.span)
            }
            Ref::Variant(s, v) => (file_of(s), self.variants(*s)?.get(*v)?.span),
            Ref::Ctor(s, i) => (file_of(s), self.table?.struct_sig(*s)?.ctors.get(*i)?.span),
            Ref::Method(s, n) => {
                let found = self.methods_of(*s).iter().find(|(_, d)| &d.name == n).cloned();
                let (file, d) = found.or_else(|| self.assoc_const(*s, n))?;
                return Some((file, d.name_span));
            }
        };
        Some((file, self.name_span(file, span, &self.name(r)?)))
    }

    /// What may come next at `offset` inside a macro's invocation in `text`, the buffer of
    /// `file` (T-0028). The macro is found by its name among the program's declarations,
    /// one in the file's own module first.
    fn macro_next(&self, file: FileId, text: &str, offset: u32) -> Option<dz_macro::next::Next> {
        let module =
            self.a.files.iter().find(|(_, fs)| fs.iter().any(|f| f.file == file)).map(|(m, _)| *m);
        let decl_of = |call: &dz_ast::MacroCall| {
            let mut found = None;
            for (m, files) in &self.a.files {
                for item in files.iter().flat_map(|f| &f.ast.items) {
                    let ItemKind::Macro(d) = &item.kind else { continue };
                    if d.name.name == call.name() && (found.is_none() || Some(*m) == module) {
                        found = Some(d.clone());
                    }
                }
            }
            found
        };
        dz_macro::next::next_at(file, text, offset, &decl_of)
    }

    fn hover(&self, r: &Ref<'a>) -> Option<String> {
        let shown = self.declared_hover(r)?;
        Some(match self.memory_notes(r) {
            Some(notes) => format!("{shown}\n\n{notes}"),
            None => shown,
        })
    }

    /// What hover says of where a value is (T-0071, T-0605): a type's size and alignment as
    /// the C output lays it out, a field's offset in its struct, that a pointer to a trait is
    /// two words, and that an `own` field makes its struct the owner of what it points at.
    fn memory_notes(&self, r: &Ref<'a>) -> Option<String> {
        let mut notes = Vec::new();
        match r {
            // A name a closure captured is held by reference, which its hover says.
            Ref::Local(b, l) if !b.params[..b.captures].contains(l) => {
                let ty = &b.local(*l).ty;
                notes.extend(self.pointer_note(ty));
                notes.extend(self.size_note(ty));
            }
            Ref::Symbol(s) => {
                let kind = self.res.symbol(*s).kind;
                let typed =
                    matches!(kind, SymbolKind::Struct | SymbolKind::Union | SymbolKind::Enum);
                // A generic type has a size only once its arguments are given: its uses say it.
                if typed && self.table?.type_params(*s).is_empty() {
                    notes.extend(self.size_note(&Ty::plain(*s)));
                }
            }
            Ref::Field(s, i) => {
                let f = self.fields(*s)?.get(*i)?;
                notes.extend(self.own_note(*s, &f.ty));
                notes.extend(self.pointer_note(&f.ty));
                let at = (self.table?.type_params(*s).is_empty())
                    .then(|| self.layout(&Ty::plain(*s)))
                    .flatten()
                    .and_then(|l| l.field(&f.name).cloned());
                match at {
                    Some(at) => notes.push(format!("offset {}, size {}", at.offset, at.size)),
                    None => notes.extend(self.size_note(&f.ty)),
                }
            }
            _ => {}
        }
        (!notes.is_empty()).then(|| notes.join("\n\n"))
    }

    /// `ty` as the C output lays it out, for the machine the editor runs on (T-0071).
    fn layout(&self, ty: &Ty) -> Option<dz_c::sizes::Layout> {
        let a = self.a;
        let target = dz_c::sizes::Target::host();
        let (ws, table, hir, mono) = (a.ws.as_ref()?, self.table?, self.hir?, a.mono.as_ref()?);
        dz_c::sizes::layout_of(ws, self.res, table, hir, mono, &a.map, placed(a), ty, target)
    }

    fn size_note(&self, ty: &Ty) -> Option<String> {
        let l = self.layout(ty)?;
        Some(format!("size {}, align {}", l.size, l.align))
    }

    /// A pointer to a trait is the value's address and its trait's table, two words, where a
    /// pointer to a type is one (spec §7.6); a thin trait's, as `^Allocator`, is one word, its
    /// table the first thing in the value (D-0103).
    fn pointer_note(&self, ty: &Ty) -> Option<String> {
        let (Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } | Ty::Ref { inner, .. }) = ty else {
            return None;
        };
        let Ty::Named { sym, args } = &**inner else { return None };
        if !args.is_empty() || self.res.symbol(*sym).kind != SymbolKind::Trait {
            return None;
        }
        let pointer = dz_c::sizes::Target::host().pointer;
        Some(match self.layout(ty) {
            Some(l) if l.size == pointer => {
                "one word: the value's address; its trait's table is the first thing in the value"
                    .to_owned()
            }
            _ => "two words: the value's address and its trait's table".to_owned(),
        })
    }

    /// An `own` field is one pointer; what it says is that the struct holding it owns what
    /// it points at, frees it in its `drop`, and so moves rather than copies (spec §6.2).
    fn own_note(&self, owner: SymbolId, ty: &Ty) -> Option<String> {
        if !matches!(ty, Ty::OwnPtr { .. }) {
            return None;
        }
        let name = &self.res.symbol(owner).name;
        Some(format!(
            "own: one pointer, and `{name}` owns what it points at: its `drop` frees it, so \
             the struct moves and is not copied"
        ))
    }

    /// The hover as the declaration reads: a local's type, or what the declaration says.
    fn declared_hover(&self, r: &Ref<'a>) -> Option<String> {
        if let Ref::LoopField(b, c) = r {
            let f = self.field_name(b, *c)?;
            let header = code(&format!("#for {}", self.field_header(b, *c)?));
            return Some(format!(
                "{header}\n\nEach field in turn: `{f}.name()` is its name, `{f}::Type` its type, \
                 and `x[{f}]` the field of `x` (spec §13.6)."
            ));
        }
        if let Ref::Local(b, l) = r {
            let local = b.local(*l);
            // A name a closure captured is the binding around it, held by reference.
            if b.params[..b.captures].contains(l) {
                let held = match &local.ty {
                    Ty::Ref { inner, .. } => (**inner).clone(),
                    other => other.clone(),
                };
                let ty = type_name(self.res, &held);
                let note = format!("captured by the closure as {}", capture_name(local));
                return Some(format!("{}\n\n{note}", code(&format!("{}: {ty}", local.name))));
            }
            let ty = type_name(self.res, &local.ty);
            return Some(code(&match local.kind {
                LocalKind::Param => format!("{}: {ty}", local.name),
                _ if local.mutable => format!("let mut {}: {ty}", local.name),
                _ => format!("let {}: {ty}", local.name),
            }));
        }
        // An imported declaration is not written in Dazzle anywhere, so there is no source
        // to quote: its signature is rebuilt from the types the checker gave it, and its
        // documentation comes from the header (spec §15.2).
        if let Ref::Symbol(s) = r {
            if let Some(h) = self.foreign_hover(*s) {
                return Some(h);
            }
        }
        let (file, span) = self.definition(r)?;
        self.decl_at(file, span).map(|d| render(&d))
    }

    /// What an imported C or C++ name is, as Dazzle sees it, with the header's own comment.
    fn foreign_hover(&self, sym: SymbolId) -> Option<String> {
        let (head, docs, cpp, module) = self.foreign_decl(sym)?;
        // Where it came from, since the file it is "declared" in is a C header.
        let mut out = code(&format!("{head}\n// {cpp}, from {module}"));
        if !docs.is_empty() {
            out.push_str("\n\n---\n\n");
            out.push_str(&doxygen(&docs));
        }
        Some(out)
    }

    /// An imported declaration written the way Dazzle would write it, its documentation, its
    /// C++ path, and the header it came from.
    ///
    /// There is no Dazzle source to quote — the declaration is in a C or C++ header — so the
    /// signature is rebuilt from the types the checker gave it. Hover and signature help both
    /// need it, and must agree (spec §15.2).
    fn foreign_decl(&self, sym: SymbolId) -> Option<(String, String, String, String)> {
        let cpp = self.res.cpp_path(sym)?.to_owned();
        let symbol = self.res.symbol(sym);
        let module = self.a.ws.as_ref()?.module(symbol.module);
        let decl = module.foreign.as_ref()?.header.decls.iter().find(|d| d.cpp == cpp)?;

        let head = match self.table.and_then(|t| t.get(sym)) {
            Some(ItemSig::Fn(sig)) => {
                let params: Vec<String> = sig
                    .params
                    .iter()
                    .map(|p| format!("{}: {}", p.name, type_name(self.res, &p.ty)))
                    .collect();
                let ret = type_name(self.res, &sig.ret);
                let arrow = if ret == "void" { String::new() } else { format!(" -> {ret}") };
                format!("fn {}({}){arrow}", symbol.name, params.join(", "))
            }
            Some(ItemSig::Const(ty)) => {
                format!("const {}: {}", symbol.name, type_name(self.res, ty))
            }
            Some(ItemSig::Static(ty)) => {
                format!("static {}: {}", symbol.name, type_name(self.res, ty))
            }
            Some(ItemSig::Enum { variants, .. }) => {
                let names: Vec<&str> = variants.iter().map(|v| v.name.as_str()).collect();
                format!("enum {} {{ {} }}", symbol.name, names.join(", "))
            }
            Some(ItemSig::Struct(s)) if s.opaque => {
                format!("struct {}   // a handle: used behind ^T", symbol.name)
            }
            Some(ItemSig::Struct(s)) => {
                let fields: Vec<String> = s
                    .fields
                    .iter()
                    .map(|f| format!("    {}: {},", f.name, type_name(self.res, &f.ty)))
                    .collect();
                let word = if s.is_union { "union" } else { "struct" };
                if fields.is_empty() {
                    format!("{word} {}", symbol.name)
                } else {
                    format!("{word} {} {{\n{}\n}}", symbol.name, fields.join("\n"))
                }
            }
            _ => symbol.name.clone(),
        };
        Some((head, decl.docs.clone(), cpp, module.name.clone()))
    }

    /// `Type::NAME`: a constant declared in a type (spec §7.3), reached only through
    /// the type's name, so it is not among the members a value's `.` offers.
    fn assoc_const(&self, owner: SymbolId, name: &str) -> Option<(FileId, Decl)> {
        let sym = self.res.symbol(owner);
        let own = self.outline(sym.file);
        let (d, _) = own.named(sym.span, |_| true)?;
        let c = d.children.iter().find(|c| c.kind == DeclKind::Const && c.name == name)?;
        Some((sym.file, c.clone()))
    }

    /// The outline's entry for one implementation: the `impl` in its file whose trait, as
    /// written, is where the checker's record points.
    fn impl_decl(&self, imp: &dz_check::ImplSig) -> Option<Decl> {
        let decls = self.outline(imp.file);
        decls.named(imp.span, |d| d.kind == DeclKind::Impl).map(|(d, _)| d.clone())
    }

    /// The outline's entry for a declared symbol: a type, a trait.
    fn decl_of(&self, sym: SymbolId) -> Option<(FileId, Decl)> {
        let s = self.res.symbol(sym);
        let decls = self.outline(s.file);
        let (d, _) = decls.named(s.span, |_| true)?;
        Some((s.file, d.clone()))
    }

    /// The methods a value of this type can call, as declarations: those written in its own
    /// body (or a trait's), those in its `impl`s, then defaults inherited from the traits
    /// it implements (spec §7.6). Implementations are the checker's, matched by the type
    /// they resolved to; by name only when the program did not get as far as checking.
    fn methods_of(&self, owner: SymbolId) -> Methods {
        if let Some(m) = self.methods.borrow().get(&owner) {
            return m.clone();
        }
        let m = Rc::new(self.find_methods(owner));
        self.methods.borrow_mut().insert(owner, m.clone());
        m
    }

    fn find_methods(&self, owner: SymbolId) -> Vec<(FileId, Decl)> {
        let sym = self.res.symbol(owner);
        let mut out = Vec::new();
        let own = self.outline(sym.file);
        if let Some((d, _)) = own.named(sym.span, |_| true) {
            out.extend(
                d.children
                    .iter()
                    .filter(|c| c.kind == DeclKind::Method)
                    .map(|c| (sym.file, c.clone())),
            );
        }
        // The struct's methods written in `impl World { … }` blocks, each in its own file of
        // the struct's module (spec §7.3, D-0139).
        for f in self.all_files() {
            if self.res.module_of_file(f) != Some(sym.module) {
                continue;
            }
            for d in self.decls(f).iter() {
                let block = d.kind == DeclKind::Impl && d.impl_trait.is_none();
                if block && d.impl_for.as_deref() == Some(sym.name.as_str()) {
                    out.extend(
                        d.children
                            .iter()
                            .filter(|c| c.kind == DeclKind::Method)
                            .map(|c| (f, c.clone())),
                    );
                }
            }
        }
        // The checker's record of each implementation's target and trait, so two types of
        // one name in two modules keep their methods apart (T-0024).
        if let Some(table) = self.table {
            let mut traits: Vec<SymbolId> = Vec::new();
            for imp in table.impls() {
                if !matches!(imp.self_ty, Ty::Named { sym, .. } if sym == owner) {
                    continue;
                }
                if let Some(d) = self.impl_decl(imp) {
                    out.extend(
                        d.children
                            .iter()
                            .filter(|c| c.kind == DeclKind::Method)
                            .map(|c| (imp.file, c.clone())),
                    );
                }
                let t = imp.trait_ref.trait_sym;
                if !traits.contains(&t) {
                    traits.push(t);
                }
            }
            for t in traits {
                if let Some((f, d)) = self.decl_of(t) {
                    out.extend(
                        d.children
                            .iter()
                            .filter(|c| c.kind == DeclKind::Method)
                            .map(|c| (f, c.clone())),
                    );
                }
            }
            return out;
        }
        let files = self.all_files();
        let mut traits = Vec::new();
        for &f in &files {
            for d in self.decls(f).iter() {
                if d.kind == DeclKind::Impl && d.impl_for.as_deref() == Some(sym.name.as_str()) {
                    out.extend(
                        d.children
                            .iter()
                            .filter(|c| c.kind == DeclKind::Method)
                            .map(|c| (f, c.clone())),
                    );
                    traits.extend(d.impl_trait.clone());
                }
            }
        }
        for &f in &files {
            for d in self.decls(f).iter() {
                if d.kind == DeclKind::Trait && traits.contains(&d.name) {
                    out.extend(
                        d.children
                            .iter()
                            .filter(|c| c.kind == DeclKind::Method)
                            .map(|c| (f, c.clone())),
                    );
                }
            }
        }
        out
    }

    // --- completion ------------------------------------------------------------------

    /// The innermost body whose block contains `offset`.
    fn body_at(&self, file: FileId, offset: u32) -> Option<&'a Body> {
        self.hir?
            .bodies_and_closures()
            .map(|(_, b)| b)
            .filter(|b| b.file == file)
            .filter(|b| {
                let s = b.block(b.root).span;
                s.start <= offset && offset <= s.end
            })
            .min_by_key(|b| b.block(b.root).span.len())
    }

    /// The receiver of a `.` at byte `dot`: the widest expression that ends right there.
    /// This is the half-written line itself, checked, so `a.b().` is as easy as `a.`.
    fn receiver(&self, file: FileId, dot: u32) -> Option<(&'a Body, Ty)> {
        let hir = self.hir?;
        hir.bodies_and_closures()
            .map(|(_, b)| b)
            .filter(|b| b.file == file)
            .flat_map(|b| b.exprs.iter().map(move |e| (b, e)))
            .filter(|(_, e)| {
                e.span.end == dot && !e.span.is_empty() && !matches!(e.kind, ExprKind::Error)
            })
            .max_by_key(|(_, e)| e.span.len())
            .map(|(b, e)| (b, e.ty.clone()))
    }

    /// The type wanted where a `.` at byte `dot` begins a value, `.Variant` or `.NAME` (spec
    /// §7.3, §7.4, D-0175): the checker types the expression that starts there as what is
    /// wanted, a missing or unknown name included. An optional wanted is its value's type.
    fn wanted_at_dot(&self, file: FileId, dot: u32) -> Option<Ty> {
        let hir = self.hir?;
        hir.bodies_and_closures()
            .map(|(_, b)| b)
            .filter(|b| b.file == file)
            .flat_map(|b| b.exprs.iter())
            .filter(|e| e.span.start == dot && e.span.end > dot)
            .min_by_key(|e| e.span.len())
            .map(|e| match &e.ty {
                Ty::Optional(inner) => (**inner).clone(),
                t => t.clone(),
            })
            .filter(|t| t.named().is_some())
    }

    /// What a `.` may name where a `want` is wanted: an enum's or a union's variants, or a
    /// struct's constants of its own type (D-0175).
    fn dot_values(&self, want: &Ty, out: &mut Completions) {
        let Some(sym) = want.named() else { return };
        let owner = self.res.symbol(sym).name.clone();
        match self.table.and_then(|t| t.get(sym)) {
            Some(ItemSig::Enum { variants, .. }) | Some(ItemSig::Union { variants, .. }) => {
                for v in variants {
                    out.push(
                        &v.name,
                        CompletionKind::Variant,
                        Some(format!("{owner}::{}", v.name)),
                    );
                }
            }
            Some(ItemSig::Struct(st)) => {
                for c in st.consts.iter().filter(|c| c.vis != Vis::Private) {
                    if c.ty.named() == Some(sym) {
                        let detail = format!("{owner}::{}: {}", c.name, type_name(self.res, &c.ty));
                        out.push(&c.name, CompletionKind::Constant, Some(detail));
                    }
                }
            }
            _ => {}
        }
    }

    fn symbol_completion(&self, s: SymbolId, out: &mut Completions) {
        let (kind, detail) = self.symbol_kind_detail(s);
        let name = &self.res.symbol(s).name;
        if kind == CompletionKind::Macro {
            // Choosing a macro writes it as it is invoked: `max!` or `#machine` (spec §12.5).
            let written = dz_ast::macro_spelling(!is_decl_macro(detail.as_deref()), name);
            out.push_written(name, kind, detail, &written);
        } else {
            out.push(name, kind, detail);
        }
    }

    fn symbol_kind_detail(&self, s: SymbolId) -> (CompletionKind, Option<String>) {
        let sym = self.res.symbol(s);
        let kind = match sym.kind {
            SymbolKind::Struct => CompletionKind::Struct,
            SymbolKind::Union | SymbolKind::Enum => CompletionKind::Enum,
            SymbolKind::Trait => CompletionKind::Trait,
            SymbolKind::Fn => CompletionKind::Function,
            SymbolKind::Const => CompletionKind::Constant,
            SymbolKind::Static => CompletionKind::Variable,
            SymbolKind::Macro => CompletionKind::Macro,
            // A C++ namespace is a scope to reach through, which is what a module is here.
            SymbolKind::Namespace => CompletionKind::Module,
            SymbolKind::TypeAlias => CompletionKind::Type,
        };
        let detail = self.decl_at(sym.file, sym.span).map(|d| d.header);
        (kind, detail)
    }

    /// A signature as its declaration writes it, ties and `kills` clause included: what a
    /// call may end is part of what a caller needs to know before choosing it (spec §6.7).
    fn signature(&self, name: &str, f: &FnSig) -> String {
        let in_tie = |t: &Option<dz_ast::TiePath>| match t {
            Some(t) => format!(" in {}", dz_ast::dump::tie_path_str(t)),
            None => String::new(),
        };
        let params = f
            .params
            .iter()
            .map(|p| format!("{}: {}{}", p.name, type_name(self.res, &p.ty), in_tie(&p.tie)))
            .collect::<Vec<_>>()
            .join(", ");
        let kills = format!(
            "{}{}{}",
            dz_ast::dump::kills_str(&f.kills, false),
            dz_ast::dump::sends_str(&f.sends),
            dz_ast::dump::lends_str(&f.lends, false)
        );
        if f.ret == Ty::Void && !f.fallible {
            return format!("fn {name}({params}){kills}");
        }
        let arrow = if f.fallible { "!->" } else { "->" };
        let ret = type_name(self.res, &f.ret);
        // A view's `in` and an owned result's `in … @home` are one clause as written (D-0097).
        let ties: Vec<_> = f.ret_ties.iter().chain(&f.ret_home).cloned().collect();
        format!("fn {name}({params}) {arrow} {ret}{}{kills}", dz_ast::dump::in_str(&ties))
    }

    /// Fields and methods of a struct, or a union's methods (spec §7.5); its private ones
    /// only from inside it (spec §4).
    /// `values`: only what is called on a value, `list.push`, and not `List::with_capacity`.
    fn type_members(&self, owner: SymbolId, private: bool, values: bool, out: &mut Completions) {
        let Some(sig) = self.table.and_then(|t| t.methods_sig(owner)) else { return };
        for f in &sig.fields {
            if private || f.vis != Vis::Private {
                out.push(&f.name, CompletionKind::Field, Some(type_name(self.res, &f.ty)));
            }
        }
        for key in &sig.method_keys {
            let Some(m) = sig.methods.get(key) else { continue };
            if (private || m.vis != Vis::Private) && !(values && m.takes_self.is_none()) {
                let name = ident_prefix(key);
                out.push(name, CompletionKind::Method, Some(self.signature(name, m)));
            }
        }
    }

    /// The locals of `body` a name typed at `offset` may mean, latest first, so a shadowing `let`
    /// wins the one slot per name: declared before it, in a block not ended yet. Every local
    /// declared above was offered, those of the loop just closed among them (T-0859).
    fn locals_at(&self, body: &'a Body, offset: u32) -> Vec<&'a Local> {
        // What a pattern binds lives in the block after it, not in the one it is written in.
        let mut bound: HashMap<LocalId, BlockId> = HashMap::new();
        for s in &body.stmts {
            if let StmtKind::For { bindings, body: block, .. } = &s.kind {
                bound.extend(bindings.iter().flatten().map(|l| (*l, *block)));
            }
        }
        for e in &body.exprs {
            match &e.kind {
                ExprKind::IfLet { binding, then, .. } => {
                    bound.insert(*binding, *then);
                }
                ExprKind::Switch { arms, .. } => {
                    bound.extend(arms.iter().filter_map(|a| Some((a.binding?, a.body))));
                }
                ExprKind::Or { clause: OrClause::Block { binding: Some(l), body }, .. } => {
                    bound.insert(*l, *body);
                }
                _ => {}
            }
        }
        let within = |s: Span, at: u32| s.start <= at && at <= s.end;
        let alive = |i: usize, l: &Local| {
            if l.kind == LocalKind::Param {
                return true;
            }
            let block = match bound.get(&LocalId(i as u32)) {
                Some(b) => Some(body.block(*b).span),
                None => body
                    .blocks
                    .iter()
                    .map(|b| b.span)
                    .filter(|s| within(*s, l.span.start))
                    .min_by_key(|s| s.len()),
            };
            block.is_none_or(|s| within(s, offset))
        };
        let locals = body.locals.iter().enumerate().rev();
        locals.filter(|(i, l)| l.span.start <= offset && alive(*i, l)).map(|(_, l)| l).collect()
    }

    /// The type parameters in scope at `offset`: those of the declarations around it.
    fn type_params_at(&self, file: FileId, offset: u32, out: &mut Completions) {
        let Some(parsed) = self.a.files.values().flatten().find(|f| f.file == file) else { return };
        let within = |s: Span| s.start <= offset && offset <= s.end;
        let mut add = |g: &dz_ast::Generics| {
            for p in &g.params {
                out.push(&p.name.name, CompletionKind::Type, None);
            }
        };
        let mut items = Vec::new();
        for item in &parsed.ast.items {
            every_branch(
                item,
                &|i: &Item| match &i.kind {
                    ItemKind::CfgIf(c) => Some(c),
                    _ => None,
                },
                &mut items,
            );
        }
        for item in items.into_iter().filter(|i| within(i.span)) {
            let members = match &item.kind {
                ItemKind::Fn(f) => {
                    add(&f.generics);
                    continue;
                }
                ItemKind::Struct(s) => {
                    add(&s.generics);
                    &s.members
                }
                ItemKind::Union(u) => {
                    add(&u.generics);
                    &u.methods
                }
                ItemKind::Trait(t) => {
                    add(&t.generics);
                    &t.items
                }
                ItemKind::Impl(i) => {
                    add(&i.generics);
                    &i.items
                }
                _ => continue,
            };
            for m in members.iter().filter(|m| m.file.is_none() && within(m.span)) {
                if let MemberKind::Fn(f) | MemberKind::Ctor(f) = &m.kind {
                    add(&f.generics);
                }
            }
        }
    }

    /// The type whose body, or whose `impl`, holds `offset`: what is private to it may be named
    /// there, in a function that takes no `self` too.
    fn enclosing_type(&self, file: FileId, offset: u32) -> Option<SymbolId> {
        let module = self.module_of(file)?;
        let decls = self.decls(file);
        let d = decls.iter().find(|d| d.span.start <= offset && offset <= d.span.end)?;
        match d.kind {
            DeclKind::Struct | DeclKind::Union => self.res.lookup(module, &d.name),
            DeclKind::Impl => self.res.lookup(module, d.impl_for.as_deref()?),
            _ => None,
        }
    }

    /// The fields a struct literal, or a union variant's, has yet to be given (spec §17.4).
    fn literal_fields(
        &self,
        file: FileId,
        lit: &context::Literal,
        offset: u32,
        out: &mut Completions,
    ) {
        let Some(module) = self.module_of(file) else { return };
        let path: Vec<&str> = lit.path.iter().map(String::as_str).collect();
        let own = self.enclosing_type(file, offset);
        let named = |path: &[&str]| -> Option<SymbolId> {
            let (mut sym, rest) = match self.res.module_prefix(file, path) {
                Some((_, used)) if used == path.len() => return None,
                Some((m, used)) => (self.res.lookup(m, path[used]), &path[used + 1..]),
                None if path[0] == "Self" => (own, &path[1..]),
                None => (self.res.lookup_in_file(module, file, path[0]), &path[1..]),
            };
            for seg in rest {
                sym = sym.and_then(|s| self.res.inner(s, seg));
            }
            sym
        };
        let variant_fields = || {
            let (name, owner) = path.split_last().filter(|(_, owner)| !owner.is_empty())?;
            let variant = self.variants(named(owner)?)?.iter().find(|v| v.name == *name)?;
            match variant.carries {
                Some(s) => self.fields(s),
                None => Some(variant.fields.as_slice()),
            }
        };
        let sym = named(&path);
        let fields = sym.and_then(|s| self.fields(s)).or_else(variant_fields);
        for f in fields.unwrap_or_default() {
            let shown = f.vis != Vis::Private || sym.is_none() || sym == own;
            if shown && !lit.given.contains(&f.name) {
                out.push(&f.name, CompletionKind::Field, Some(type_name(self.res, &f.ty)));
            }
        }
    }

    /// The variants a `case` may still name (spec §10.3, §17.4). `text` is the text completed: the
    /// `switch`'s subject is read where this analysis has it, which is the same place as long as
    /// nothing before it changed since.
    fn case_variants(
        &self,
        file: FileId,
        text: &str,
        arm: &context::CaseArm,
        out: &mut Completions,
    ) -> bool {
        let (start, end) = arm.subject;
        let seen = self.a.map.get(file).text();
        if seen.as_bytes().get(..end as usize) != text.as_bytes().get(..end as usize) {
            return false;
        }
        let Some(hir) = self.hir else { return false };
        let subject = hir
            .bodies_and_closures()
            .map(|(_, b)| b)
            .filter(|b| b.file == file)
            .flat_map(|b| b.exprs.iter().map(move |e| (b, e)))
            .filter(|(_, e)| start <= e.span.start && e.span.end <= end && !e.span.is_empty())
            .max_by_key(|(_, e)| e.span.len());
        let Some((body, e)) = subject else { return false };
        let Some(Adt::Struct(sym)) = self.adt_in(body, &e.ty) else { return false };
        let Some(variants) = self.variants(sym) else { return false };
        let owner = &self.res.symbol(sym).name;
        for v in variants.iter().filter(|v| !arm.given.contains(&v.name)) {
            let detail = Some(format!("{owner}::{}", v.name));
            out.push(&v.name, CompletionKind::Variant, detail);
        }
        true
    }

    /// What a value of a type with no declaration, `str` or `f32`, can be called with: the traits
    /// the language gives it, and the `impl`s written for it (T-0414, T-0859).
    fn builtin_methods(&self, ty: &Ty, out: &mut Completions) {
        fn reached(ty: &Ty) -> &Ty {
            match ty {
                Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => {
                    reached(inner)
                }
                _ => ty,
            }
        }
        let ty = reached(ty);
        let Some(table) = self.table else { return };
        let mut offer = |d: &Decl| {
            if d.kind == DeclKind::Method && takes_self(&d.header) && d.name != "drop" {
                out.push(&d.name, CompletionKind::Method, Some(d.header.clone()));
            }
        };
        let name = type_name(self.res, ty);
        for &given in api::GIVEN {
            if dz_check::language_implements(&name, given) {
                let decl = table.prelude_trait_named(given).and_then(|t| self.decl_of(t));
                decl.iter().flat_map(|(_, d)| &d.children).for_each(&mut offer);
            }
        }
        for imp in table.impls() {
            let same = match (reached(&imp.self_ty), ty) {
                (
                    Ty::Slice { elem: of, .. } | Ty::Array { elem: of, .. },
                    Ty::Slice { elem, .. } | Ty::Array { elem, .. },
                ) => matches!(**of, Ty::Param(_)) || of == elem,
                (Ty::Named { .. } | Ty::Param(_), _) => false,
                (of, ty) => of == ty,
            };
            // `impl Mul<Vec2> for f32` is an operator, written as one.
            if !same || !imp.trait_ref.args.is_empty() {
                continue;
            }
            let written = self.impl_decl(imp);
            let defaults = self.decl_of(imp.trait_ref.trait_sym).map(|(_, d)| d);
            for d in written.iter().chain(&defaults).flat_map(|d| &d.children) {
                offer(d);
            }
        }
    }

    /// Everything reachable with `.` on a value of type `ty`, seen from inside `body`.
    fn members_of(&self, body: &Body, ty: &Ty, out: &mut Completions) {
        let start = body.block(body.root).span.start;
        let owner = self.self_type(body).or_else(|| self.enclosing_type(body.file, start));
        match self.adt_in(body, ty) {
            Some(Adt::Struct(s)) => {
                self.type_members(s, owner == Some(s), true, out);
                for m in self.callable(s, owner == Some(s)) {
                    if takes_self(&m.header) {
                        out.push(&m.name, CompletionKind::Method, Some(m.header));
                    }
                }
            }
            Some(Adt::Variant(s, v)) => {
                if let Some(variant) = self.variants(s).and_then(|vs| vs.get(v)) {
                    for f in &variant.fields {
                        out.push(&f.name, CompletionKind::Field, Some(type_name(self.res, &f.ty)));
                    }
                }
            }
            None => match peel(ty) {
                // A generic parameter can do what its bounds say (spec §8.1).
                Ty::Param(p) => {
                    let Some(table) = self.table else { return };
                    for b in table.trait_closure(table.bounds_of(p), peel(ty)) {
                        for (_, d) in self.methods_of(b.trait_sym).iter() {
                            if takes_self(&d.header) {
                                out.push(&d.name, CompletionKind::Method, Some(d.header.clone()));
                            }
                        }
                    }
                }
                Ty::Array { .. } | Ty::Slice { .. } => {
                    out.push("len", CompletionKind::Field, Some("usize".to_owned()));
                    out.push("ptr", CompletionKind::Field, None);
                    self.builtin_methods(ty, out);
                }
                _ => self.builtin_methods(ty, out),
            },
        }
    }

    /// After `recv.`, finding `recv` by name — for when the text being completed is not the
    /// text this analysis saw. Says whether it found the receiver.
    fn members_by_name(
        &self,
        file: FileId,
        recv: &str,
        offset: u32,
        out: &mut Completions,
    ) -> bool {
        let Some(body) = self.body_at(file, offset) else { return false };
        let local = self.locals_at(body, offset).into_iter().find(|l| l.name == recv);
        // `f.` on a `#for`'s field, but for a local of its name declared inside the loop.
        if let Some((b, c)) = self.loop_field(file, offset, recv) {
            let ExprKind::Fields { name, .. } = b.expr(c).kind else { return false };
            if local.is_none_or(|l| l.span.start < name.start) {
                out.push("name", CompletionKind::Method, Some("fn name() -> &str".to_owned()));
                return true;
            }
        }
        let ty = match local {
            Some(l) => l.ty.clone(),
            None => {
                let owner = self.self_type(body);
                let field = owner.and_then(|o| self.fields(o)?.iter().find(|f| f.name == recv));
                match field {
                    Some(f) => f.ty.clone(),
                    None => return false,
                }
            }
        };
        self.members_of(body, &ty, out);
        true
    }

    fn complete_scope(&self, file: FileId, offset: u32, out: &mut Completions) {
        let Some(module) = self.module_of(file) else { return };
        if let Some(body) = self.body_at(file, offset) {
            for l in self.locals_at(body, offset) {
                out.push(&l.name, CompletionKind::Variable, Some(type_name(self.res, &l.ty)));
            }
            for (_, (b, c)) in self.bodies(file).field_loops.at(offset).into_iter().rev() {
                if let Some(name) = self.field_name(b, c) {
                    out.push(name, CompletionKind::Variable, self.field_header(b, c));
                }
            }
            if let Some(owner) = self.self_type(body) {
                self.type_members(owner, true, false, out);
            }
        }
        self.type_params_at(file, offset, out);
        // In the order a bare name is looked for (spec §3.2), so the one it means takes the
        // single slot a label gets.
        for (_, s) in self.res.module_items(module) {
            self.symbol_completion(s, out);
        }
        if let Some(imports) = self.res.imports.get(&file) {
            for &s in imports.unqualified.values() {
                self.symbol_completion(s, out);
            }
            for alias in imports.module_aliases.keys() {
                out.push(alias, CompletionKind::Module, None);
            }
        }
        let Some(names) = self.res.names.get(&module) else { return };
        for &s in names.picks.values() {
            self.symbol_completion(s, out);
        }
        for key in names.deps.keys() {
            out.push(key, CompletionKind::Module, None);
        }
        for m in &names.opened {
            for s in self.exports(*m, module) {
                // A name two opened dependencies export means neither; offering it would
                // offer an error (DZ0310).
                let name = &self.res.symbol(s).name;
                if matches!(
                    self.res.find_opened(module, &names.opened, name),
                    dz_resolve::Opened::One(_)
                ) {
                    self.symbol_completion(s, out);
                }
            }
        }
    }

    /// What `module` exports that `viewer` may name, in a stable order.
    fn exports(&self, module: ModuleId, viewer: ModuleId) -> Vec<SymbolId> {
        let mut out: Vec<SymbolId> = self
            .res
            .module_items(module)
            .into_iter()
            .map(|(_, s)| s)
            .filter(|s| {
                let sym = self.res.symbol(*s);
                dz_resolve::visible_from(sym.vis, sym.module, viewer)
            })
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// The names of dependencies the manifest does not open, matching `typed`, each to be
    /// written with its key: typing `DrawLi` offers `rl::DrawLine` (spec §3.2, §17.4). A
    /// name already in scope bare is not offered again.
    fn complete_through_keys(&self, file: FileId, typed: &str, out: &mut Completions) {
        let Some(module) = self.module_of(file) else { return };
        let Some(names) = self.res.names.get(&module) else { return };
        let mut keys: Vec<(&String, &ModuleId)> = names.deps.iter().collect();
        keys.sort();
        for (key, m) in keys {
            let opened = names.opened.contains(m);
            for s in self.exports(*m, module) {
                let sym = self.res.symbol(s);
                if !fuzzy_match(typed, &sym.name) || sym.kind == SymbolKind::Namespace {
                    continue;
                }
                // An opened dependency's name is offered bare already — unless another opened
                // one exports it too, when only the qualified spellings compile (DZ0310).
                if opened
                    && !matches!(
                        self.res.find_opened(module, &names.opened, &sym.name),
                        dz_resolve::Opened::Ambiguous(_)
                    )
                {
                    continue;
                }
                let (kind, detail) = self.symbol_kind_detail(s);
                out.push_qualified(key, &sym.name.clone(), kind, detail);
            }
        }
    }

    /// After `head::` — a module's items, or a type's members and compile-time queries.
    /// What can follow a `::`, given every segment written before it.
    ///
    /// The whole prefix, not just the last segment: `rl::MouseButton::` has to find
    /// `MouseButton` in the module `rl` names rather than in this file's own scope, and
    /// `shp::shapes::geom::` walks a C++ namespace per segment (spec §15.2).
    fn complete_path(&self, file: FileId, segments: &[&str], out: &mut Completions) {
        let Some(module) = self.module_of(file) else { return };
        let Some(head) = segments.first() else { return };

        // Modules first: a dependency key, then its public dependencies (spec §3.2).
        let (sym, rest) = match self.res.module_prefix(file, segments) {
            Some((m, used)) if used == segments.len() => {
                // `rl::` — everything the module exports, and what it re-exports.
                for s in self.exports(m, module) {
                    self.symbol_completion(s, out);
                }
                if let Some(names) = self.res.names.get(&m) {
                    for key in names.public.keys() {
                        out.push(key, CompletionKind::Module, None);
                    }
                }
                return;
            }
            Some((m, used)) => (self.res.lookup(m, segments[used]), &segments[used + 1..]),
            None => (self.res.lookup_in_file(module, file, head), &segments[1..]),
        };
        // Each remaining segment is a step into a C++ namespace. A head that resolves to
        // nothing still reaches the type queries below: `T::` on a generic parameter names
        // no symbol and answers them all the same (spec §5.5).
        let mut walked = sym;
        for seg in rest {
            walked = walked.and_then(|s| self.res.inner(s, seg));
        }
        let Some(sym) = walked else {
            for q in TYPE_QUERIES {
                out.push(q, CompletionKind::Constant, None);
            }
            return;
        };
        if self.res.symbol(sym).kind == SymbolKind::Namespace {
            // A namespace holds declarations, which keep their own kinds.
            let names: Vec<String> =
                self.res.symbol(sym).members.iter().map(|m| m.name.clone()).collect();
            for name in names {
                if let Some(inner) = self.res.inner(sym, &name) {
                    self.symbol_completion(inner, out);
                }
            }
            return;
        }
        {
            for m in &self.res.symbol(sym).members {
                let kind = match m.sort {
                    MemberSort::Variant => CompletionKind::Variant,
                    MemberSort::Method => CompletionKind::Method,
                    MemberSort::AssocType => CompletionKind::Type,
                    MemberSort::Const => CompletionKind::Constant,
                    MemberSort::Field | MemberSort::Ctor => continue,
                };
                out.push(&m.name, kind, None);
            }
        }
        // Every type answers these, a generic parameter included (spec §5.5).
        for q in TYPE_QUERIES {
            out.push(q, CompletionKind::Constant, None);
        }
    }
}

// ---------------------------------------------------------------------------
// completion
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CompletionKind {
    Keyword,
    Type,
    Struct,
    Enum,
    Trait,
    Function,
    Method,
    Field,
    Variant,
    Constant,
    Variable,
    Module,
    Macro,
}

#[derive(Clone, Debug)]
pub struct Completion {
    pub label: String,
    pub kind: CompletionKind,
    pub detail: Option<String>,
    /// What choosing it writes, when that is not the label: `rl::DrawLine` for a name of a
    /// dependency the manifest does not open (spec §3.2, §17.4).
    pub insert: Option<String>,
    /// The dependency key it comes from, shown beside it, when it is not in scope bare.
    pub source: Option<String>,
}

/// What [`completion`] offers, and whether the editor must ask again as more is typed —
/// true when names of dependencies that are not opened were left out for want of a prefix
/// to filter them by, since offering every one of a C library's would bury the rest.
#[derive(Debug, Default)]
pub struct CompletionSet {
    pub items: Vec<Completion>,
    pub incomplete: bool,
}

/// The keywords of spec §2.7 a program writes, each held by a test to be the lexer's: not
/// `move`, which is reserved and no longer written (D-0106).
pub const KEYWORDS: &[&str] = &[
    "as",
    "break",
    "case",
    "const",
    "continue",
    "defer",
    "else",
    "enum",
    "extern",
    "false",
    "fn",
    "for",
    "if",
    "ignore",
    "impl",
    "import",
    "in",
    "kills",
    "lends",
    "let",
    "loop",
    "macro",
    "module",
    "mut",
    "none",
    "null",
    "or",
    "override",
    "own",
    "parallel",
    "protected",
    "pub",
    "return",
    "self",
    "Self",
    "sends",
    "static",
    "struct",
    "switch",
    "tie",
    "trait",
    "true",
    "unreachable",
    "union",
    "unsafe",
    "virtual",
    "while",
];

/// One slot per label, first come first served.
#[derive(Default)]
struct Completions {
    items: Vec<Completion>,
    seen: HashSet<String>,
}

impl Completions {
    fn push(&mut self, label: &str, kind: CompletionKind, detail: Option<String>) {
        // A name a macro made up, `fmt·3`, which nobody can write (spec §12.4).
        if label.contains('·') {
            return;
        }
        if self.seen.insert(label.to_owned()) {
            self.items.push(Completion {
                label: label.to_owned(),
                kind,
                detail,
                insert: None,
                source: None,
            });
        }
    }

    /// A name that is written differently from how it is filtered: `println`, which
    /// writes `println!`, and `machine`, which writes `#machine`.
    fn push_written(
        &mut self,
        label: &str,
        kind: CompletionKind,
        detail: Option<String>,
        insert: &str,
    ) {
        if self.seen.insert(label.to_owned()) {
            self.items.push(Completion {
                label: label.to_owned(),
                kind,
                detail,
                insert: Some(insert.to_owned()),
                source: None,
            });
        }
    }

    /// A name written through a dependency key. One slot per key and label, so two
    /// dependencies exporting `Vec3` are both offered; never over a name already in scope.
    fn push_qualified(
        &mut self,
        key: &str,
        label: &str,
        kind: CompletionKind,
        detail: Option<String>,
    ) {
        if self.seen.contains(label) || !self.seen.insert(format!("{key}::{label}")) {
            return;
        }
        self.items.push(Completion {
            label: label.to_owned(),
            kind,
            detail,
            insert: Some(format!("{key}::{label}")),
            source: Some(key.to_owned()),
        });
    }
}

/// Does `label` match what has been typed, the way an editor filters: the first character
/// the same, ignoring case, and the rest in order. `DrawLi` matches `DrawLine`, `dl` does
/// not match `DrawLine`.
fn fuzzy_match(typed: &str, label: &str) -> bool {
    let mut want = typed.chars().flat_map(char::to_lowercase);
    let mut have = label.chars().flat_map(char::to_lowercase);
    let (Some(first), Some(label_first)) = (want.next(), have.next()) else { return false };
    if first != label_first {
        return false;
    }
    'outer: for w in want {
        for h in have.by_ref() {
            if h == w {
                continue 'outer;
            }
        }
        return false;
    }
    true
}

/// Whether a method's header takes a receiver, `fn len(&self)`: without one it is the type's,
/// `List::with_capacity`, and nothing a value is asked for.
fn takes_self(header: &str) -> bool {
    let mut angle = 0;
    for (i, c) in header.char_indices() {
        match c {
            '<' => angle += 1,
            // Not an arrow's, in `<F: fn(i32) -> i32>`.
            '>' if !header[..i].ends_with('-') => angle -= 1,
            '(' if angle == 0 => {
                let first = header[i + 1..].split([',', ')', ':']).next().unwrap_or("");
                return first.split(['&', ' ']).any(|w| w == "self");
            }
            _ => {}
        }
    }
    false
}

fn is_ident_char(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

fn trailing_ident(s: &str) -> &str {
    let len: usize = s.chars().rev().take_while(|c| is_ident_char(*c)).map(char::len_utf8).sum();
    &s[s.len() - len..]
}

/// The segments of a `::` path ending at `s`, outermost first.
///
/// `"let c = rl::MouseButton"` gives `["rl", "MouseButton"]`. Only what is joined by `::`
/// counts, so the code before the path is left behind at the first segment that is not.
fn path_segments(s: &str) -> Vec<&str> {
    let mut rest = s;
    let mut out = Vec::new();
    loop {
        let seg = trailing_ident(rest);
        if seg.is_empty() {
            break;
        }
        out.push(seg);
        rest = rest[..rest.len() - seg.len()].trim_end();
        match rest.strip_suffix("::") {
            Some(before) => rest = before.trim_end(),
            None => break,
        }
    }
    out.reverse();
    out
}

fn ident_prefix(s: &str) -> &str {
    let len: usize = s.chars().take_while(|c| is_ident_char(*c)).map(char::len_utf8).sum();
    &s[..len]
}

/// What could be typed at `offset` in `text`.
///
/// `current` is an analysis of exactly `text` when the server has one, which lets a `.`
/// complete on whatever expression precedes it. `fallback` is the latest analysis that
/// parsed cleanly: the half-typed line can break the code around it badly enough that
/// locals vanish, and a moment ago they were all there. Either may be absent or, in tests,
/// be of slightly different text; the context (`.`, `::`, a bare name) is always read from
/// `text` itself.
pub fn complete(
    current: Option<(&Analysis, FileId)>,
    fallback: Option<(&Analysis, FileId)>,
    text: &str,
    offset: usize,
) -> Vec<Completion> {
    completion(current, fallback, text, offset).items
}

/// Whether completing at `offset` needs an analysis of exactly `text`: only after a `.`,
/// where the receiver's type may exist only in what was just typed (`completion` reads it
/// from `current` alone, and only when its text is `text`). A path, a `#` or a bare name is
/// looked up by name and position, which an analysis a few keystrokes old answers as well,
/// so the server need not analyse the whole project again before answering: on a large
/// project that was every keystroke's cost.
pub fn completion_needs_current(text: &str, offset: usize) -> bool {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    let before = &text[..offset];
    if context::tokens_before(text, offset).is_none() {
        return false;
    }
    let lead = &before[..before.len() - trailing_ident(before).len()];
    lead.strip_suffix('.').is_some_and(|rest| !rest.ends_with('.') && !unfinished_number(rest))
}

/// Whether a `.` after `rest` may still be a number's, `1.`; `1.5.` and `f(1).` are not.
fn unfinished_number(rest: &str) -> bool {
    let digits = trailing_ident(rest);
    let whole = !rest[..rest.len() - digits.len()].ends_with('.');
    digits.starts_with(|c: char| c.is_ascii_digit()) && whole
}

/// [`complete`], saying also whether the editor must ask again as more is typed.
/// A documentation comment to write where `///` was just typed: what to replace and the
/// snippet to put there (D-0171).
#[derive(Debug, PartialEq)]
pub struct DocStub {
    /// The byte range of the `///` typed, which the stub replaces.
    pub start: usize,
    pub end: usize,
    /// In the protocol's snippet syntax: `${1}` is where the cursor goes first, and the
    /// editor tabs on through the next.
    pub snippet: String,
}

/// The stub for a `///` the cursor is just after, when that line is the only doc comment of
/// a function, method or constructor that takes or returns something: a summary line, an
/// `@param` per parameter and an `@return` when it returns one. A parameter defaulted to
/// `#location` is left out, since the compiler fills it in at every call. `None` anywhere
/// else, so typing `/` in a division, or `///` above a comment already written, offers
/// nothing.
pub fn doc_stub(text: &str, offset: usize) -> Option<DocStub> {
    let offset = offset.min(text.len());
    let line_start = text[..offset].rfind(['\n', '\r']).map_or(0, |i| i + 1);
    let line_end = text[offset..].find(['\n', '\r']).map_or(text.len(), |i| offset + i);
    let indent = &text[line_start..offset];
    let indent = &indent[..indent.len() - indent.trim_start().len()];
    let start = line_start + indent.len();
    if &text[start..offset] != "///" || !text[offset..line_end].trim().is_empty() {
        return None;
    }
    let parsed = parse(Path::new("stub.dz"), text);
    let only_this = |docs: &[Span]| docs.len() == 1 && docs[0].start as usize == start;
    let mut found: Option<&FnDecl> = None;
    fn members<'a>(
        ms: &'a [Member],
        hit: &dyn Fn(&[Span]) -> bool,
        found: &mut Option<&'a FnDecl>,
    ) {
        let mut all = Vec::new();
        for m in ms {
            every_branch(
                m,
                &|x: &Member| match &x.kind {
                    MemberKind::CfgIf(c) => Some(c),
                    _ => None,
                },
                &mut all,
            );
        }
        for m in all {
            if let MemberKind::Fn(f) | MemberKind::Ctor(f) = &m.kind {
                if hit(&m.docs) {
                    *found = Some(f);
                }
            }
        }
    }
    let mut items = Vec::new();
    for item in &parsed.ast.items {
        every_branch(
            item,
            &|i: &Item| match &i.kind {
                ItemKind::CfgIf(c) => Some(c),
                _ => None,
            },
            &mut items,
        );
    }
    for item in items {
        match &item.kind {
            ItemKind::Fn(f) if only_this(&item.docs) => found = Some(f),
            ItemKind::Struct(s) => members(&s.members, &only_this, &mut found),
            ItemKind::Union(u) => members(&u.methods, &only_this, &mut found),
            ItemKind::Trait(t) => members(&t.items, &only_this, &mut found),
            ItemKind::Impl(i) => members(&i.items, &only_this, &mut found),
            _ => {}
        }
    }
    let f = found?;
    let params: Vec<&str> = f
        .params
        .iter()
        .filter(|p| {
            p.default
                .as_ref()
                .is_none_or(|d| text.get(d.span.range()).map(str::trim) != Some("#location"))
        })
        .map(|p| p.name.name.as_str())
        .collect();
    if params.is_empty() && f.ret.is_none() {
        return None;
    }
    let mut snippet = String::from("/// ${1}");
    let mut stop = 2;
    for name in params {
        snippet.push_str(&format!("\n{indent}/// @param {name} ${{{stop}}}"));
        stop += 1;
    }
    if f.ret.is_some() {
        snippet.push_str(&format!("\n{indent}/// @return ${{{stop}}}"));
    }
    Some(DocStub { start, end: offset, snippet })
}

/// A snippet with its tab stops (`${1}`) taken out, for an editor that takes no snippets.
pub fn snippet_as_text(snippet: &str) -> String {
    let mut out = String::new();
    let mut rest = snippet;
    while let Some(i) = rest.find("${") {
        out.push_str(&rest[..i]);
        rest = rest[i..].find('}').map_or("", |j| &rest[i + j + 1..]);
    }
    out.push_str(rest);
    // A line left with nothing after its command ends in a space.
    out.lines().map(str::trim_end).collect::<Vec<_>>().join(
        "
",
    )
}

pub fn completion(
    current: Option<(&Analysis, FileId)>,
    fallback: Option<(&Analysis, FileId)>,
    text: &str,
    offset: usize,
) -> CompletionSet {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    let before = &text[..offset];
    let lead = &before[..before.len() - trailing_ident(before).len()];
    // Nothing to offer inside a comment or a string.
    if context::tokens_before(text, offset).is_none() {
        return CompletionSet::default();
    }
    let tokens = context::tokens_before(text, lead.len()).unwrap_or_default();
    let current = current.and_then(|(a, file)| Some((Query::new(a)?, file)));
    let fallback = fallback.and_then(|(a, file)| Some((Query::new(a)?, file)));
    let analyses: Vec<&(Query, FileId)> = current.iter().chain(fallback.iter()).collect();
    let mut out = Completions::default();

    // `case Circle(c)`: the variants the arms before it have not named (spec §17.4).
    if let Some(arm) = context::case_arm(text, &tokens) {
        if analyses.iter().any(|(q, file)| q.case_variants(*file, text, &arm, &mut out)) {
            return CompletionSet { items: out.items, incomplete: false };
        }
    }
    if let Some(rest) = lead.strip_suffix("::") {
        let segments = path_segments(rest);
        for (q, file) in &analyses {
            q.complete_path(*file, &segments, &mut out);
            if let [f] = segments[..] {
                if q.loop_field(*file, offset as u32, f).is_some() {
                    out.push("Type", CompletionKind::Type, None);
                }
            }
        }
        // `#for f in T::`, the one place a type's `fields` is written (spec §13.6).
        let line = rest.rsplit('\n').next().unwrap_or(rest);
        if line.trim_start().starts_with("#for ") && line.contains(" in ") {
            out.push("fields", CompletionKind::Keyword, None);
        }
        return CompletionSet { items: out.items, incomplete: false };
    }
    if let Some(rest) = lead.strip_suffix('.') {
        let recv = trailing_ident(rest);
        // `0..` is a range and `1.` a float; neither has members.
        if rest.ends_with('.') || unfinished_number(rest) {
            return CompletionSet { items: out.items, incomplete: false };
        }
        let dot = (lead.len() - 1) as u32;
        if let Some((q, file)) = &current {
            if q.a.map.get(*file).text() == text {
                if let Some((body, ty)) = q.receiver(*file, dot) {
                    q.members_of(body, &ty, &mut out);
                    return CompletionSet { items: out.items, incomplete: false };
                }
                // A `.` that begins a value, `draw_color(.WH`: the type wanted there.
                if recv.is_empty() {
                    if let Some(want) = q.wanted_at_dot(*file, dot) {
                        q.dot_values(&want, &mut out);
                        return CompletionSet { items: out.items, incomplete: false };
                    }
                }
            }
        }
        if !recv.is_empty() {
            for (q, file) in &analyses {
                if q.members_by_name(*file, recv, offset as u32, &mut out) {
                    break;
                }
            }
        }
        return CompletionSet { items: out.items, incomplete: false };
    }

    // `#…`: the intrinsics and the `decl` macros in scope, which are what `#` invokes, and
    // nothing else (spec §12.5, §12.7).
    if lead.ends_with('#') {
        for m in INTRINSICS.iter().filter(|m| !FORMAT_MACROS.contains(m)) {
            out.push(m, CompletionKind::Macro, None);
        }
        out.push("for", CompletionKind::Keyword, Some("#for f in T::fields { … }".to_owned()));
        let mut scope = Completions::default();
        for (q, file) in &analyses {
            q.complete_scope(*file, offset as u32, &mut scope);
        }
        for c in scope.items.into_iter().filter(|c| c.kind == CompletionKind::Macro) {
            if is_decl_macro(c.detail.as_deref()) {
                out.push(&c.label, c.kind, c.detail);
            }
        }
        return CompletionSet { items: out.items, incomplete: false };
    }

    // Inside an invocation, the words its macro's pattern may take next; where it takes code
    // there, the code's own names too (spec §12.3, T-0028).
    if let Some((q, file)) = analyses.first() {
        if let Some(next) = q.macro_next(*file, text, offset as u32) {
            let detail = format!("in `{}`'s pattern", next.spelled);
            for w in next.words.iter().filter(|w| w.starts_with(|c: char| c.is_alphabetic())) {
                out.push(w, CompletionKind::Keyword, Some(detail.clone()));
            }
            if !next.takes_code() {
                return CompletionSet { items: out.items, incomplete: false };
            }
        }
    }
    // Where a struct literal's next field goes, its fields first; the value of one written without
    // its name may go there too (spec §17.4).
    if let Some(literal) = context::literal(text, &tokens) {
        for (q, file) in &analyses {
            q.literal_fields(*file, &literal, offset as u32, &mut out);
        }
    }
    for (q, file) in &analyses {
        q.complete_scope(*file, offset as u32, &mut out);
    }
    // Names of dependencies that are not opened, written with their key — only once
    // something is typed to narrow them (spec §17.4).
    let typed = before.len() - lead.len();
    let incomplete = typed == 0;
    if let Some((q, file)) = analyses.first() {
        if !incomplete {
            q.complete_through_keys(*file, &before[lead.len()..], &mut out);
        }
    }
    for k in KEYWORDS {
        out.push(k, CompletionKind::Keyword, None);
    }
    for t in BUILTIN_TYPES {
        out.push(t, CompletionKind::Type, None);
    }
    for f in BUILTIN_FNS {
        out.push(f, CompletionKind::Function, None);
    }
    // `println` is a macro, so choosing it writes `println!` (spec §12.9).
    for m in FORMAT_MACROS {
        out.push_written(m, CompletionKind::Macro, None, &format!("{m}!"));
    }
    CompletionSet { items: out.items, incomplete }
}

/// Whether a macro's header, `macro machine -> decl`, says it is a `decl` macro, which is
/// invoked `#machine` rather than `machine!` (spec §12.5).
fn is_decl_macro(header: Option<&str>) -> bool {
    header.is_some_and(|h| h.trim_end().ends_with("-> decl"))
}

// ---------------------------------------------------------------------------
// inlay hints, signature help, workspace symbols
// ---------------------------------------------------------------------------

/// Text the editor shows inline that is not in the file.
#[derive(Debug)]
pub struct Hint {
    pub offset: u32,
    pub label: String,
    pub kind: HintKind,
    /// What hovering the hint says, where that is more than its kind does: the whole of a
    /// list the label only counts.
    pub tip: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HintKind {
    /// `: T` after a binding that does not write its type.
    Type,
    /// `name:` before a value in a positional struct literal, naming the field it fills.
    Field,
    /// `kills …` where a function that writes no clause needs one: what its body kills, the
    /// clause `DZ0415`'s fix would insert, shown where it goes (spec §6.7).
    Clause,
    /// `body kills …` after a `kills` clause that says more than its body kills: a clause
    /// is the most a function may kill, so `kills self` alone does not say what does die
    /// (spec §6.7, T-0320).
    BodyKills,
    /// `drop b, a` after a block's `}`: what dies there, in the order it does (spec §6.5,
    /// T-0022).
    Drop,
}

/// `: T` after every `let`, `for` and `case` binding in `range` that leaves its type to
/// inference (spec §17.4 item 7), and `name:` before every value of a positional struct
/// literal — `Movie{ 1, 7.1, "Heat" }` is legal only when every field is listed (§7.3), so
/// the reader otherwise has to count.
pub fn inlay_hints(a: &Analysis, file: FileId, range: Span) -> Vec<Hint> {
    inlay_hints_with(a, file, range, &mut BodyKillsCache::default())
}

/// Which hints [`inlay_hints_shown`] gives: the editor's settings.
#[derive(Clone, Copy, Debug)]
pub struct HintsShown {
    /// `drop …` where a block ends ([`HintKind::Drop`]).
    pub drops: bool,
}

impl Default for HintsShown {
    fn default() -> Self {
        HintsShown { drops: true }
    }
}

/// [`inlay_hints`], with what the body-kills hints walked before for this same analysis
/// kept in `cache`, and what they walk now left there (T-0330, row 4).
pub fn inlay_hints_with(
    a: &Analysis,
    file: FileId,
    range: Span,
    cache: &mut BodyKillsCache,
) -> Vec<Hint> {
    inlay_hints_shown(a, file, range, cache, HintsShown::default())
}

/// [`inlay_hints_with`], giving only the hints `shown` asks for.
pub fn inlay_hints_shown(
    a: &Analysis,
    file: FileId,
    range: Span,
    cache: &mut BodyKillsCache,
    shown: HintsShown,
) -> Vec<Hint> {
    let (Some(hir), Some(res)) = (a.hir.as_ref(), a.resolution.as_ref()) else { return Vec::new() };
    let text = a.map.get(file).text();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (_, body) in hir.bodies_and_closures().filter(|(_, b)| b.file == file) {
        for l in &body.locals {
            if l.kind == LocalKind::Param
                || l.name == "_"
                || l.span.end < range.start
                || l.span.start > range.end
            {
                continue;
            }
            // Only where the binding is spelled out; the checker's own locals (`self`, whose
            // span is its method's name) have nowhere to hang a hint.
            if text.get(l.span.range()) != Some(l.name.as_str()) {
                continue;
            }
            // A written type needs no hint.
            let after = text.get(l.span.end as usize..).unwrap_or("");
            if after.trim_start_matches([' ', '\t']).starts_with(':') {
                continue;
            }
            let ty = type_name_in_file(res, file, &l.ty);
            if ty.contains("{unknown}") {
                continue;
            }
            if seen.insert(l.span.end) {
                out.push(Hint {
                    offset: l.span.end,
                    label: format!(": {ty}"),
                    kind: HintKind::Type,
                    tip: None,
                });
            }
        }
        if let Some(table) = a.table.as_ref() {
            field_hints(body, table, text, range, &mut out);
            // Ownership runs only on a program that checked, and what a body with a type
            // error moves is a guess.
            if shown.drops && !a.diags.has_errors() {
                drop_hints(body, table, res, text, range, &mut out);
            }
        }
    }
    clause_hints(a, file, range, &mut seen, &mut out);
    if let Some(table) = a.table.as_ref() {
        body_kills_hints(cache, hir, table, res, &a.map, file, range, &mut out);
    }
    out.sort_by_key(|h| h.offset);
    out
}

/// The clause a body needs, before its `{`, when the function writes none.
///
/// The flow pass has already worked it out: each kill the clause leaves out is a `DZ0415`
/// whose fix inserts the whole clause there, so the hint is that insertion, and can never
/// disagree with what `dz fix` writes. A clause that is written but wrong is not hinted:
/// its errors sit on the clause itself and say what it should be.
fn clause_hints(
    a: &Analysis,
    file: FileId,
    range: Span,
    seen: &mut HashSet<u32>,
    out: &mut Vec<Hint>,
) {
    for d in a.diags.iter().filter(|d| d.code == Some(dz_diag::codes::KILL_NOT_DECLARED)) {
        let Some(fix) = &d.fix else { continue };
        let [edit] = fix.edits.as_slice() else { continue };
        let at = edit.span.start;
        if edit.file != file || !edit.span.is_empty() || at < range.start || at > range.end {
            continue;
        }
        // Every kill left out repeats the same clause, so one hint per function.
        if seen.insert(at) {
            out.push(Hint {
                offset: at,
                label: edit.text.trim_end().to_owned(),
                kind: HintKind::Clause,
                tip: None,
            });
        }
    }
}

/// How many paths a `body kills …` hint spells out before it counts them instead: an editor
/// cuts a long hint short, and a long list beside `kills self` is the list `kills self` was
/// written to spare. The whole of it is in the hint's tip.
const BODY_KILLS_SHOWN: usize = 3;

/// What a body kills, after a `kills` clause that says more (spec §6.7, T-0320).
///
/// A clause is the most a function may kill, and `dz fix` writes the parameter whole once it
/// would list four paths (D-0142), so a signature often says what may die and not what
/// does. This shows what does, taking each function the body calls at what its own body
/// kills. It is a hint and never a warning: a wide clause is allowed, and often meant.
#[allow(clippy::too_many_arguments)]
fn body_kills_hints(
    cache: &mut BodyKillsCache,
    hir: &Hir,
    table: &TypeTable,
    res: &Resolution,
    map: &SourceMap,
    file: FileId,
    range: Span,
    out: &mut Vec<Hint>,
) {
    for k in dz_flow::ties::body_kills_cached(cache, hir, table, res, map, file, range) {
        let all = k.paths.join(", ");
        let label = match k.paths.len() {
            0 => "body kills nothing".to_owned(),
            n if n <= BODY_KILLS_SHOWN => format!("body kills {all}"),
            n => format!("body kills {n} paths"),
        };
        let does = match k.paths.is_empty() {
            true => "This body kills nothing a caller can see".to_owned(),
            false => format!("This body kills `{all}`"),
        };
        let tip = format!(
            "{does}, counting what the functions it calls kill. The clause is the most the \
             function may kill, and it is what callers are held to (spec §6.7)."
        );
        out.push(Hint { offset: k.at, label, kind: HintKind::BodyKills, tip: Some(tip) });
    }
}

/// What each block's end drops, after its `}` (spec §6.5, T-0022): the values declared in
/// it whose type has a `drop`, last declared first, and a `defer`'s statement where it runs
/// among them. A value a move took on every path is not dropped there and not shown; one a
/// move may have taken, on some path, is shown with a `?`, as the drop runs only on what is
/// left. A block left only by a `return` or a jump drops at those instead, and shows nothing.
///
/// This is the language's rule, not the C's: where placement put a value in a region whose
/// end frees it, and its `drop` only frees, the output skips that drop (§14.6), which no
/// program can tell.
fn drop_hints(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    text: &str,
    range: Span,
    out: &mut Vec<Hint>,
) {
    // Locals the compiler made for itself, as a `parallel` result's `result·`, have no name
    // the reader wrote.
    let named = |l: LocalId| {
        let name = &body.local(l).name;
        name != "_" && name.chars().all(|c| c.is_alphanumeric() || c == '_')
    };
    let owned = |l: LocalId| named(l) && table.needs_drop(&body.local(l).ty);
    // What each loop's pass binds, which its body's end drops.
    let mut bound: HashMap<BlockId, Vec<LocalId>> = HashMap::new();
    for st in &body.stmts {
        if let StmtKind::For { bindings, body: pass, .. } = &st.kind {
            bound.entry(*pass).or_default().extend(bindings.iter().flatten().copied());
        }
    }
    let ends = dz_flow::moved_at_block_ends(body, table, res);
    for (&id, moved) in &ends {
        let block = body.block(id);
        let at = block.span.end;
        if at < range.start || at > range.end || !text[..at as usize].ends_with('}') {
            continue;
        }
        // In the order they begin to hold something: a function's parameters before its
        // body's own, then each statement's.
        enum Dies {
            Value(LocalId),
            Defer,
        }
        let mut held: Vec<Dies> = Vec::new();
        if id == body.root {
            held.extend(body.params[body.captures..].iter().map(|l| Dies::Value(*l)));
        }
        held.extend(bound.get(&id).into_iter().flatten().map(|l| Dies::Value(*l)));
        for &st in &block.stmts {
            match &body.stmt(st).kind {
                StmtKind::Let { local: Some(l), .. } => held.push(Dies::Value(*l)),
                StmtKind::LetTuple { locals, .. } => {
                    held.extend(locals.iter().flatten().map(|l| Dies::Value(*l)))
                }
                StmtKind::Parallel { results, .. } => {
                    held.extend(results.iter().flatten().map(|l| Dies::Value(*l)))
                }
                StmtKind::Defer(_) => held.push(Dies::Defer),
                _ => {}
            }
        }
        let taken = surely_moved(body, id);
        let mut names = Vec::new();
        let mut maybe = Vec::new();
        for d in held.iter().rev() {
            match d {
                Dies::Defer => names.push("defer".to_owned()),
                Dies::Value(l) if !owned(*l) || taken.contains(l) => {}
                Dies::Value(l) if moved.contains(l) => {
                    let name = &body.local(*l).name;
                    names.push(format!("{name}?"));
                    maybe.push(format!("`{name}`"));
                }
                Dies::Value(l) => names.push(body.local(*l).name.clone()),
            }
        }
        if !names.iter().any(|n| n != "defer") {
            continue;
        }
        let mut tip = "What dies here, in the order it does: each value's `drop` runs as its \
                       scope ends, the last declared first, and a `defer` runs among them \
                       (spec §6.5)."
            .to_owned();
        if !maybe.is_empty() {
            tip.push_str(&format!(
                " {} may have been moved on the way here: what a move took is not dropped, \
                 and what is left is.",
                maybe.join(", ")
            ));
        }
        out.push(Hint {
            offset: at,
            label: format!("drop {}", names.join(", ")),
            kind: HintKind::Drop,
            tip: Some(tip),
        });
    }
}

/// The locals block `id`'s own statements move on every path through them: a whole local
/// in `move(…)`, or handed on as the block's value, anywhere a statement's evaluation
/// always reaches. Not inside a branch, a loop, a closure, an `or`'s clause or the right of
/// `&&` and `||`, which may not run; what those move is "may have", from the flow pass.
fn surely_moved(body: &Body, id: BlockId) -> HashSet<LocalId> {
    fn walk(body: &Body, e: ExprId, out: &mut HashSet<LocalId>) {
        let each = |es: &[ExprId], out: &mut HashSet<LocalId>| {
            for x in es {
                walk(body, *x, out);
            }
        };
        match &body.expr(e).kind {
            ExprKind::Move(inner) => match body.expr(*inner).kind {
                ExprKind::Local(l) => {
                    out.insert(l);
                }
                _ => walk(body, *inner, out),
            },
            ExprKind::Field { base, .. }
            | ExprKind::TupleIndex { base, .. }
            | ExprKind::Deref(base)
            | ExprKind::Ref { place: base, .. }
            | ExprKind::Unary { operand: base, .. }
            | ExprKind::Cast { operand: base, .. }
            | ExprKind::Or { operand: base, .. } => walk(body, *base, out),
            ExprKind::Index { base, index } => each(&[*base, *index], out),
            ExprKind::Binary { op, lhs, rhs } => {
                walk(body, *lhs, out);
                if !matches!(op, dz_hir::BinaryOp::And | dz_hir::BinaryOp::Or) {
                    walk(body, *rhs, out);
                }
            }
            ExprKind::StructLit { fields, .. } | ExprKind::UnionVariant { payload: fields, .. } => {
                for f in fields.iter().flatten() {
                    walk(body, *f, out);
                }
            }
            ExprKind::Tuple(parts) | ExprKind::ArrayLit(parts) => each(parts, out),
            ExprKind::Call { callee, args } => {
                match callee {
                    Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => {
                        walk(body, *recv, out)
                    }
                    Callee::Value(f) => walk(body, *f, out),
                    _ => {}
                }
                each(args, out);
            }
            _ => {}
        }
    }
    let mut out = HashSet::new();
    let stmts = &body.block(id).stmts;
    for (i, &st) in stmts.iter().enumerate() {
        match &body.stmt(st).kind {
            StmtKind::Let { init: Some(e), .. } | StmtKind::LetTuple { init: e, .. } => {
                walk(body, *e, &mut out)
            }
            StmtKind::Assign { value, .. } => walk(body, *value, &mut out),
            StmtKind::Expr(e) => {
                walk(body, *e, &mut out);
                // The block's value, handed on whole: `{ let s = make(); s }`.
                if i + 1 == stmts.len() {
                    if let ExprKind::Local(l) = body.expr(*e).kind {
                        if !matches!(body.ty(*e), Ty::Void) {
                            out.insert(l);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The field each positional value of a struct literal or union payload lands in.
fn field_hints(body: &Body, table: &TypeTable, text: &str, range: Span, out: &mut Vec<Hint>) {
    for e in &body.exprs {
        let (fields, values): (&[FieldSig], &[Option<ExprId>]) = match &e.kind {
            ExprKind::StructLit { ty, fields } => match table.struct_sig(*ty) {
                Some(s) => (&s.fields, fields),
                None => continue,
            },
            ExprKind::UnionVariant { owner, index, payload, whole: false } => {
                match table.get(*owner) {
                    Some(ItemSig::Union { variants, .. }) => match variants.get(*index) {
                        Some(v) => (&v.fields, payload),
                        None => continue,
                    },
                    _ => continue,
                }
            }
            _ => continue,
        };
        for (field, value) in fields.iter().zip(values) {
            let Some(v) = value else { continue };
            let span = body.expr(*v).span;
            if span.start < range.start || span.start > range.end {
                continue;
            }
            // Positional values only: one that follows `{` or `,` has no name written, while
            // one after `name:` already says which field it is.
            let before = text.get(..span.start as usize).unwrap_or("").trim_end();
            if !before.ends_with(['{', ',']) {
                continue;
            }
            // `Vec3{ x, y, z }` names its fields already, by the variables it passes.
            if text.get(span.range()) == Some(field.name.as_str()) {
                continue;
            }
            out.push(Hint {
                offset: span.start,
                label: format!("{}:", field.name),
                kind: HintKind::Field,
                tip: None,
            });
        }
    }
}

/// The signature of the call the cursor is inside.
pub struct Signature {
    /// The declaration's header, as hover shows it.
    pub label: String,
    /// Each parameter's byte range within `label`, the receiver left out.
    pub params: Vec<(usize, usize)>,
    /// Which argument the cursor is in.
    pub active: usize,
    pub docs: String,
    /// What each parameter's `@param` says, beside `params`; empty for one with none
    /// (D-0171).
    pub param_docs: Vec<String>,
}

impl Signature {
    fn new(label: String, active: usize, raw_docs: &str) -> Signature {
        let params = param_ranges(&label);
        let written = doxygen_params(raw_docs);
        let param_docs = params
            .iter()
            .map(|&(s, e)| {
                let name = label[s..e].split(':').next().unwrap_or("").trim();
                let name = name.strip_prefix("mut ").unwrap_or(name).trim();
                written.iter().find(|(n, _)| n == name).map(|(_, d)| d.clone()).unwrap_or_default()
            })
            .collect();
        Signature { params, label, active, docs: doxygen(raw_docs), param_docs }
    }
}

pub fn signature_help(a: &Analysis, file: FileId, offset: u32) -> Option<Signature> {
    let q = Query::new(a)?;
    let text = a.map.get(file).text();
    let tokens = dz_lex::lex(file, text).tokens;

    // The innermost `(` still open at the cursor, and the commas before the cursor in it.
    let mut depth = 0usize;
    let mut commas = 0;
    let mut open = None;
    // Where the argument the cursor is in begins: after the nearest comma, or the `(`.
    let mut arg_start = None;
    for (j, t) in tokens.iter().enumerate().rev() {
        if t.span.end > offset || t.kind == TokenKind::Eof {
            continue;
        }
        match t.kind {
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => depth += 1,
            TokenKind::LParen if depth == 0 => {
                open = Some(j);
                arg_start.get_or_insert(j + 1);
                break;
            }
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => {
                // An unclosed `[` or `{` means the cursor is not in an argument list.
                if depth == 0 {
                    return None;
                }
                depth -= 1;
            }
            TokenKind::Comma if depth == 0 => {
                commas += 1;
                arg_start.get_or_insert(j + 1);
            }
            _ => {}
        }
    }
    // `name: …`: an argument passed by name, which is that parameter wherever it is
    // (spec §7.2); `name = …`, the spelling before, is still read here while it is fixed.
    let named = arg_start.and_then(|i| match (tokens.get(i), tokens.get(i + 1)) {
        (Some(n), Some(sep))
            if n.kind == TokenKind::Ident
                && matches!(sep.kind, TokenKind::Colon | TokenKind::Eq) =>
        {
            Some(text[n.span.start as usize..n.span.end as usize].to_owned())
        }
        _ => None,
    });

    // The callee is the name before `(`, stepping back over `<...>` type arguments.
    let mut k = open?.checked_sub(1)?;
    if matches!(tokens[k].kind, TokenKind::Gt | TokenKind::Shr) {
        let mut angle = 0i32;
        loop {
            match tokens[k].kind {
                TokenKind::Gt => angle += 1,
                TokenKind::Shr => angle += 2,
                TokenKind::Lt => angle -= 1,
                _ => {}
            }
            if angle <= 0 {
                break;
            }
            k = k.checked_sub(1)?;
        }
        k = k.checked_sub(1)?;
    }
    if !is_name(tokens[k].kind) {
        return None;
    }
    let decl = match q.target_at(file, &tokens, text, k)? {
        Target::Decl(_, d) => d,
        Target::Ref(r) => {
            // An imported function has no Dazzle source to quote: its signature is the one
            // hover shows, rebuilt from the checker's types (spec §15.2).
            if let Ref::Symbol(s) = r {
                if let Some((head, docs, _, _)) = q.foreign_decl(s) {
                    return Some(Signature::new(head, commas, &docs));
                }
            }
            // A local holding a function has its type for a signature. No declaration is its
            // own: the nearest one is the function the local is in, which was shown instead.
            if let Ref::Local(b, l) = &r {
                let ty = type_name_in_file(q.res, file, &b.local(*l).ty);
                let shown = ty.strip_prefix("view ").unwrap_or(&ty);
                return shown
                    .starts_with("fn(")
                    .then(|| Signature::new(format!("{}: {ty}", b.local(*l).name), commas, ""));
            }
            let (f, s) = q.definition(&r)?;
            q.decl_at(f, s)?
        }
    };
    if !matches!(decl.kind, DeclKind::Function | DeclKind::Method | DeclKind::Ctor) {
        return None;
    }
    let params = param_ranges(&decl.header);
    // Every positional argument past the fixed ones belongs to the variadic parameter, and
    // the parameters after it are reached by name (spec §7.2).
    let name_of =
        |&(s, e): &(usize, usize)| decl.header[s..e].split(':').next().unwrap_or("").trim();
    let variadic = params.iter().position(|&(s, e)| decl.header[s..e].contains(": .."));
    let by_name = named.and_then(|n| params.iter().position(|p| name_of(p) == n));
    let active = match (by_name, variadic) {
        (Some(i), _) => i,
        (None, Some(v)) => commas.min(v),
        (None, None) => commas,
    };
    Some(Signature::new(decl.header.clone(), active, &decl.docs))
}

/// The byte range of each parameter in a function header, without the receiver: callers
/// never pass `self` in the parentheses.
fn param_ranges(header: &str) -> Vec<(usize, usize)> {
    let Some(open) = header.find('(') else { return Vec::new() };
    let bytes = header.as_bytes();
    let mut depth = 0;
    let mut start = open + 1;
    let mut out = Vec::new();
    let push = |s: usize, e: usize, out: &mut Vec<(usize, usize)>| {
        let seg = &header[s..e];
        if !seg.trim().is_empty() {
            let lead = seg.len() - seg.trim_start().len();
            let trail = seg.len() - seg.trim_end().len();
            out.push((s + lead, e - trail));
        }
    };
    for (i, c) in header.char_indices().filter(|(i, _)| *i > open) {
        let arrow = c == '>' && i > 0 && bytes[i - 1] == b'-';
        match c {
            '(' | '[' | '<' => depth += 1,
            ')' | ']' | '>' if depth > 0 && !arrow => depth -= 1,
            ')' => {
                push(start, i, &mut out);
                break;
            }
            ',' if depth == 0 => {
                push(start, i, &mut out);
                start = i + 1;
            }
            _ => {}
        }
    }
    if let Some(&(s, e)) = out.first() {
        if matches!(&header[s..e], "self" | "&self" | "&mut self" | "mut self") {
            out.remove(0);
        }
    }
    out
}

pub struct SymbolMatch {
    pub name: String,
    pub kind: DeclKind,
    pub file: FileId,
    pub span: Span,
    /// The type or `impl` it is declared in.
    pub container: Option<String>,
}

/// Every declaration in the project whose name contains the query's letters in order,
/// ignoring case — the fuzzy match editors expect from "go to symbol".
pub fn workspace_symbols(a: &Analysis, query: &str) -> Vec<SymbolMatch> {
    let query: Vec<char> = query.to_lowercase().chars().collect();
    let matches = |name: &str| {
        let mut want = query.iter().peekable();
        for c in name.to_lowercase().chars() {
            if want.peek() == Some(&&c) {
                want.next();
            }
        }
        want.peek().is_none()
    };
    fn walk(
        decls: &[Decl],
        container: Option<&str>,
        file: FileId,
        out: &mut Vec<SymbolMatch>,
        matches: &dyn Fn(&str) -> bool,
    ) {
        for d in decls {
            if d.kind != DeclKind::Impl && matches(&d.name) {
                out.push(SymbolMatch {
                    name: d.name.clone(),
                    kind: d.kind,
                    file,
                    span: d.name_span,
                    container: container.map(str::to_owned),
                });
            }
            walk(&d.children, Some(&d.name), file, out, matches);
        }
    }
    let mut out = Vec::new();
    for f in a.files.values().flatten() {
        let source = a.map.get(f.file);
        if !is_pseudo(source.path()) {
            walk(&decls(source.text(), &f.ast), None, f.file, &mut out, &matches);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// semantic tokens
// ---------------------------------------------------------------------------

/// What a name is, for colouring. The order is the legend the server announces.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TokenClass {
    Type,
    Struct,
    Enum,
    Interface,
    TypeParameter,
    Parameter,
    Variable,
    Property,
    EnumMember,
    Function,
    Method,
    Macro,
    /// A module named on the left of `::` — an `import`'s alias, and a C++ namespace an
    /// imported header brought in (spec §15.2). Without this a module reads as a variable,
    /// which is what it looks like to the grammar.
    Namespace,
}

impl TokenClass {
    pub const ALL: [TokenClass; 13] = [
        TokenClass::Type,
        TokenClass::Struct,
        TokenClass::Enum,
        TokenClass::Interface,
        TokenClass::TypeParameter,
        TokenClass::Parameter,
        TokenClass::Variable,
        TokenClass::Property,
        TokenClass::EnumMember,
        TokenClass::Function,
        TokenClass::Method,
        TokenClass::Macro,
        TokenClass::Namespace,
    ];
}

pub struct SemanticToken {
    pub span: Span,
    pub class: TokenClass,
    /// The name is being declared here, not used.
    pub declaration: bool,
    /// A constant.
    pub readonly: bool,
}

/// A class for every name in the file the compiler can resolve, in source order.
///
/// This is what the grammar cannot know — that `a` is a parameter and `b` a local, that
/// `Less` is a variant and `m_len` a field — and it comes from the same resolution hover
/// uses, so the colour of a name and what hover says about it cannot disagree. Names that
/// resolve to nothing (a builtin type, a generic parameter) are left to the grammar.
pub fn semantic_tokens(a: &Analysis, file: FileId) -> Vec<SemanticToken> {
    let Some(q) = Query::new(a) else { return Vec::new() };
    let text = a.map.get(file).text();
    let tokens = dz_lex::lex(file, text).tokens;
    let mut out = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        // `self` and `Self` are keywords, and the grammar colours them as such.
        if t.kind != TokenKind::Ident {
            continue;
        }
        let Some(target) = q.target_at(file, &tokens, text, i) else {
            // `rl::SetTargetFPS(60)` — the head of a qualified path may be a module rather
            // than a declaration in this file, and a module has no symbol of its own. It is
            // not a variable, which is what it would otherwise be coloured as.
            let before_path = tokens.get(i + 1).is_some_and(|n| n.kind == TokenKind::ColonColon);
            if before_path {
                let name = &text[t.span.start as usize..t.span.end as usize];
                // Or a public dependency further along one: the `units` of `phys::units::`.
                let mut start = i;
                while start >= 2
                    && tokens[start - 1].kind == TokenKind::ColonColon
                    && tokens[start - 2].kind == TokenKind::Ident
                {
                    start -= 2;
                }
                let path: Vec<&str> = (start..=i)
                    .step_by(2)
                    .map(|j| &text[tokens[j].span.start as usize..tokens[j].span.end as usize])
                    .collect();
                let nested = start < i
                    && q.res.module_prefix(file, &path).is_some_and(|(_, used)| used == path.len());
                if nested || q.res.module_alias(file, name).is_some() {
                    out.push(SemanticToken {
                        span: t.span,
                        class: TokenClass::Namespace,
                        declaration: false,
                        readonly: false,
                    });
                    continue;
                }
            }
            // After a `.`, a name with no declaration is still a member — of a type the
            // language provides, like `e.message` — and `.` is only ever member access.
            if i > 0 && tokens[i - 1].kind == TokenKind::Dot {
                let call = tokens.get(i + 1).is_some_and(|n| n.kind == TokenKind::LParen);
                let class = if call { TokenClass::Method } else { TokenClass::Property };
                out.push(SemanticToken {
                    span: t.span,
                    class,
                    declaration: false,
                    readonly: false,
                });
            }
            continue;
        };
        let (class, declaration, readonly) = match &target {
            Target::Decl(_, d) => {
                let (class, readonly) = decl_class(d.kind);
                (class, true, readonly)
            }
            Target::Ref(r) => match r {
                Ref::Local(b, l) => {
                    let local = b.local(*l);
                    let class = if local.kind == LocalKind::Param {
                        TokenClass::Parameter
                    } else {
                        TokenClass::Variable
                    };
                    (class, local.span == t.span, false)
                }
                Ref::LoopField(..) => {
                    let declared = q.definition(r) == Some((file, t.span));
                    (TokenClass::Variable, declared, true)
                }
                Ref::Symbol(s) => {
                    let (class, readonly) = symbol_class(q.res.symbol(*s).kind);
                    (class, false, readonly)
                }
                Ref::Field(..) | Ref::VariantField(..) => (TokenClass::Property, false, false),
                Ref::Variant(..) => (TokenClass::EnumMember, false, false),
                // A constructor call is spelled with the type's name.
                Ref::Ctor(..) => (TokenClass::Struct, false, false),
                Ref::Method(..) => (TokenClass::Method, false, false),
            },
        };
        out.push(SemanticToken { span: t.span, class, declaration, readonly });
    }
    out
}

fn decl_class(kind: DeclKind) -> (TokenClass, bool) {
    match kind {
        DeclKind::Function => (TokenClass::Function, false),
        DeclKind::Method => (TokenClass::Method, false),
        DeclKind::Ctor | DeclKind::Struct => (TokenClass::Struct, false),
        DeclKind::Union | DeclKind::Enum => (TokenClass::Enum, false),
        DeclKind::Trait => (TokenClass::Interface, false),
        DeclKind::Impl | DeclKind::TypeAlias => (TokenClass::Type, false),
        DeclKind::Const => (TokenClass::Variable, true),
        DeclKind::Macro => (TokenClass::Macro, false),
        DeclKind::Field => (TokenClass::Property, false),
        DeclKind::Variant => (TokenClass::EnumMember, false),
    }
}

/// The fixes offered for the diagnostics overlapping `range` (spec §17.4).
///
/// This knows nothing about any particular fix. A phase that can say exactly how to resolve
/// a diagnostic attaches the edit to it ([`dz_diag::Fix`]), and it appears here — so a new
/// quick fix is written once, where the compiler already worked the answer out, and needs
/// no change to the server at all.
///
/// The range is what the editor has selected, which for a bare cursor is empty; a fix is
/// offered when its diagnostic's primary span *contains or touches* that, so putting the
/// caret anywhere in a `switch` offers to fill its arms.
pub fn code_actions(a: &Analysis, file: FileId, range: Span) -> Vec<dz_diag::Fix> {
    a.diags
        .iter()
        .filter_map(|d| {
            let (f, span) = d.primary_span()?;
            let touches = f == file && span.start <= range.end && range.start <= span.end;
            touches.then(|| d.fix.clone()).flatten()
        })
        .collect()
}

fn symbol_class(kind: SymbolKind) -> (TokenClass, bool) {
    match kind {
        SymbolKind::Struct => (TokenClass::Struct, false),
        SymbolKind::Union | SymbolKind::Enum => (TokenClass::Enum, false),
        SymbolKind::Trait => (TokenClass::Interface, false),
        SymbolKind::Fn => (TokenClass::Function, false),
        SymbolKind::Const => (TokenClass::Variable, true),
        SymbolKind::Static => (TokenClass::Variable, false),
        SymbolKind::Macro => (TokenClass::Macro, false),
        SymbolKind::Namespace => (TokenClass::Namespace, false),
        SymbolKind::TypeAlias => (TokenClass::Type, false),
    }
}
