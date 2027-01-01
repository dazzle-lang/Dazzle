//! The untyped syntax tree (spec §20 is the grammar this mirrors).
//!
//! Every node carries a [`Span`], and every list may contain an `Error` node — the parser
//! recovers rather than bailing (spec §17.2), so a tree always exists even for source that
//! is halfway through being typed.

pub mod dump;

use dz_span::{FileId, Span};

// ---------------------------------------------------------------------------
// names and paths
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ident {
    pub span: Span,
    pub name: String,
}

/// The name an `if let` with a pattern binds what it takes out to, before the pattern takes
/// it apart: no source can write it (T-0455).
pub const IF_LET_WHOLE: &str = "if·let";

impl Ident {
    pub fn new(span: Span, name: impl Into<String>) -> Ident {
        Ident { span, name: name.into() }
    }
}

/// `math::pow`, `Buffer<f32>::with_capacity`. `::` is the only scope separator (spec §3.3).
#[derive(Clone, Debug)]
pub struct Path {
    pub span: Span,
    pub segments: Vec<PathSegment>,
}

/// The path that is one name.
impl From<Ident> for Path {
    fn from(name: Ident) -> Path {
        let span = name.span;
        Path { span, segments: vec![PathSegment { span, name, generics: Vec::new() }] }
    }
}

#[derive(Clone, Debug)]
pub struct PathSegment {
    pub span: Span,
    pub name: Ident,
    /// `Buffer<f32>` — written without a turbofish (spec §3.3).
    pub generics: Vec<Type>,
}

// ---------------------------------------------------------------------------
// file, imports, items
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct SourceFileAst {
    pub imports: Vec<Import>,
    pub items: Vec<Item>,
    /// Whether the file holds an `#if` anywhere, or a macro invocation: what `#if`
    /// stripping and macro expansion rewrite. A file with neither is left as it is, so a tree
    /// shared between analyses, as `std`'s and an unchanged file's in the editor are, is not
    /// copied for them (T-0023, T-0025).
    pub has_cfg_if: bool,
    pub has_macro_calls: bool,
    /// Whether a function body holds a declaration, which is lifted to module level before
    /// resolution (D-0172): as with the two above, a file with none is not copied.
    pub has_local_items: bool,
}

#[derive(Clone, Debug)]
pub struct Import {
    pub span: Span,
    pub kind: ImportKind,
}

#[derive(Clone, Debug)]
pub enum ImportKind {
    /// `import engine::render as gfx` (spec §3.2). Without an alias it names nothing new —
    /// the manifest already does — and resolution says so; parsed anyway, so the tree is
    /// whole.
    Module {
        path: Path,
        alias: Option<Ident>,
    },
    /// `import math::{ pow, sqrt }`
    Selective {
        path: Path,
        names: Vec<Ident>,
    },
    /// `import cpp "raylib.h" as rl` — no longer the language (spec §15.1: a header is named
    /// in its recipe), but still parsed, so resolution can say where it went.
    /// `name` is the text between the quotes.
    Cpp {
        header: Span,
        name: String,
        alias: Option<Ident>,
    },
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Vis {
    #[default]
    Private,
    /// `protected` — the type's own methods and those of the types that inherit from it,
    /// and nothing else. The fourth visibility, and the only one that exists because of
    /// inheritance (spec §4, §7.3, 18.32).
    Protected,
    /// `pub(module)`
    Module,
    /// `pub`
    Public,
}

#[derive(Clone, Debug)]
pub struct Attr {
    pub span: Span,
    pub name: Ident,
    pub args: Vec<AttrArg>,
}

#[derive(Clone, Debug)]
pub enum AttrArg {
    Ident(Ident),
    Literal(Expr),
    /// `cfg(os = "windows")`
    KeyValue {
        key: Ident,
        value: Expr,
    },
    Nested(Attr),
}

/// Doc comments attached to a declaration, in source order.
pub type Docs = Vec<Span>;

#[derive(Clone, Debug)]
pub struct Item {
    pub span: Span,
    pub docs: Docs,
    pub attrs: Vec<Attr>,
    pub vis: Vis,
    pub kind: ItemKind,
}

#[derive(Clone, Debug)]
pub enum ItemKind {
    Fn(FnDecl),
    Struct(StructDecl),
    Union(UnionDecl),
    Enum(EnumDecl),
    Trait(TraitDecl),
    /// `impl Trait for Type { … }` — the only way a trait is implemented (spec §7.6) — or
    /// `impl World { … }`, more of a struct's own methods, in a file of its module (§7.3).
    Impl(ImplDecl),
    Const(ConstDecl),
    /// `static HEAP: Heap = Heap{}` — one variable for the whole program, or one per thread
    /// under `#[thread_local]` (spec §7.7).
    Static(StaticDecl),
    /// `#if FLAG { … } #else { … }` around declarations (spec §12.10). Both branches are
    /// kept here, for the formatter and the editor; the driver keeps only the active one
    /// before resolution.
    CfgIf(CfgIf<Item>),
    /// `pub events<T> { frame(state: &mut T) -> Flow }`: what a library calls and the program
    /// that uses it writes (spec §3.1). Traits and functions take its place before resolution.
    Events(EventsDecl),
    /// `macro machine -> decl { … }` (spec §12.1).
    Macro(MacroDecl),
    /// `#machine Foo(…) { … }` — replaced by its expansion before resolution (spec §12.5).
    MacroInvocation(MacroCall),
    Error,
}

#[derive(Clone, Debug)]
pub struct Generics {
    pub span: Span,
    pub params: Vec<GenericParam>,
}

impl Generics {
    pub fn is_empty(&self) -> bool {
        self.params.is_empty()
    }
}

#[derive(Clone, Debug)]
pub struct GenericParam {
    pub span: Span,
    /// `view T`: the parameter may be given a view, and the generic body treats a value of
    /// it as one (spec §6.7, D-0093). `view` is a keyword only here, before `struct` and
    /// before `type`.
    pub is_view: bool,
    /// `ref A`: the parameter takes a `&T` or a `&mut T` and nothing else, and is a view
    /// (spec §22.8, D-0096); `A::Target` is the `T`. `ref` is a keyword only here.
    pub is_ref: bool,
    /// `..T`: a pack, standing for any number of types (spec §8.7, D-0121).
    pub is_pack: bool,
    pub name: Ident,
    /// `T: Hash + Eq`
    pub bounds: Vec<Path>,
    /// `Rhs = Self` — used when an instantiation leaves this argument out (spec §11.2).
    /// Only a trailing run of parameters may have defaults, since arguments are positional.
    pub default: Option<Type>,
}

/// What the name of an event's handler begins with: `on start` is a function by that name, which
/// no code can write, so nothing calls it but the program's own beginning (spec §3.1).
pub const EVENT: &str = "on ";
/// Makes the program's state, once.
pub const EVENT_START: &str = "on start";
/// Is lent the state again and again.
pub const EVENT_TICK: &str = "on tick";
/// Hands the program to what calls it, a C library with a loop of its own: a library's alone.
pub const EVENT_RUN: &str = "on run";
/// Those of a library, once written out: it may declare events of its own by the same names.
pub const LIBRARY_START: &str = "on start<T>";
pub const LIBRARY_TICK: &str = "on tick<T>";
pub const LIBRARY_RUN: &str = "on run<T>";

#[derive(Clone, Debug)]
pub struct FnDecl {
    pub span: Span,
    /// `unsafe fn` — its body may touch raw memory, and so a call to it must itself be
    /// inside `unsafe` (spec §5.2).
    pub is_unsafe: bool,
    /// `extern fn` — declared without a body, which the compiler supplies in C++. Only the
    /// standard library may write one; it is how `std` reaches the operating system
    /// (spec §7.2, 18.65).
    pub is_extern: bool,
    /// `virtual fn` / `override fn` — which one, if either (spec §7.3, 18.32). A
    /// `virtual fn` with no body makes its struct abstract and not constructible.
    pub dispatch: Dispatch,
    pub name: Ident,
    pub generics: Generics,
    pub self_param: Option<SelfParam>,
    pub params: Vec<Param>,
    pub ret: Option<Type>,
    /// `-> ^T in self@items`, or `-> str in (a, b)`: where a returned view points (spec
    /// §6.7). Empty when no `in` is written.
    pub ret_ties: Vec<TiePath>,
    /// The whole `in …` clause, parentheses included, so a fix can rewrite it (T-0204).
    pub ret_in_span: Option<Span>,
    /// `!->` in place of `->`: this function may fail (spec §9). Fallibility lives on the
    /// signature and never on a type, so there is no `Fallible` in [`TypeKind`].
    pub fallible: bool,
    /// `kills self@items, self[*]`: the ties this function may end (spec §6.7). Empty when
    /// it kills nothing.
    pub kills: Vec<TiePath>,
    /// The whole clause, `kills` through its last path, so a fix can replace or remove it.
    pub kills_span: Option<Span>,
    /// `sends from[*] to store`: what this function hands from one input to another, which
    /// its callers place by (D-0097). Empty when it sends nothing.
    pub sends: Vec<Send>,
    /// The whole clause, `sends` through its last path.
    pub sends_span: Option<Span>,
    /// `lends w, self`: the parameters some call in a `parallel` block may change through,
    /// here or in a function this one lends them to, which its callers place by (spec
    /// §22.12). Each is a bare name. Empty when it lends nothing.
    pub lends: Vec<TiePath>,
    /// The whole clause, `lends` through its last name.
    pub lends_span: Option<Span>,
    /// `None` for a trait method with no default body.
    pub body: Option<Block>,
    /// `Button(w: i32) : UiElement(w) { … }` — a constructor's base initialiser, and
    /// `None` on everything else. A base that has a constructor of its own must be
    /// constructed through one (spec §7.3, 18.32).
    pub base_init: Option<BaseInit>,
    /// This build leaves out a part of it, `#if DEBUG { … }` in a release: what the rest does not
    /// need, another build may (spec §12.10, T-1568).
    pub part_left_out: bool,
}

impl FnDecl {
    /// Whether it is written `on start() { … }`: an event's handler, not an `fn` (spec §3.1).
    pub fn is_event(&self) -> bool {
        self.name.name.starts_with(EVENT)
    }
}

/// How a method is dispatched (spec §7.3, 18.32).
///
/// Static by default: a method call goes to the type the receiver is written as. `virtual`
/// opts one method into runtime dispatch, and `override` replaces one — both spelled, and
/// both checked, so neither can happen by accident.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Dispatch {
    #[default]
    Static,
    /// `virtual fn draw(&self)`. With no body, the struct is abstract.
    Virtual,
    /// `override fn draw(&self)`, replacing a base's `virtual`.
    Override,
}

/// The `: UiElement(w)` of a constructor that builds its base explicitly (spec §7.3).
#[derive(Clone, Debug)]
pub struct BaseInit {
    pub span: Span,
    pub path: Path,
    pub args: Vec<Expr>,
}

#[derive(Clone, Copy, Debug)]
pub struct SelfParam {
    pub span: Span,
    pub is_mut: bool,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub span: Span,
    /// `mut it: T`: the body may write the parameter, which is its own (spec §7.2).
    pub is_mut: bool,
    pub name: Ident,
    pub ty: Type,
    /// Trailing default argument, evaluated at the call site (spec §7.2).
    pub default: Option<Expr>,
    /// `args: ..T`: any number of `T`s, seen in the body as a `[]T` (spec §7.2). Only the
    /// last parameter may be one; `ty` is the element type as written.
    pub variadic: bool,
    /// `e: &mut Enemy in world`: where a reference parameter points (spec §6.7).
    pub tie: Option<TiePath>,
    /// `list: &mut List<String> into @list`: the tie of the view struct being made that the
    /// argument fills, its name without the `@` (spec §6.7, D-0155). `into` is a keyword
    /// only here.
    pub into: Option<Ident>,
}

/// One pair of a `sends` clause, `from[*] to store`: what one input owns, handed to another
/// (D-0097).
#[derive(Clone, Debug)]
pub struct Send {
    pub span: Span,
    pub what: TiePath,
    pub to: TiePath,
}

/// Memory named by a path, in a `kills` clause or after `in` (spec §6.7): `self@items`,
/// `world.enemies@items`, `list[*]@text`, or a bare `world` for everything it owns.
#[derive(Clone, Debug)]
pub struct TiePath {
    pub span: Span,
    /// The modules before a static's name, `world` in `world::SCORES@items`; empty for a
    /// parameter, `self`, or a static named bare (spec §6.7).
    pub module: Vec<Ident>,
    /// A parameter's name, `self`, or a static's name.
    pub root: Ident,
    pub steps: Vec<TieStep>,
}

impl TiePath {
    /// The root as written, with its modules: `world::SCORES`, `self`, `xs`.
    pub fn root_spelling(&self) -> String {
        let mut out = String::new();
        for m in &self.module {
            out.push_str(&m.name);
            out.push_str("::");
        }
        out.push_str(&self.root.name);
        out
    }
}

#[derive(Clone, Debug)]
pub enum TieStep {
    /// `.enemies`
    Field(Ident),
    /// `[*]`: any element. The span covers the brackets.
    Elements(Span),
    /// `@items`, its name without the `@`.
    Tie(Ident),
    /// `@[Position]` or `[T]`: a keyed tie, the memory a value keeps for one type apart from
    /// every other type's (spec §22.8). The span covers the brackets; the flag is whether
    /// `@` was written, which the two spellings differ by and nothing else.
    Keyed(Type, Span, bool),
}

#[derive(Clone, Debug)]
pub struct StructDecl {
    pub span: Span,
    /// `view struct`: a struct that may hold views, and is itself one, placed only where a
    /// reference may be (spec §6.7, D-0093).
    pub is_view: bool,
    pub name: Ident,
    pub generics: Generics,
    /// `struct Button : UiElement` — the one base a struct may inherit from (spec §7.3).
    /// Traits are never listed here; they are implemented with `impl` (spec §7.6).
    pub base: Option<Path>,
    pub members: Vec<Member>,
}

/// `impl<T: Clone> Clone for Buffer<T> { … }` (spec §7.6), or `impl World { … }`, a
/// struct's methods written outside its body (spec §7.3).
#[derive(Clone, Debug)]
pub struct ImplDecl {
    pub span: Span,
    pub generics: Generics,
    /// `None` for a struct's own methods (`inherent`), or when the parser could not read a
    /// trait, having already reported it.
    pub trait_path: Option<Path>,
    /// `impl World { … }`: no trait, and its methods are the struct's own. Before name
    /// resolution they are copied into the struct's body, each marked with the file it was
    /// written in ([`Member::file`]), and this block stays where it was for the formatter
    /// and the editor (spec §7.3, D-0139).
    pub inherent: bool,
    pub self_ty: Type,
    /// Methods and associated-type choices; anything else is a checker error.
    pub items: Vec<Member>,
}

#[derive(Clone, Debug)]
pub struct Member {
    pub span: Span,
    pub docs: Docs,
    pub attrs: Vec<Attr>,
    pub vis: Vis,
    pub kind: MemberKind,
    /// The file of the `impl World { … }` block a method was copied into its struct from,
    /// that file or another (spec §7.3, D-0139). Its spans are offsets into that file, and
    /// its names are resolved through that file's imports, where the block itself is walked:
    /// a phase walking the struct's body skips such a copy where the file matters. `None`
    /// for everything the parser builds.
    pub file: Option<FileId>,
}

#[derive(Clone, Debug)]
pub enum MemberKind {
    Field(Field),
    Fn(FnDecl),
    /// `Buffer(cap: u32) { ... }` — name matches the struct.
    Ctor(FnDecl),
    /// An associated type (spec §8.5). `type Item` or `type Item : Format` on a trait,
    /// which names a type without choosing it; `type Item = &T` on an implementer, which
    /// chooses one.
    TypeAlias {
        /// `view type Item` on a trait: an implementation may choose a view for it, and a
        /// projection of it is treated as one (spec §6.7, D-0093).
        is_view: bool,
        name: Ident,
        bounds: Vec<Path>,
        ty: Option<Type>,
    },
    /// `#if FLAG { … }` around fields and methods (spec §12.10).
    CfgIf(CfgIf<Member>),
    /// `pub const Global: ^mut Allocator = …` — a constant named through its type,
    /// `Allocators::Global` (spec §3.3, §7.3).
    Const(ConstDecl),
    /// `tie @items = m_data`, `tie [*] = m_data[*]`: a tie the type exports (spec §6.7).
    Tie(TieDecl),
    Error,
}

/// A tie a struct declares, and the memory of its own it stands for (spec §6.7). The paths
/// start at the struct's fields, private ones included: naming them here is how a type
/// lets a signature name its private storage.
#[derive(Clone, Debug)]
pub struct TieDecl {
    pub span: Span,
    pub name: TieName,
    pub paths: Vec<TiePath>,
}

#[derive(Clone, Debug)]
pub enum TieName {
    /// `@items`, its name without the `@`.
    Named(Ident),
    /// `[*]`: where the elements an `Index` or `Iterable` implementation reaches live. The
    /// span covers the brackets.
    Elements(Span),
    /// `@[T]`: one tie for each type `T`, each apart from the others' (spec §22.8). `T` is
    /// the key its paths name.
    Keyed(Ident),
}

#[derive(Clone, Debug)]
pub struct Field {
    pub span: Span,
    pub name: Ident,
    /// `own ^T` — this struct releases the resource (spec §6.3).
    pub is_own: bool,
    pub ty: Type,
    pub default: Option<Expr>,
    /// The raw string ending the declaration, `` `json:"hp"` ``: free-form text carried into
    /// reflection for a library to read (spec §13.1). The span includes the backticks.
    pub tag: Option<Span>,
}

#[derive(Clone, Debug)]
pub struct UnionDecl {
    pub span: Span,
    pub name: Ident,
    pub generics: Generics,
    pub variants: Vec<Variant>,
    /// `pub fn step(&mut self) { … }` among the variants (spec §7.5, 18.78). Every one is a
    /// `MemberKind::Fn`; anything else a union body holds is a parse error.
    pub methods: Vec<Member>,
}

#[derive(Clone, Debug)]
pub struct Variant {
    pub span: Span,
    pub docs: Docs,
    pub name: Ident,
    /// `Circle { radius: f32 }`; empty and `has_payload == false` for a bare variant.
    pub fields: Vec<Field>,
    pub has_payload: bool,
}

#[derive(Clone, Debug)]
pub struct EnumDecl {
    pub span: Span,
    pub name: Ident,
    /// `enum Sprite : u16`
    pub backing: Option<Type>,
    pub variants: Vec<EnumVariant>,
    /// The methods of its `impl Dir { … }` blocks, put here before resolution as a struct's are
    /// (spec §7.3, §7.4): each says the file it is from. An enum's own body holds none.
    pub methods: Vec<Member>,
}

#[derive(Clone, Debug)]
pub struct EnumVariant {
    pub span: Span,
    pub docs: Docs,
    pub name: Ident,
    pub value: Option<Expr>,
}

#[derive(Clone, Debug)]
pub struct TraitDecl {
    pub span: Span,
    pub name: Ident,
    pub generics: Generics,
    /// `trait Ord : Eq`
    pub supertraits: Vec<Path>,
    pub items: Vec<Member>,
}

#[derive(Clone, Debug)]
pub struct EventsDecl {
    pub span: Span,
    /// `events`, the word, where a diagnostic about the whole points.
    pub name: Ident,
    /// `<T>`, the program's state, which the library does not know.
    pub generics: Generics,
    /// Each event, a function by its own name; one with a body may be left out by a program.
    pub items: Vec<Member>,
}

#[derive(Clone, Debug)]
pub struct ConstDecl {
    pub span: Span,
    pub name: Ident,
    pub ty: Option<Type>,
    pub value: Expr,
}

/// The type is required: a static is storage, and its type is part of what every user of it
/// relies on, so it is never inferred from the initialiser (spec §7.7).
#[derive(Clone, Debug)]
pub struct StaticDecl {
    pub span: Span,
    pub name: Ident,
    pub ty: Type,
    pub value: Expr,
}

/// One token of a macro's declaration or of an invocation, with its text (spec §12).
///
/// Macros work on tokens, and an expansion mixes tokens from two places — the macro's
/// `expand` and the invocation — so each carries its own text rather than a span into one
/// file's source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroToken {
    pub kind: dz_lex::TokenKind,
    pub span: Span,
    pub text: String,
}

/// `macro machine -> decl { syntax … pattern { … } expand { … } }` (spec §12.1).
///
/// Parsed into its parts here; what the parts *mean* — that a kind exists, that every `$x`
/// in `expand` was captured — is checked by `dz_macro`, which reports it against this tree.
#[derive(Clone, Debug)]
pub struct MacroDecl {
    pub span: Span,
    pub name: Ident,
    /// `decl`, `stmt` or `expr`.
    pub kind: Ident,
    pub rules: Vec<SyntaxRule>,
    /// `None` only when the declaration has no `pattern`, which is already reported.
    pub pattern: Option<Vec<PatElem>>,
    pub expand: Option<Vec<TemplateNode>>,
    /// The braced body, which the formatter reproduces as written.
    pub body: Span,
}

/// `syntax Field { $name: ident : $type: type }` (spec §12.1).
#[derive(Clone, Debug)]
pub struct SyntaxRule {
    pub span: Span,
    pub name: Ident,
    pub pattern: Vec<PatElem>,
}

/// One element of a macro pattern (spec §12.3).
#[derive(Clone, Debug)]
pub enum PatElem {
    /// A token that must appear as written.
    Token(MacroToken),
    /// `$name: kind`, `$xs: [,]Kind`, `$x: kind?`.
    Capture { span: Span, name: Ident, shape: CaptureShape, kind: Ident },
    /// `$( … )?` — every capture inside is absent when the group is.
    Group { span: Span, elems: Vec<PatElem> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureShape {
    One,
    /// `K?`
    Optional,
    /// `[]K`, or `[,]K` with the separator.
    Many {
        sep: Option<MacroToken>,
    },
}

/// `$x`, `$s.name`, `$f.default` — a capture, or a field of a `syntax` capture.
#[derive(Clone, Debug)]
pub struct VarRef {
    pub span: Span,
    pub path: Vec<Ident>,
}

/// One element of a macro's `expand` (spec §12.3, §12.6).
#[derive(Clone, Debug)]
pub enum TemplateNode {
    Token(MacroToken),
    Var(VarRef),
    /// `#for v in $xs[,] { … }`
    For {
        span: Span,
        var: Ident,
        list: VarRef,
        sep: Option<MacroToken>,
        body: Vec<TemplateNode>,
    },
    /// `#if $x { … } #else { … }`, `#if !$x { … }`
    If {
        span: Span,
        negated: bool,
        cond: VarRef,
        then: Vec<TemplateNode>,
        otherwise: Option<Vec<TemplateNode>>,
    },
    /// `#error("…")`, `#error($x, "…")`. `message` is the string literal as written.
    Error {
        span: Span,
        at: Option<VarRef>,
        message: MacroToken,
    },
}

/// `#machine Foo(…) { … }`, `max!(a, b)` — an invocation, in any position (spec §12.5).
#[derive(Clone, Debug)]
pub struct MacroCall {
    pub span: Span,
    /// `#name` or `name!`, with a path's `dep::`, the `#` or `!` included: where the
    /// expansion's own code points.
    pub name_span: Span,
    pub path: Path,
    /// Written `name!`, as an `expr` or `stmt` macro is, rather than `#name`, as a `decl`
    /// macro is. Which one the macro takes is known only once it is found (spec §12.5).
    pub bang: bool,
    /// Written `name!` with no bracketed group after it, in a statement or a declaration's
    /// place, where the rest of the line is taken as a `decl` macro's would be: `dz_macro`
    /// reports it as the spelling a `decl` macro does not take (`DZ0610`), or, for any other
    /// kind, as the group it lacks (spec §12.5, T-0596).
    pub ungrouped: bool,
    /// Everything after the name, which the pattern is matched against.
    pub tokens: Vec<MacroToken>,
}

impl MacroCall {
    /// The macro's own name, the path's last segment.
    pub fn name(&self) -> &str {
        self.path.segments.last().map_or("", |s| s.name.name.as_str())
    }

    /// The path as written, `dep::name`, without its `#` or `!`.
    pub fn path_text(&self) -> String {
        let names: Vec<&str> = self.path.segments.iter().map(|s| s.name.name.as_str()).collect();
        names.join("::")
    }
}

/// How a macro is invoked: `name!` for an `expr` or `stmt` macro, which reads like a call,
/// and `#name` for a `decl` one (spec §12.5).
pub fn macro_spelling(bang: bool, path: &str) -> String {
    if bang {
        format!("{path}!")
    } else {
        format!("#{path}")
    }
}

/// The compiler's own macros (spec §12.7, §12.9), which stay intrinsics rather than being
/// looked up, and so cannot be the name of a user macro. `error` is `#error` inside
/// `expand`.
pub const INTRINSICS: &[&str] = &[
    "file",
    "line",
    "column",
    "function",
    "module",
    "location",
    "expr_text",
    "placement",
    "load",
    "load_bytes",
    "profile",
    "print",
    "println",
    "eprint",
    "eprintln",
    "panic",
    "format",
    "log_debug",
    "log_info",
    "log_warn",
    "log_error",
];

/// The formatting macros (spec §12.9): intrinsics whose first argument is a format string,
/// checked against the arguments after it and lowered to `Format::format` calls. They are
/// the intrinsics invoked like an `expr` macro, `println!(…)`; the rest are `#file`.
pub const FORMAT_MACROS: &[&str] = &[
    "print",
    "println",
    "eprint",
    "eprintln",
    "panic",
    "format",
    "log_debug",
    "log_info",
    "log_warn",
    "log_error",
];

// ---------------------------------------------------------------------------
// types
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Type {
    pub span: Span,
    pub kind: TypeKind,
}

impl Type {
    /// This type without the brackets around it.
    pub fn ungrouped(&self) -> &Type {
        match &self.kind {
            TypeKind::Group(inner) => inner.ungrouped(),
            _ => self,
        }
    }
}

#[derive(Clone, Debug)]
pub enum TypeKind {
    Path(Path),
    /// `^T` / `^mut T` (spec §5.2)
    Ptr {
        mutable: bool,
        inner: Box<Type>,
    },
    /// `own ^T` / `own ^mut T`
    OwnPtr {
        mutable: bool,
        inner: Box<Type>,
    },
    /// `&T` / `&mut T`
    Ref {
        mutable: bool,
        inner: Box<Type>,
    },
    /// `T?` — postfix, binding to the type name (spec §5.6).
    Optional(Box<Type>),
    /// `[N]T` — a fixed-size value type (spec §5.3).
    Array {
        size: Box<Expr>,
        elem: Box<Type>,
    },
    /// `[]T`, or `[]mut T` — a two-word view whose writability is part of the type
    /// (spec §5.3, §18.22). A fixed array has no such flag: it is a value, so its
    /// mutability comes from the binding that holds it.
    Slice {
        mutable: bool,
        elem: Box<Type>,
    },
    /// `(A, B)`, and `(A,)` for a tuple of one.
    Tuple(Vec<Type>),
    /// `(T)`, brackets around one type, which is that type (spec §5.4). Kept where leaving them
    /// out would read as another type: before a `?`, `(&T)?`, and around a function type.
    Group(Box<Type>),
    /// `..T`: a pack's types, spliced into the list it is written in — a tuple's elements, a
    /// function type's parameters, a generic's arguments (spec §8.7). Parsed anywhere a type
    /// is; the checker refuses it outside a list. With `per P`, `..usize per A`, the type is
    /// repeated once for each type of the pack `P`, which it need not name (T-0520).
    Expand(Box<Type>, Option<Box<Type>>),
    Fn {
        params: Vec<Type>,
        /// Each parameter's name, where one is written: `fn(world: &mut World)`. A function
        /// type needs one only when its `in` or `kills` clause names it (spec §6.7).
        param_names: Vec<Option<Ident>>,
        ret: Option<Box<Type>>,
        /// `!->`: a function stored in it may fail, and a call through it is a fallible call
        /// (spec §9). One that cannot fail converts to it where it is named (spec §8.1).
        fallible: bool,
        /// `-> &T in (a, b)`: where the result of a function stored in it may point (spec
        /// §6.7), or, ending at `@home`, whose home an owned result is in (D-0097). Empty when
        /// no `in` is written.
        ret_ties: Vec<TiePath>,
        kills: Vec<TiePath>,
        /// `sends s to xs`: the most a function stored in it may hand from one input to
        /// another (D-0097, T-0202). More than one pair is parenthesised, as `kills` is.
        sends: Vec<Send>,
        /// `lends w`: the most a function stored in it may let another thread change
        /// (spec §22.12).
        lends: Vec<TiePath>,
        /// `#[main_thread] fn(…)`: may hold a function that runs on the main thread only
        /// (spec §22.5).
        main_thread: bool,
        /// `unsafe fn(…)`: may hold a function that is unsafe to call, so a call through it is
        /// (spec §5.4, D-0235).
        is_unsafe: bool,
        /// `view fn(…)`: may hold a closure as well as a function, and is placed as a
        /// reference is (spec §7.8).
        view: bool,
    },
    /// `const str`: text in static storage (spec §5.3). Only `str` may follow `const`; the
    /// checker reports anything else.
    Const(Box<Type>),
    SelfType,
    Error,
}

// ---------------------------------------------------------------------------
// statements
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Block {
    pub span: Span,
    pub stmts: Vec<Stmt>,
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub span: Span,
    pub docs: Docs,
    pub kind: StmtKind,
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Let(LetStmt),
    Assign {
        target: Expr,
        op: AssignOp,
        value: Expr,
    },
    Expr(Expr),
    While(WhileStmt),
    For(ForStmt),
    /// `#for f: Bound in T::fields { … }` (spec §13.6).
    FieldFor(FieldForStmt),
    Defer(Box<Stmt>),
    /// `parallel { f(…) g(…) }`: calls that run at the same time (spec §22.3, D-0118). The
    /// parser takes any statements; the checker holds each to one call. `at_most` is the number
    /// in `parallel(n) { … }`, the most threads that run them.
    Parallel {
        at_most: Option<Box<Expr>>,
        body: Block,
    },
    /// A declaration nested inside a body.
    Item(Box<Item>),
    /// `#if FLAG { … }` around statements (spec §12.10). The active branch's statements
    /// are spliced into the enclosing block, so it opens no scope of its own.
    CfgIf(CfgIf<Stmt>),
    /// `#profile("physics") { … }`: the block, timed as a zone of the profiler's (spec §12.7,
    /// §16.7, D-0198).
    Profile(ProfileStmt),
    /// `trace!("here")` — a macro invocation in statement position, replaced by its
    /// expansion's statements before resolution (spec §12.5).
    Macro(MacroCall),
    /// `ignore` as a statement, inside an `or { … }` clause: the error the clause was given
    /// is dropped on purpose (spec §9.4, D-0019). It does nothing; it is what a reader, and
    /// the warning for an error dropped unsaid, look for.
    Ignore,
    Error,
}

/// `#profile(name) { … }`, the compiler's own macro (spec §12.7).
#[derive(Clone, Debug)]
pub struct ProfileStmt {
    /// `#profile`, where a diagnostic about the macro itself points.
    pub macro_span: Span,
    pub name: Expr,
    pub body: Block,
}

/// `#if cond { … } #else #if cond { … } #else { … }` (spec §12.10), over whatever a
/// branch holds: declarations, members, statements or the cases of a `switch`.
#[derive(Clone, Debug)]
pub struct CfgIf<T> {
    pub span: Span,
    pub cond: CfgCond,
    pub then: Vec<T>,
    pub then_span: Span,
    pub otherwise: Option<CfgElse<T>>,
}

#[derive(Clone, Debug)]
pub enum CfgElse<T> {
    If(Box<CfgIf<T>>),
    Else { span: Span, items: Vec<T> },
}

/// A build-flag condition: flags, `!`, `&&`, `||` and parentheses, nothing else.
#[derive(Clone, Debug)]
pub struct CfgCond {
    pub span: Span,
    pub kind: CfgCondKind,
}

#[derive(Clone, Debug)]
pub enum CfgCondKind {
    /// `DEBUG`, or a dependency's `engine::PROFILE`.
    Flag(Path),
    Not(Box<CfgCond>),
    And(Box<CfgCond>, Box<CfgCond>),
    Or(Box<CfgCond>, Box<CfgCond>),
    Paren(Box<CfgCond>),
    Error,
}

#[derive(Clone, Debug)]
pub struct LetStmt {
    pub span: Span,
    pub mutable: bool,
    pub pat: Pat,
    pub ty: Option<Type>,
    pub init: Option<Expr>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssignOp {
    Assign,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    /// `&=`, `|=`, `^^=`, `<<=`, `>>=`: on integers alone, as the operators are (spec
    /// §11.1, T-0473).
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

impl AssignOp {
    pub fn as_str(&self) -> &'static str {
        match self {
            AssignOp::Assign => "=",
            AssignOp::Add => "+=",
            AssignOp::Sub => "-=",
            AssignOp::Mul => "*=",
            AssignOp::Div => "/=",
            AssignOp::Rem => "%=",
            AssignOp::BitAnd => "&=",
            AssignOp::BitOr => "|=",
            AssignOp::BitXor => "^^=",
            AssignOp::Shl => "<<=",
            AssignOp::Shr => ">>=",
        }
    }

    /// The bitwise ones, which only an integer takes.
    pub fn is_bitwise(&self) -> bool {
        matches!(
            self,
            AssignOp::BitAnd | AssignOp::BitOr | AssignOp::BitXor | AssignOp::Shl | AssignOp::Shr
        )
    }
}

#[derive(Clone, Debug)]
pub struct Pat {
    pub span: Span,
    /// `mut` before this one name of a tuple, `let (a, mut b) = …` (spec §7.1, D-0229). What
    /// is before the whole pattern, `let mut (a, b)`, is the statement's.
    pub mutable: bool,
    pub kind: PatKind,
}

impl Pat {
    /// The first name in the pattern with a `mut` of its own.
    pub fn marked(&self) -> Option<&Pat> {
        match &self.kind {
            _ if self.mutable => Some(self),
            PatKind::Tuple(elems) => elems.iter().find_map(Pat::marked),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub enum PatKind {
    Ident(Ident),
    /// `_`
    Wild,
    /// `let (x, y) = point()`, `let (x, mut y) = point()`
    Tuple(Vec<Pat>),
    Error,
}

#[derive(Clone, Debug)]
pub struct WhileStmt {
    pub span: Span,
    pub label: Option<Ident>,
    pub cond: Expr,
    pub body: Block,
    /// Written `loop { … }` (spec §10.2, D-0102): `cond` is then a `true` the parser made,
    /// spanning the keyword, and a `loop` nothing breaks out of never ends but by `return`.
    pub is_loop: bool,
    /// The `while` or `loop` keyword, so a fix can rewrite `while true` as `loop` with a
    /// label kept (T-0226).
    pub keyword: Span,
}

#[derive(Clone, Debug)]
pub struct ForStmt {
    pub span: Span,
    pub label: Option<Ident>,
    /// `parallel for`: the keyword's span when the passes run at the same time (spec §22.3).
    pub parallel: Option<Span>,
    /// The number in `parallel(n) for`: the most threads that run the passes.
    pub at_most: Option<Box<Expr>>,
    /// `for entity, btn, state in query` binds one name per part of a tuple element.
    pub bindings: Vec<ForBinding>,
    pub iter: Expr,
    /// The name in `parallel for … into all`: what each thread's own `all` is merged into.
    pub into: Option<Box<Expr>>,
    pub body: Block,
}

/// `#for f: Serialize in Self::fields { … }`: its body once for each field of a type, written
/// out at compile time (spec §13.6, D-0197).
#[derive(Clone, Debug)]
pub struct FieldForStmt {
    pub span: Span,
    /// `#for`, where an error about the loop as a whole points.
    pub keyword: Span,
    /// What the body calls the field.
    pub name: Ident,
    /// What every field's type must implement, and so what the body may do with one.
    pub bounds: Vec<Path>,
    /// The type before `::fields`.
    pub ty: Type,
    /// `fields`, or a stand-in at what was written there instead.
    pub fields: Span,
    pub body: Block,
}

/// How a `for` or `case` binding holds what it names (spec §10.3, §10.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindMode {
    /// `e` — a value that cannot be changed. For a `case`, a read-only reference.
    Value,
    /// `&e` — a read-only reference.
    Ref,
    /// `&mut e` — a writable reference.
    RefMut,
}

impl BindMode {
    pub fn prefix(self) -> &'static str {
        match self {
            BindMode::Value => "",
            BindMode::Ref => "&",
            BindMode::RefMut => "&mut ",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ForBinding {
    pub span: Span,
    pub mode: BindMode,
    pub pat: Pat,
}

// ---------------------------------------------------------------------------
// expressions
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Expr {
    pub span: Span,
    pub kind: ExprKind,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    /// Literal text is kept verbatim; interpretation happens in the type checker.
    Int(String),
    Float(String),
    Str(String),
    RawStr(String),
    Char(String),
    Bool(bool),
    Null,
    None,
    Path(Path),
    /// `.Transition{}` — variant inferred from the expected type (spec §7.3, §7.4).
    DotInfer {
        name: Ident,
        init: Option<Vec<FieldInit>>,
    },
    /// `.{ x: 1, y: 2 }`, `.{1, 2}` or `.{ .A, .B }`: a literal of the type wanted, a struct
    /// or a `#[flags]` enum's combination, read from the expected type as `.Variant` is
    /// (spec §7.3, §7.4; D-0175).
    DotLit(Vec<FieldInit>),
    /// `[1, 2, 3]` — an array of exactly this many elements (spec §5.3), or the collection wanted
    /// there, whose entries are each a [`ExprKind::Pair`] when it is a map (spec §14.2).
    ArrayLit(Vec<Expr>),
    /// `"sword": 10` — a map's entry. Parsed only as an element of `[…]` (spec §14.2).
    Pair {
        key: Box<Expr>,
        value: Box<Expr>,
    },
    StructLit {
        path: Path,
        fields: Vec<FieldInit>,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
    },
    Index {
        base: Box<Expr>,
        index: Box<Expr>,
    },
    Field {
        base: Box<Expr>,
        name: Ident,
        /// `list.map<f32>(…)`: a method's own type arguments, written out (spec §8.1). Only
        /// ever non-empty when the field access is the callee of a call.
        generics: Vec<Type>,
    },
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Cast {
        expr: Box<Expr>,
        ty: Type,
    },
    Range {
        start: Option<Box<Expr>>,
        end: Option<Box<Expr>>,
        inclusive: bool,
    },
    /// `&e` / `&mut e`
    Ref {
        mutable: bool,
        expr: Box<Expr>,
    },
    /// `p^`
    Deref(Box<Expr>),
    Move(Box<Expr>),
    /// `e or clause` — the one failure eliminator (spec §9.4).
    Or {
        expr: Box<Expr>,
        clause: Box<OrClause>,
    },
    Block(Block),
    /// `unsafe { … }` — a block in which raw-memory operations are allowed (spec §5.2).
    Unsafe(Block),
    If(IfExpr),
    Switch(SwitchExpr),
    /// Diverging expressions, so `f() or return` parses uniformly.
    Return(Option<Box<Expr>>),
    Break {
        label: Option<Ident>,
    },
    Continue {
        label: Option<Ident>,
    },
    /// `#location`, `#file` (spec §12.7)
    Intrinsic {
        name: Ident,
        args: Vec<Expr>,
    },
    /// `max!(a, b)` — replaced by its expansion before resolution (spec §12.5).
    MacroCall(MacroCall),
    Tuple(Vec<Expr>),
    /// `scale: 10` — an argument passed by name. Parsed only inside a call's argument
    /// list (spec §7.2).
    Named {
        name: Ident,
        value: Box<Expr>,
    },
    /// `fn(a, b) { … }`: a function without a name, which may use the locals around it
    /// (spec §7.8).
    Closure(Box<Closure>),
    /// `i32?` in `sizeof(i32?)`: a type where a query of one takes it, one a path does not
    /// spell (spec §5.5). `sizeof(Point)` holds a `Path`, as any argument does.
    Type(Type),
    Error,
}

/// A closure (spec §7.8). Its parameters' types and its result may be left to where it is
/// used, the `view fn` type it is passed as.
#[derive(Clone, Debug)]
pub struct Closure {
    pub params: Vec<ClosureParam>,
    pub ret: Option<Type>,
    /// `!->`: the closure may fail (spec §9.1).
    pub fallible: bool,
    pub body: Block,
}

#[derive(Clone, Debug)]
pub struct ClosureParam {
    pub name: Ident,
    pub ty: Option<Type>,
}

/// The right-hand side of an `or` (spec §9.4). The single rule governing all of these is
/// that the clause must either produce the success type or diverge.
#[derive(Clone, Debug)]
pub enum OrClause {
    /// `or Textures::Missing` — the fallback value. `or return`, `or break`, `or continue`
    /// and `or panic!(...)` all arrive here too, as the diverging expressions they already
    /// are, so no clause form needs its own variant.
    Value(Expr),
    /// `or { ... }` and `or { e -> ... }`.
    Block { binding: Option<Ident>, body: Block },
    /// `or ignore` — statement position only; discards the value.
    Ignore(Span),
    /// `or unreachable` — asserts the failure cannot happen.
    Unreachable(Span),
}

#[derive(Clone, Debug)]
pub struct FieldInit {
    pub span: Span,
    /// `None` for positional initialisation, e.g. `Vec3{1, 2, 3}`.
    pub name: Option<Ident>,
    pub value: Expr,
}

#[derive(Clone, Debug)]
pub struct IfExpr {
    pub span: Span,
    /// `if let name = value` (spec §9.4): `cond` is then the value — a `T?` or a `^T` —
    /// and `name` holds what is inside it, for the `then` block only.
    pub binding: Option<IfBinding>,
    pub cond: Box<Expr>,
    pub then: Block,
    /// Either a `Block` expression or another `If`.
    pub else_branch: Option<Box<Expr>>,
}

#[derive(Clone, Debug)]
pub struct IfBinding {
    /// The name bound. With a [`IfBinding::pat`], one no source can write, which the checker
    /// takes apart into the pattern's names.
    pub name: Ident,
    /// `if let (name, args) = text.split_once(" ")`: the patterns `let` takes (spec §9.4,
    /// T-0455); `None` for one name.
    pub pat: Option<Pat>,
    /// `if let mut v` — a copy that may be changed. Only with [`BindMode::Value`].
    pub mutable: bool,
    /// `v`, `&v` or `&mut v`, as a `for` or `case` binding holds its element (spec §9.4).
    pub mode: BindMode,
}

#[derive(Clone, Debug)]
pub struct SwitchExpr {
    pub span: Span,
    pub subject: Box<Expr>,
    pub arms: Vec<SwitchArm>,
    pub default: Option<SwitchDefault>,
    /// The `default`s after that one, which the checker refuses (spec §10.3).
    pub again: Vec<SwitchDefault>,
    /// `#if`s among the cases, each with how many of `arms` are written before it (spec
    /// §12.10). The driver puts the cases of the branch it keeps into `arms`, and none is
    /// left when anything after it reads the tree.
    pub conditional: Vec<(usize, CfgIf<SwitchCase>)>,
}

#[derive(Clone, Debug)]
pub struct SwitchDefault {
    /// The word `default`.
    pub at: Span,
    pub body: Block,
}

/// What an `#if` among the cases of a `switch` holds.
#[derive(Clone, Debug)]
pub enum SwitchCase {
    Arm(SwitchArm),
    Default(SwitchDefault),
    CfgIf(CfgIf<SwitchCase>),
    /// Something that is no case, reported where it was parsed.
    Error,
}

#[derive(Clone, Debug)]
pub struct SwitchArm {
    pub span: Span,
    /// `case A, B { ... }`
    pub patterns: Vec<CasePat>,
    pub body: Block,
}

/// One label of a `case` (spec §10.3).
///
/// The parser cannot tell `case Idle` on an enum from `case MAX` on an integer — both are a
/// bare name — so anything shaped `Name` or `Name(x)` is a [`CasePat::Variant`], and the
/// checker reads it as a constant when the subject is not an enum or union. Everything else
/// (`case 1`, `case "idle"`, `case -1`, `case lib::MAX`) is a [`CasePat::Value`].
#[derive(Clone, Debug)]
pub enum CasePat {
    Variant(VariantPat),
    Value(Expr),
}

impl CasePat {
    pub fn span(&self) -> Span {
        match self {
            CasePat::Variant(v) => v.span,
            CasePat::Value(e) => e.span,
        }
    }
}

#[derive(Clone, Debug)]
pub struct VariantPat {
    pub span: Span,
    pub name: Ident,
    /// `case Circle(c)` binds the payload by reference.
    pub binding: Option<Ident>,
    /// `case Circle(&mut c)` makes that reference writable (spec §10.3).
    pub mode: BindMode,
    /// The constant a bare name is, where that is not the one called `name`: a block's own,
    /// lifted to its module, or one of the module of the macro that wrote the `case`. Whether the
    /// name is a constant or a variant depends on what is switched on, so both are kept (T-1286).
    pub constant: Option<Path>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Not,
    BitNot,
}

impl UnaryOp {
    pub fn as_str(&self) -> &'static str {
        match self {
            UnaryOp::Neg => "-",
            UnaryOp::Not => "!",
            UnaryOp::BitNot => "~",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Shl,
    Shr,
    BitAnd,
    BitXor,
    BitOr,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    And,
    Or,
}

impl BinaryOp {
    pub fn as_str(&self) -> &'static str {
        match self {
            BinaryOp::Add => "+",
            BinaryOp::Sub => "-",
            BinaryOp::Mul => "*",
            BinaryOp::Div => "/",
            BinaryOp::Rem => "%",
            BinaryOp::Shl => "<<",
            BinaryOp::Shr => ">>",
            BinaryOp::BitAnd => "&",
            // `^` is the pointer sigil, so xor is doubled (spec §2.6).
            BinaryOp::BitXor => "^^",
            BinaryOp::BitOr => "|",
            BinaryOp::Eq => "==",
            BinaryOp::Ne => "!=",
            BinaryOp::Lt => "<",
            BinaryOp::Gt => ">",
            BinaryOp::Le => "<=",
            BinaryOp::Ge => ">=",
            BinaryOp::And => "&&",
            BinaryOp::Or => "||",
        }
    }

    /// Comparison is non-associative (spec §11.1), which is also what removes the need
    /// for a turbofish.
    pub fn is_comparison(&self) -> bool {
        use BinaryOp::*;
        matches!(self, Eq | Ne | Lt | Gt | Le | Ge)
    }
}
