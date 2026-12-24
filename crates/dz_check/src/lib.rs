//! The type checker (spec §5, §7, §9, §10, §11).
//!
//! M3's remit is a **non-generic** program. Signatures are collected for everything, then
//! every non-generic function body is checked.
//!
//! Deliberately deferred, each to the milestone that owns it:
//!
//! * generics and trait conformance — M6 (spec §8);
//! * ownership, moves and definite return — M5 (spec §6);
//! * macro bodies — M10; C++ imports — M7.
//!
//! Checking also **builds the HIR** (spec §17.1, `dz_hir`): every rule returns the type it
//! concluded together with the node it built for it. That is deliberate — the types this
//! pass computes are exactly the ones the HIR stores, and a second pass to collect them
//! would recompute them and could disagree. See `build.rs`.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use dz_ast::*;
use dz_diag::{codes, Diagnostic, Diagnostics, Edit};
use dz_hir::Hir;
use dz_project::{ModuleId, Workspace};
use dz_resolve::{ParsedFile, Resolution, SymbolId, SymbolKind};
use dz_span::{FileId, SourceMap, Span};

mod build;
mod check;
mod contain;
mod cycles;
mod export;
mod impls;
use impls::ImplKey;
pub mod lift;
mod moves;
pub mod reuse;
mod sigs;
pub mod storage;
mod threads;
pub mod ties;

/// The type model lives in `dz_hir`, since the HIR stores a `Ty` on every node and
/// `dz_hir` sits below this crate. Re-exported so `dz_check::ty::Ty` keeps working.
pub use dz_hir::ty;
pub use dz_hir::ty::TraitRef;
pub use export::crossing;
pub use threads::SharedCounts;

use check::plural;
use ty::{FloatTy, FnKills, IntTy, Ty};

// ---------------------------------------------------------------------------
// signatures
// ---------------------------------------------------------------------------

/// One generic parameter of a declaration, with the bounds its body is checked against
/// (spec §8.1).
///
/// The bounds are the *whole* of what the body may assume. `a > b` inside `fn max<T: Ord>`
/// is legal because `Ord` is here; `a.frobnicate()` is an error reported at that line, not
/// at some instantiation — which is the entire reason for definition-site generics (§8.6).
#[derive(Clone, Debug)]
pub struct ParamDef {
    pub param: ty::Param,
    /// Empty is the unbounded case (§8.2): `T` may then only be moved,
    /// default-initialised, dropped, and queried with `T::`.
    pub bounds: Vec<TraitRef>,
    /// `Rhs = Self` — what an omitted argument means (spec §11.2). Lowered in the
    /// declaration's own scope, so `Self` here is `Ty::SelfTy` and is substituted by
    /// whichever type the trait is later applied to.
    pub default: Option<Ty>,
    pub span: Span,
}

impl ParamDef {
    pub fn name(&self) -> &str {
        &self.param.name
    }

    /// The parameter as the type argument it stands for inside its declaration: itself, or
    /// for a pack the tuple of its types, `(..A)`, which is how a pack is passed as one
    /// argument (spec §8.7).
    pub fn as_arg(&self) -> Ty {
        if self.param.pack {
            Ty::Tuple(vec![Ty::Param(self.param.clone())])
        } else {
            Ty::Param(self.param.clone())
        }
    }
}

/// The map that turns a type written inside the trait `r` names into one seen through that
/// reference. `self_ty` is what the trait is applied to, which is what `Self` means.
pub(crate) fn subst_map(r: &TraitRef, params: &[ParamDef]) -> HashMap<u32, Ty> {
    params.iter().map(|p| p.param.id).zip(r.args.iter().cloned()).collect()
}

const STRUCTS_ONLY: &str =
    "only a struct, and an imported C one, has fields to go over (spec §13.6)";

/// Why `#for` cannot go over a type's fields ([`TypeTable::fields_not_walked`]).
pub struct NotWalked {
    /// What the type is, as a noun phrase: "an enum".
    pub what: String,
    pub help: String,
}

#[derive(Clone, Debug)]
pub enum NoDefault {
    /// This struct has no constructor callable with no arguments from where it is built.
    Struct(SymbolId),
    /// A type parameter, which only an instance can answer for.
    Param,
    /// A function value or a reference: neither is ever null, so nothing stands for one not
    /// given (spec §5.2, §5.4, D-0180).
    NeverNull,
    /// This enum has no variant that is 0, so the 0 a value starts as would be none of them
    /// (spec §7.4, D-0192).
    Enum(SymbolId),
}

impl NoDefault {
    /// Whether an instance's type has none, which its body cannot be blamed for.
    pub fn is_certain(&self) -> bool {
        !matches!(self, NoDefault::Param)
    }
}

/// One field of a struct, as the rest of the checker reads it.
#[derive(Clone, Debug)]
pub struct FieldSig {
    pub name: String,
    pub ty: Ty,
    pub vis: Vis,
    pub has_default: bool,
    pub span: Span,
    /// The whole declaration, `m_text: &str = …`, where `span` is its name: a fix that
    /// writes a member after the field ends here.
    pub decl: Span,
    /// The base this field was inherited from, if it was — `None` for a type's own.
    /// `span` points into the base's declaration, which is in the base's file, so anything
    /// that turns a field into a location has to ask this and not the type it was reached
    /// through (spec §7.3, 18.32).
    pub declared_in: Option<SymbolId>,
    /// A field of an imported struct, which C knows by the name its header gives it.
    pub foreign: bool,
    /// An imported C bit-field, `unsigned flags : 3`. Read and written like any other
    /// member; its address cannot be taken, in C++ or here (spec §15.2).
    pub bitfield: bool,
    /// An imported bit-field's width in bits, 0 for any other field: a constant written to
    /// one must fit it, as one written to an integer must (spec §15.2, T-0382).
    pub bit_width: u32,
    /// An imported `const` member: a literal sets it, and nothing writes it after (spec
    /// §15.2, T-0384).
    pub read_only: bool,
    /// The tie that stands for this whole field, without the `@`: `items` for `m_data`
    /// after `tie @items = m_data` (spec §6.7). Fields under one tie are one span of
    /// validity. A tie whose paths go further into a field leaves this `None`; those are
    /// in [`StructSig::ties`].
    pub tie: Option<String>,
    /// An imported field the header spells as another C type than Dazzle's, `char **`: the
    /// C output reads and writes it cast (spec §15.2).
    pub c_cast: Option<String>,
    /// What the header calls an imported field a recipe's `rename` gave another name (spec
    /// §15.1).
    pub c_name: Option<String>,
}

impl FieldSig {
    /// The name the header has for an imported field.
    pub fn header_name(&self) -> &str {
        self.c_name.as_deref().unwrap_or(&self.name)
    }
}

#[derive(Clone, Debug)]
pub struct ParamSig {
    pub name: String,
    pub ty: Ty,
    pub has_default: bool,
    /// `loc: SourceLocation = #location`: the intrinsic a default names, which is evaluated
    /// at the caller and so is spelled wherever the function is declared — including on a
    /// trait object's forwarding members (spec §12.7).
    pub caller_default: Option<String>,
    /// The C spelling an imported parameter is cast to at the call: `char *` is not
    /// `int8_t *`, nor `long *` an `int32_t *`, and pointers do not convert (spec §15.2).
    pub c_cast: Option<String>,
    /// `e: &mut Enemy in world`, as written; [`ties::resolve`] says what it names (spec §6.7).
    pub tie: Option<dz_ast::TiePath>,
    /// `list: &mut List<String> into @list`: the tie of the view struct being made that the
    /// argument fills, as written (spec §6.7, D-0155).
    pub into: Option<dz_ast::Ident>,
    /// The parameter's type as written, where a fix writes its `into @t`; `None` for one
    /// no declaration wrote.
    pub ty_span: Option<Span>,
    /// An imported pointer C says is never null, `nonnull` or `_Nonnull`: `null` for it is
    /// refused (spec §15.2, T-0378).
    pub nonnull: bool,
    /// An imported pointer the recipe's `frees` says the function frees: a handle given
    /// for it is gone after the call, as a moved value is (spec §15.1, T-0378).
    pub frees: bool,
    /// A slice the recipe's `spans` made of a pointer and its length: where C wants the
    /// length, among its parameters, and its type, which the slice's length is cast to
    /// (spec §15.1, T-0378).
    pub span_len: Option<(usize, Ty)>,
}

/// The intrinsic a parameter's default is, when it is one the caller supplies (spec §12.7).
pub fn caller_default(default: Option<&Expr>) -> Option<String> {
    match &default?.kind {
        ExprKind::Intrinsic { name, args }
            if args.is_empty()
                && matches!(
                    name.name.as_str(),
                    "location" | "line" | "column" | "file" | "function"
                ) =>
        {
            Some(name.name.clone())
        }
        _ => None,
    }
}

/// Why a C or C++ function is `unsafe` to call (spec §15.2, D-0094 point 6).
#[derive(Clone, Debug, PartialEq)]
pub enum ForeignUnsafe {
    /// It takes a pointer, a reference or a receiver, and no recipe for its library says
    /// with `keeps` which of the library's functions keep one.
    Unvouched { recipe: String },
    /// The recipe lists it in `keeps`: it holds a pointer past the call.
    Keeps { recipe: String },
}

#[derive(Clone, Debug)]
pub struct FnSig {
    pub params: Vec<ParamSig>,
    /// The **success** type. A fallible signature's failure is not part of it (spec §9).
    pub ret: Ty,
    /// `!->`: calling this may fail, so the call must be consumed by an `or` clause in the
    /// statement it appears in (spec §9.7).
    pub fallible: bool,
    /// `None` for a free function or a constructor.
    pub takes_self: Option<bool>,
    pub is_mut: bool,
    /// `unsafe fn`: a call needs an `unsafe` block (spec §5.2). The body is checked like any
    /// other (T-0613).
    pub is_unsafe: bool,
    /// Why an imported function is `unsafe` to call, which the refusal says (spec §15.2).
    pub foreign_unsafe: Option<ForeignUnsafe>,
    /// Why an imported function that is otherwise safe needs `unsafe` when one of its C
    /// string parameters is given text that does not live as long as the program, such
    /// as a `String`'s: C may keep the pointer, and no recipe says it does not (spec §15.2,
    /// T-0615). Checked at each call, against each argument.
    pub text_unsafe: Option<ForeignUnsafe>,
    /// An imported function its recipe lists in `owns`: the pointer it returns is the
    /// caller's to free, so an `own` field takes it with no `unsafe` (spec §6.3, §15.1,
    /// T-0616).
    pub owns_result: bool,
    /// The statics its tie paths name, as written (`["world", "SCORES"]`), resolved where
    /// the function is declared: a caller in another file reads the same clause (spec §6.7).
    pub statics: Vec<(Vec<String>, SymbolId)>,
    pub vis: Vis,
    pub span: Span,
    /// `fn max<T: Ord>` — this function's own generic parameters (spec §8.1). A method of
    /// a generic struct does **not** repeat the struct's parameters here; those are on the
    /// struct, and both are in scope inside the method.
    pub generics: Vec<ParamDef>,
    /// Whether a body was written. Only interesting on a trait method, where no body means
    /// every implementer must supply one and a body makes it a default method (spec §7.6).
    pub has_body: bool,
    /// An imported function whose returned pointer is cast back to Dazzle's own C++
    /// type — the other half of [`ParamSig::c_cast`] (spec §15.2).
    pub ret_cast: bool,
    /// `virtual fn` / `override fn` (spec §7.3, 18.32). A `virtual` with `has_body`
    /// false is abstract, and makes its struct not constructible.
    pub dispatch: Dispatch,
    /// The index of the `..T` parameter, if there is one (spec §7.2): its `ty` is the `[]T`
    /// the body sees, and a call gives it any number of `T`s — or one slice spread with
    /// `..xs`. Any parameters after it are passed by name.
    pub variadic: Option<usize>,
    /// `-> ^T in self@items` (or `in (a, b)`) and `kills self@items`, as written: a
    /// signature is collected before every type's fields are, so [`ties::resolve`] reads
    /// them once they are (spec §6.7).
    pub ret_ties: Vec<dz_ast::TiePath>,
    pub kills: Vec<dz_ast::TiePath>,
    /// The whole clause as written, `kills` through its last path (spec §6.7).
    pub kills_span: Option<Span>,
    /// `sends from[*] to store`, as written: what the function hands from one input to
    /// another, which its callers place by (D-0097).
    pub sends: Vec<dz_ast::Send>,
    /// The whole `sends` clause as written, so a fix can replace it.
    pub sends_span: Option<Span>,
    /// `lends w, self`, as written: the parameters some call in a `parallel` block may change
    /// through, which its callers place on the heap (spec §22.12).
    pub lends: Vec<dz_ast::TiePath>,
    /// The whole `lends` clause as written, so a fix can replace it.
    pub lends_span: Option<Span>,
    /// The result's type as written, so a fix can say where the result lives after it.
    pub ret_span: Option<Span>,
    /// `-> String in xs@home`: an owned result that lives in an input's home, not where its
    /// caller keeps results (D-0097). Kept apart from [`Self::ret_ties`], which say where a
    /// view points.
    pub ret_home: Vec<dz_ast::TiePath>,
    /// The whole `in …` after the result, as written, so a fix can rewrite its homes.
    pub ret_in_span: Option<Span>,
    /// The type each keyed step of its clauses names, `@[A::Target]`, by the step's span,
    /// lowered where the function is declared and substituted with the rest of the signature
    /// at a call, so a generic method's tie is keyed by what the call chose (spec §22.8).
    pub tie_keys: Vec<(Span, Ty)>,
    /// A C or C++ function, whose header says nothing of what it kills: a call to it kills
    /// everything reachable through its `&mut` and `^mut` arguments, and `kills` is empty.
    pub kills_unknown: bool,
    /// `#[main_thread]`: runs on the main thread only, since it touches a plain static or C
    /// that is not thread-safe, itself or through a call (spec §22.5). An imported function
    /// is, unless its recipe says `thread_safe`.
    pub main_thread: bool,
    /// The `#[main_thread]` as written, for a fix that removes it.
    pub main_thread_span: Option<Span>,
    /// `#[no_heap]`: nothing it does, or anything it calls does, allocates on the heap
    /// (spec §14.6, D-0144), as written, for where an error points.
    pub no_heap: Option<Span>,
    /// `main`, a `#[test]` or a `#[bench]`: called by no Dazzle code, on the main thread
    /// already, so `#[main_thread]` is never needed on one (spec §22.5).
    pub entry_point: bool,
}

impl FnSig {
    /// The element type of the variadic parameter, if there is one.
    pub fn variadic_elem(&self) -> Option<&Ty> {
        match &self.params.get(self.variadic?)?.ty {
            Ty::Slice { elem, .. } => Some(elem),
            _ => None,
        }
    }

    /// The index of the pack parameter, `args: ..T` with `T` a pack, if the variadic
    /// parameter is one: its type is a tuple, where a variadic slice's is a slice — before
    /// the pack is solved, `(..T)`, and after, the tuple of what it was solved to (spec §8.7).
    pub fn pack_param(&self) -> Option<usize> {
        let at = self.variadic?;
        matches!(self.params.get(at)?.ty, Ty::Tuple(_)).then_some(at)
    }

    /// Parameters that must be supplied, i.e. those without a default (spec §7.2).
    pub fn required(&self) -> usize {
        self.params.iter().filter(|p| !p.has_default).count()
    }

    pub fn is_generic(&self) -> bool {
        !self.generics.is_empty()
    }
}

#[derive(Clone, Debug, Default)]
pub struct StructSig {
    /// The file of each method written in an `impl World { … }` block, by key: its spans
    /// are offsets into that file. The type's other methods are in its own file (spec §7.3,
    /// D-0139).
    pub method_files: HashMap<String, FileId>,
    /// The base's fields first, then this type's own — so a `&Derived` is already a
    /// `&Base` at offset zero, and the C++ output can be real single inheritance
    /// (spec §7.3, 18.32). `inherited` says where the type's own begin, and every field
    /// index in the HIR is an index into this one flat list.
    pub fields: Vec<FieldSig>,
    /// `struct Button : UiElement` — the one struct this one inherits from (18.32).
    pub base: Option<SymbolId>,
    /// An imported C++ class's public bases, its bases' bases too: what a `&` to it
    /// converts to (spec §15.2, T-0018). Not [`StructSig::base`], whose fields a Dazzle
    /// struct holds at offset zero and flattens into its own: the import has placed a C++
    /// class's inherited fields already, wherever C++ put them.
    pub foreign_bases: Vec<SymbolId>,
    /// The base's type arguments, `[i32]` for `struct Button : Panel<i32>` — written in
    /// terms of this type's own parameters, `[T]` for `struct Slider<T> : Panel<T>`. Empty
    /// for a base that is not generic (T-0035).
    pub base_args: Vec<Ty>,
    /// How many leading entries of `fields` came from bases. Zero without a base.
    pub inherited: usize,
    /// Does this type, or anything it inherits from, declare a `virtual` method? A C++
    /// class with one is never trivially copyable and needs a virtual destructor, so this
    /// is asked well away from the declaration that caused it.
    pub polymorphic: bool,
    /// An imported C struct whose header declares it and never defines it — a handle
    /// (spec §15.2, §18.40). No fields to name, not copyable, never used by value.
    pub opaque: bool,
    /// An imported C `union`: its members are one piece of memory rather than fields beside
    /// each other, so a literal may set only one of them (spec §15.2, §18.41).
    pub is_union: bool,
    /// An imported C++ class whose death runs code: a destructor, its own or a member's, or
    /// a move constructor, which keeps it on the heap in C (T-0352). Its drop is that
    /// destructor, through a wrapper, and the type is move-only, because copying its bytes
    /// would run the destructor twice (spec §15.2, §6.3).
    pub cpp_owned: bool,
    /// An imported C++ class that declares constructors, none of which can be called with no
    /// arguments: nothing can build one at its default, so an element of one is never made
    /// that way (`List::resize`, T-0230). Every Dazzle type has a default.
    pub no_default: bool,
    /// An imported C++ class only a constructor makes: one with a virtual function, a
    /// `virtual` base, or a constructor it or a base declares, which is no C++ aggregate. A
    /// literal of it is refused, since it would leave out its vtable or step around its
    /// constructor (spec §15.2, T-0367).
    pub ctor_only: bool,
    /// An imported C++ class C++ packs to one byte: a member of it may sit at any address,
    /// so, as a bit-field, it has no address to take, and is read by value (spec §15.2,
    /// T-0383).
    pub packed: bool,
    /// Keyed by method key: the name itself, or `name#1`, `name#2`… for a second and later
    /// method of the same name, which is allowed only for implementations of one trait at
    /// different arguments (spec §18.27).
    pub methods: HashMap<String, FnSig>,
    /// The keys of the `fn` members, in declaration order.
    pub method_keys: Vec<String>,
    /// The keys sharing each method name, first-declared first.
    pub overloads: HashMap<String, Vec<String>>,
    pub ctors: Vec<FnSig>,
    /// `copy(other: &Self)` — its presence is what makes an otherwise move-only type
    /// copyable (spec §6.3). The signature is kept for the parameter's span.
    pub copy: Option<FnSig>,
    /// `drop()` — its presence makes the type move-only and gives it a C++ destructor
    /// (spec §6.3, §6.6).
    pub drop: Option<FnSig>,
    /// `type Item` on a trait, `type Item = ^T` on an implementer (spec §8.5).
    ///
    /// `None` is a trait naming a type it does not choose; `Some` is an implementer
    /// choosing one. That is the whole distinction between the two, so one map serves both
    /// and conformance is "every `None` on the trait has a `Some` on the implementer".
    pub assoc_types: Vec<AssocType>,
    /// `const Global: ^mut Allocator = …` declared in the type (spec §7.3).
    pub consts: Vec<AssocConst>,
    /// `tie @items = m_data`, `tie [*] = m_data[*]`: the ties this type declares, in order,
    /// not counting a base's (spec §6.7). [`ties::check_struct`] says what is wrong with them.
    pub ties: Vec<TieSig>,
    /// `tie @[T] = m_sets[T]`: one tie for each type, each apart from the others', kept
    /// apart from [`Self::ties`] since it has no name and is not `[*]` (spec §22.8).
    pub keyed_tie: Option<TieSig>,
}

/// A tie a struct declares and the paths, from its own fields, of the memory it stands for
/// (spec §6.7). Kept as written, like a signature's clause, since the paths need every
/// type's fields; [`ties`] resolves them.
#[derive(Clone, Debug)]
pub struct TieSig {
    /// `None` for `tie [*]` and `tie @[T]`.
    pub name: Option<String>,
    pub paths: Vec<dz_ast::TiePath>,
    /// `tie @[T]`: the key's parameter, which its paths' keyed steps name, and the type each
    /// of those steps names, by its span (spec §22.8).
    pub key: Option<ty::Param>,
    pub keys: Vec<(Span, Ty)>,
    /// The `@items` or `[*]` being declared.
    pub span: Span,
}

/// A constant named through its type: `Allocators::Global` (spec §3.3, §7.3).
#[derive(Clone, Debug)]
pub struct AssocConst {
    pub name: String,
    pub ty: Ty,
    pub vis: Vis,
    pub span: Span,
    /// A C++ class's `static constexpr`, which has no body: the value the C is written
    /// with, `1024` or `2.5f` (spec §15.2).
    pub foreign: Option<String>,
}

#[derive(Clone, Debug)]
pub struct AssocType {
    pub name: String,
    pub ty: Option<Ty>,
    /// `type Item : Format` — what an implementer's choice must satisfy (spec §8.5).
    pub bounds: Vec<TraitRef>,
    pub span: Span,
    /// `view type Item`: written on a trait, an implementation may choose a view for it
    /// (spec §6.7). Written on an implementation, it is an error.
    pub is_view: bool,
}

/// One `impl Trait for Type` (spec §7.6). An implementation has no name, so it is addressed
/// by its position in [`TypeTable::impls`].
///
/// The trait's arguments and the type may both mention the implementation's own parameters:
/// `impl<T: Copy> Copy for Buffer<T>` has `self_ty` `Buffer<T>` with `T` among `generics`,
/// and applies to `Buffer<f32>` by matching `T` to `f32` and checking `f32: Copy`.
#[derive(Clone, Debug)]
pub struct ImplSig {
    pub trait_ref: TraitRef,
    pub self_ty: Ty,
    pub generics: Vec<ParamDef>,
    /// `Self` already replaced by `self_ty`.
    pub methods: HashMap<String, FnSig>,
    /// The methods in declaration order, so everything built from them is deterministic.
    pub method_order: Vec<String>,
    /// This implementation's choices — which is why `Mat4 × Vec4` and `Mat4 × f32` can
    /// each have their own `Output` (spec §8.5, §18.29).
    pub assoc_types: Vec<AssocType>,
    pub module: ModuleId,
    pub file: FileId,
    /// The trait as written, which is what diagnostics about the implementation point at.
    pub span: Span,
    /// The whole `impl … { … }`, braces included. `span` points at the trait name, which is
    /// where a reader should look; this is where a *fix* writes a method that is missing.
    pub block_span: Span,
    /// A C++ class's operator, by its index among the class's methods: the implementation
    /// has no body, and its method is that operator's wrapper (T-0358).
    pub foreign: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct VariantSig {
    pub name: String,
    pub fields: Vec<FieldSig>,
    pub span: Span,
    /// A bare union variant names an existing struct and carries a value of it, so its
    /// payload is that struct — its fields, defaults and methods — rather than a field list
    /// of the variant's own, and `fields` is empty (spec §7.5, 18.45).
    pub carries: Option<SymbolId>,
}

#[derive(Clone, Debug)]
pub enum ItemSig {
    Struct(StructSig),
    Union {
        variants: Vec<VariantSig>,
        /// Its methods (spec §7.5, 18.78), kept as a struct's are so that a method call
        /// is resolved the same way on either. Nothing else in it is ever filled in.
        methods: StructSig,
    },
    Enum {
        backing: IntTy,
        variants: Vec<VariantSig>,
        /// The `= n` a variant was given, by position. `None` means "one more than the
        /// previous", which C++ spells the same way, so codegen prints nothing for it.
        values: Vec<Option<i128>>,
        /// Declared by a C or C++ header (spec §15), whose C++ is the header's own: it has
        /// none of the functions codegen writes after a Dazzle enum, so no `Enum` (D-0130).
        foreign: bool,
        /// `#[flags]`: a value is any combination of the variants, each zero or one bit, made
        /// with `.{ .A, .B }` and tested with `has`, so it has `Flags` and no `Enum` and no
        /// `switch` (spec §7.4, D-0175).
        flags: bool,
    },
    Trait(StructSig),
    Fn(FnSig),
    Const(Ty),
    /// A `static` and its declared type (spec §7.7).
    Static(Ty),
    /// A header's name for a function type, and that type (spec §15.2; T-0094).
    TypeAlias(Ty),
}

/// Everything the body checker needs to know about declarations.
#[derive(Clone)]
pub struct TypeTable {
    /// Every `#[test] fn`, in declaration order across the workspace (spec §19 M14).
    /// Held here because both halves of the build ask about it: a normal build leaves
    /// these functions out entirely, and `dz test` generates an entry point that is
    /// nothing but calls to them.
    pub tests: Vec<SymbolId>,
    /// Every `#[bench] fn`, the same way (spec §19 M15). Separate from `tests` because
    /// the two are run by different commands and neither belongs in the other's binary.
    pub benches: Vec<SymbolId>,
    /// Every `#[export] fn` C can call, in declaration order across the workspace (spec
    /// §15.5, T-0083). A library's C surface is its root module's.
    pub exports: Vec<SymbolId>,
    sigs: sigs::Sigs,
    /// [`ties::elements_in`]'s answers, once checking is done.
    pub(crate) elements: sigs::ElementsCache,
    /// [`TypeTable::kept`]'s values.
    kept: sigs::Kept,
    /// An imported integer constant's value, by its symbol: it is untyped as a literal is,
    /// so a narrow context checks its range as a literal's (spec §5.1, §15.2, T-0021).
    pub foreign_ints: HashMap<SymbolId, i128>,
    /// Imported variadic functions of `printf`'s kind, whose last argument is a text the call
    /// passes after a `"%s"` format (spec §15.2, T-0008).
    pub printf_fns: HashSet<SymbolId>,
    /// The generic parameters of a struct, union or trait, in declaration order (spec
    /// §8.1). A generic *function*'s parameters live on its [`FnSig`] instead, because a
    /// method has a signature but no `SymbolId` of its own.
    type_params: HashMap<SymbolId, Vec<ParamDef>>,
    /// Bounds by parameter id, so a `Ty::Param` reached from anywhere can be asked what it
    /// is allowed to do.
    param_bounds: HashMap<u32, Vec<TraitRef>>,
    /// A trait's associated types, as parameters (spec §8.5). Inside the trait `Item` is a
    /// type nobody has chosen; reading a method through an implementer substitutes each of
    /// these with whatever that implementer chose.
    assoc_params: HashMap<SymbolId, Vec<(String, ty::Param)>>,
    /// Every declaration's associated types, resolved. Collected before signatures, because
    /// a method may return one and be written above it.
    assoc_decls: HashMap<SymbolId, Vec<AssocType>>,
    /// A trait's supertraits, `trait Ord : Eq` (spec §7.6).
    declared_traits: HashMap<SymbolId, Vec<TraitRef>>,
    /// The prelude's `Copy`, which every copyable type satisfies (spec §8.2). Held here
    /// because copyability is asked from every phase.
    copy_trait: Option<SymbolId>,
    /// The prelude's `Drop`, for the same reason — and so that inheriting a base's
    /// implementations can leave the two special members alone (spec §6.1, §7.3).
    drop_trait: Option<SymbolId>,
    /// The prelude's `Send` and `Share`, which a type has from its fields (spec §22.2).
    send_trait: Option<SymbolId>,
    share_trait: Option<SymbolId>,
    /// The prelude's `Reference`, which `ref A` implies and every `&T` and `&mut T` has, with
    /// `Target` their `T` (spec §22.8).
    pub(crate) reference_trait: Option<SymbolId>,
    /// `std`'s private `Synchronises`: `Mutex` and `Atomic`, whose statics need no
    /// `#[main_thread]` (spec §22.5).
    synchronises_trait: Option<SymbolId>,
    /// `std`'s `Rc` and `Weak`, in that order: what crosses into parallel code as its value
    /// does, and reaches the one place every `Rc` of a type stands for (spec §14.5, §22.4).
    handles: Vec<SymbolId>,
    /// The standard library's module, whose implementations of `Send` and `Share` are the
    /// only ones that count (spec §22.2).
    pub(crate) std_module: Option<dz_project::ModuleId>,
    /// The traits written `#[not_inherited]`, which describe a whole value, so a derived
    /// struct that adds fields implements them itself (spec §7.3, T-0619).
    pub(crate) not_inherited: HashSet<SymbolId>,
    /// The statics written `#[thread_local]`, of which each thread has its own (spec §7.7).
    thread_locals: HashSet<SymbolId>,
    /// Every `impl Trait for Type`, in declaration order (spec §7.6).
    impls: Vec<ImplSig>,
    /// `impls` by the head of the type each is for, in declaration order, so a question
    /// about one type tries only the implementations that could be for it rather than
    /// every one in the program, which made every phase that asks grow with the square of
    /// the program (T-0187). `None` holds the ones for a bare parameter, which could be
    /// for anything.
    impls_by_head: HashMap<Option<impls::ImplHead>, Vec<usize>>,
    /// The `impl Drop` / `impl Copy` of each struct that has one (spec §6.1). They are
    /// implementations like any other, but they become the struct's C++ destructor and
    /// copy constructor, so each struct has at most one of each and they are found by struct.
    drop_impls: HashMap<SymbolId, usize>,
    copy_impls: HashMap<SymbolId, usize>,
    /// The standard library's traits by name, for the ones the primitives implement
    /// (spec §11.2, §14.4).
    prelude_names: HashMap<SymbolId, String>,
    /// The standard library's structs, whose fields short of `pub` a diagnostic does not name.
    std_structs: std::collections::HashSet<SymbolId>,
    /// Every `view struct`, known from pass 0 (spec §6.7).
    view_structs: std::collections::HashSet<SymbolId>,
}

thread_local! {
    /// The types `copyable_guarded` is working out, while an `impl Copy`'s bounds are being
    /// checked. `List<T>` is `impl<T: Copy> Copy`, so whether `union Json { Array { items:
    /// List<Json> } }` copies asks whether `Json` does, through `impl_applies` and
    /// `implements`, which know nothing of the question already being answered: it started
    /// again from an empty stack, forever, and the compiler overflowed its own stack (T-0173).
    /// Kept here rather than in the table, which is shared between threads and asked through
    /// `&self`.
    static COPY_STACK: std::cell::RefCell<Vec<SymbolId>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl TypeTable {
    pub fn get(&self, id: SymbolId) -> Option<&ItemSig> {
        self.sigs.get(&id)
    }

    /// Whether `sym` is a `view struct`, placed only where a reference may be (spec §6.7).
    pub fn is_view_struct(&self, sym: SymbolId) -> bool {
        self.view_structs.contains(&sym)
    }

    /// Whether a struct that is no `view struct` is a view through its arguments: one given a
    /// view for a `view` parameter, `List<&str>`, is placed as a reference is, while
    /// `List<i32>` is not (T-0313).
    pub fn view_by_args(&self, sym: SymbolId, args: &[Ty]) -> bool {
        // Only a parameter some field holds, through a pointer or a container: `Key<T>`,
        // which only names its `T`, is no view whatever it names.
        let Some(s) = self.struct_sig(sym) else { return false };
        self.type_params(sym).iter().zip(args).any(|(p, a)| {
            p.param.view
                && self.stored_as_view(a)
                && s.fields.iter().any(|f| f.ty.mentions_param(p.param.id))
        })
    }

    /// Whether a value of `t` is a view only a view may hold, as D-0093 places one: a `view
    /// struct`, a `view` type parameter, an associated type a trait declares `view`, or a
    /// tuple, optional or array of one (spec §6.7). Text is one too, `&str` and `^str`, since
    /// it is borrowed (T-0109); static text, `const &str`, is not. Slices join these with
    /// T-0110; until then they are values.
    pub fn placed_as_view(&self, t: &Ty) -> bool {
        match t {
            // A slice is borrowed too (T-0110); a static table, `const &[]T`, is not.
            // A C string is borrowed too, `&cstr` (T-0112); C's `^cstr` is untied, and a
            // literal's `const &cstr` never dies, so neither is a view.
            Ty::Str | Ty::Slice { .. } | Ty::CStr => true,
            // A closure holds the addresses of what it captured (spec §7.8).
            Ty::Fn { view: true, .. } => true,
            Ty::Named { sym, args } => self.is_view_struct(*sym) || self.view_by_args(*sym, args),
            Ty::Param(p) => p.view,
            Ty::Assoc(p) => {
                self.assoc_params(p.trait_sym).iter().any(|(n, q)| *n == *p.name && q.view)
            }
            Ty::Tuple(parts) => parts.iter().any(|p| self.placed_as_view(p)),
            // `..A::Pool`: as much a view as one of them may be (spec §8.7).
            Ty::Each(e) => self.placed_as_view(&e.ty),
            Ty::Optional(inner) | Ty::Array { elem: inner, .. } => self.placed_as_view(inner),
            _ => false,
        }
    }

    /// Whether a value of `t` may live only where a reference does: [`Self::placed_as_view`]'s
    /// views, and a reference itself, alone or in a tuple, optional or array (spec §5.2,
    /// §6.7). This is what a container's element, a plain parameter's argument, a static or a
    /// union's payload may not be; a reference held there would outlive its referent with
    /// nothing to tie it (T-0212). Kept apart from `placed_as_view`, which the ties check
    /// asks of a value it already follows as a reference when it is one.
    pub fn stored_as_view(&self, t: &Ty) -> bool {
        match t {
            Ty::Ref { .. } => true,
            Ty::Tuple(parts) => parts.iter().any(|p| self.stored_as_view(p)),
            Ty::Each(e) => self.stored_as_view(&e.ty),
            Ty::Optional(inner) | Ty::Array { elem: inner, .. } => self.stored_as_view(inner),
            _ => self.placed_as_view(t),
        }
    }

    /// What a diagnostic says of a value [`Self::stored_as_view`] refuses, as a verb phrase:
    /// "is a view", or for one that is only so through a reference "is a reference" or, a
    /// tuple holding one say, "holds a reference", so `&i32` is not called a view.
    pub fn stored_view_word(&self, t: &Ty) -> &'static str {
        if self.placed_as_view(t) {
            "is a view"
        } else if matches!(t, Ty::Ref { .. }) {
            "is a reference"
        } else {
            "holds a reference"
        }
    }

    /// Whether a value of `t` holds a reference field somewhere inline: a view struct's
    /// `&T`, directly or in a field, tuple or array of one. Such a value has no defaults to
    /// start from, since a reference has no zero value (spec §6.2, §6.7). An optional does
    /// not count: its default is `none`.
    pub fn holds_reference(&self, t: &Ty) -> bool {
        self.holds_reference_within(t, 0)
    }

    fn holds_reference_within(&self, t: &Ty, depth: usize) -> bool {
        // A struct cannot hold itself inline, so a real type ends long before this; the
        // bound only keeps a checker bug from looping.
        if depth > 32 {
            return false;
        }
        match t {
            Ty::Named { sym, args } if self.is_view_struct(*sym) => {
                let Some(sig) = self.struct_sig(*sym) else { return false };
                self.field_types(*sym, args, &sig.fields).iter().any(|f| {
                    matches!(f, Ty::Ref { .. }) || self.holds_reference_within(f, depth + 1)
                })
            }
            Ty::Tuple(parts) => parts.iter().any(|p| self.holds_reference_within(p, depth + 1)),
            Ty::Array { elem, .. } => self.holds_reference_within(elem, depth + 1),
            _ => false,
        }
    }

    /// The generic parameters of a type declaration, empty if it has none.
    pub fn type_params(&self, id: SymbolId) -> &[ParamDef] {
        self.type_params.get(&id).map_or(&[], |v| v.as_slice())
    }

    /// What a generic parameter is allowed to do (spec §8.1). Empty means §8.2's
    /// unbounded case, not "unknown".
    pub fn bounds_of<'a>(&'a self, p: &'a ty::Param) -> &'a [TraitRef] {
        if let Some(bounds) = &p.bounds {
            return bounds;
        }
        // A pack's element is bounded as the pack is (spec §8.7).
        self.param_bounds.get(&p.declared()).map_or(&[], |v| v.as_slice())
    }

    /// Why `#for` cannot go over the fields of `t`, or `None` where it can, or where only an
    /// instance can say (spec §13.6). Asked of the type the loop names as its body is checked,
    /// and of the one it is in each instance.
    pub fn fields_not_walked(&self, t: &Ty) -> Option<NotWalked> {
        let no = |what: &str, help: &str| {
            Some(NotWalked { what: what.to_owned(), help: help.to_owned() })
        };
        let Ty::Named { sym, .. } = t else {
            return match t {
                Ty::Param(p) if p.reference => no(
                    "always a reference",
                    "take the struct itself as a type parameter, `fn f<T>(x: &T)` (spec §13.6)",
                ),
                Ty::Param(p) if !p.pack => None,
                Ty::Assoc(_) | Ty::Error => None,
                Ty::SelfTy => no(
                    "no type outside one",
                    "`Self` is the type a method, a trait or an `impl` is of; name the type here \
                     (spec §7.3, §13.6)",
                ),
                Ty::Tuple(_) => no(
                    "a tuple",
                    "its parts are read by position, `t.0`, or as a pack (spec §8.7, §13.6)",
                ),
                _ => no("no struct", STRUCTS_ONLY),
            };
        };
        match self.get(*sym) {
            // `Self`, in a trait's default body.
            Some(ItemSig::Trait(_)) => None,
            Some(ItemSig::Struct(s)) => {
                // What a header declares may have no field to name, no address for one, or a
                // copy C has no form for.
                let member = s.fields.iter().find(|f| {
                    f.bitfield
                        || s.packed
                        || f.read_only
                        || (f.foreign && matches!(f.ty, Ty::Array { .. }))
                });
                if s.opaque || s.cpp_owned {
                    no("a type whose fields the header does not give", STRUCTS_ONLY)
                } else if s.is_union {
                    no("a C union, whose members share their memory", STRUCTS_ONLY)
                } else if let Some(f) = member {
                    no(
                        &format!("imported, with a member no reference reaches, `{}`", f.name),
                        STRUCTS_ONLY,
                    )
                } else {
                    None
                }
            }
            Some(ItemSig::Union { .. }) => no(
                "a union, which has one variant's fields at a time",
                "`switch` over its variants instead (spec §10.3, §13.6)",
            ),
            Some(ItemSig::Enum { .. }) => no("an enum", STRUCTS_ONLY),
            _ => no("no struct", STRUCTS_ONLY),
        }
    }

    /// `trait Ord : Eq` — the traits a trait requires (spec §7.6).
    pub fn supertraits(&self, t: SymbolId) -> &[TraitRef] {
        self.declared_traits.get(&t).map_or(&[], |v| v.as_slice())
    }

    /// Every trait obligation implied by `roots`, supertraits included (spec §7.6).
    ///
    /// A supertrait's arguments are written in terms of its *subtrait's* parameters, so
    /// `trait Pair<A> : Eq<A>` reached through `Pair<i32>` yields `Eq<i32>` and not `Eq<A>`.
    /// Substituting on the way down is the whole reason this is not a plain graph walk.
    /// `self_ty` is what the obligations are on, which is what `Self` means throughout.
    pub fn trait_closure(&self, roots: &[TraitRef], self_ty: &Ty) -> Vec<TraitRef> {
        let mut out: Vec<TraitRef> = Vec::new();
        let mut queue: Vec<TraitRef> = roots.to_vec();
        while let Some(r) = queue.pop() {
            if out.iter().any(|x| x.trait_sym == r.trait_sym && x.args == r.args) {
                continue;
            }
            let map = subst_map(&r, self.type_params(r.trait_sym));
            for s in self.supertraits(r.trait_sym) {
                queue.push(TraitRef {
                    trait_sym: s.trait_sym,
                    args: s
                        .args
                        .iter()
                        .map(|a| ty::substitute_with(a, &map, Some(self_ty)))
                        .collect(),
                    span: r.span,
                });
            }
            out.push(r);
        }
        out
    }

    /// A trait's associated types, as parameters (spec §8.5).
    pub fn assoc_params(&self, t: SymbolId) -> &[(String, ty::Param)] {
        self.assoc_params.get(&t).map_or(&[], |v| v.as_slice())
    }

    /// What the implementation of `r` for `self_ty` chose for each of the trait's
    /// associated types (spec §8.5).
    ///
    /// Each implementation chooses its own, so `Mat4`'s `Mul<Vec4>` and `Mul<f32>` can
    /// answer `Output` differently (§18.29). A `Ty::Param` has no implementation — the bound
    /// says `T: Iterate` without saying what `T::Item` is — so its associated types stay
    /// themselves, which is exactly right for a body checked once at its definition.
    pub fn assoc_bindings(&self, r: &TraitRef, self_ty: &Ty) -> HashMap<u32, Ty> {
        let mut map = HashMap::new();
        // Read through a bound, `T: Iterate`, nothing has chosen `Item` yet: it is the
        // projection `T::Item`, which is one type wherever it is reached from `T` and
        // becomes the implementation's choice once `T` is known (spec §8.5).
        if ty::is_abstract(self_ty) {
            for (name, param) in self.assoc_params(r.trait_sym) {
                map.insert(
                    param.id,
                    Ty::Assoc(Rc::new(ty::Proj {
                        on: self_ty.clone(),
                        trait_sym: r.trait_sym,
                        trait_args: r.args.clone(),
                        name: Rc::from(name.as_str()),
                    })),
                );
            }
            return map;
        }
        let Some((idx, imap)) = self.impl_of(r, self_ty) else { return map };
        let imp = &self.impls[idx];
        for (name, param) in self.assoc_params(r.trait_sym) {
            if let Some(chosen) = imp.assoc_types.iter().find(|a| &a.name == name) {
                if let Some(ty) = &chosen.ty {
                    map.insert(param.id, self.subst_with(ty, &imap, Some(self_ty)));
                }
            }
        }
        map
    }

    /// What a projection stands for once its base is concrete: the choice the
    /// implementation for that base made (spec §8.5). `None` while the base is still a
    /// parameter, when the projection is itself the answer.
    pub fn project(&self, p: &ty::Proj) -> Option<Ty> {
        if ty::is_abstract(&p.on) {
            return None;
        }
        if p.on.is_wildcard() {
            return Some(Ty::Error);
        }
        // `A::Target` of a `ref A` given `&T` or `&mut T` is the `T`; no `impl` says so
        // (spec §22.8).
        if Some(p.trait_sym) == self.reference_trait {
            return Some(match &p.on {
                Ty::Ref { inner, .. } => (**inner).clone(),
                _ => Ty::Error,
            });
        }
        // The machine's types implement the arithmetic traits with no `impl` to choose an
        // `Output`, and what they produce is themselves: `i32 + i32` is an `i32` (§11.2).
        if let Some(trait_name) = self.prelude_names.get(&p.trait_sym) {
            if &*p.name == "Output" && self.builtin_implements(&p.on, trait_name, &p.trait_args) {
                return Some(p.on.clone());
            }
        }
        let r =
            TraitRef { trait_sym: p.trait_sym, args: p.trait_args.clone(), span: Span::new(0, 0) };
        // No implementation means a bound went unchecked somewhere, which has been
        // reported where it was; the error type keeps this from saying it again.
        let Some((idx, imap)) = self.impl_of(&r, &p.on) else { return Some(Ty::Error) };
        let chosen = self.impls[idx].assoc_types.iter().find(|a| *a.name == *p.name);
        let Some(chosen) = chosen.and_then(|a| a.ty.as_ref()) else { return Some(Ty::Error) };
        Some(self.normalize(&ty::substitute_with(chosen, &imap, Some(&p.on))))
    }

    /// `t` with every projection whose base is now concrete replaced by what the
    /// implementation chose (spec §8.5). Substitution can make a base concrete —
    /// `T::Item` with `T = SliceIter<i32>` is `&i32` — so everything that substitutes into
    /// a type a body will be checked or emitted with goes through [`TypeTable::subst`],
    /// which ends here.
    pub fn normalize(&self, t: &Ty) -> Ty {
        if !ty::has_assoc(t) {
            return t.clone();
        }
        match t {
            Ty::Assoc(p) => {
                let p = ty::Proj {
                    on: self.normalize(&p.on),
                    trait_sym: p.trait_sym,
                    trait_args: p.trait_args.iter().map(|a| self.normalize(a)).collect(),
                    name: p.name.clone(),
                };
                self.project(&p).unwrap_or_else(|| Ty::Assoc(Rc::new(p)))
            }
            _ => ty::map_parts(t, &|x| self.normalize(x)),
        }
    }

    /// [`ty::substitute`], then [`TypeTable::normalize`]: a substitution as the checker and
    /// monomorphization need it, with no projection left whose base is known.
    pub fn subst(&self, t: &Ty, map: &HashMap<u32, Ty>) -> Ty {
        self.normalize(&ty::substitute(t, map))
    }

    /// [`ty::substitute_with`], then [`TypeTable::normalize`].
    pub fn subst_with(&self, t: &Ty, map: &HashMap<u32, Ty>, self_ty: Option<&Ty>) -> Ty {
        self.normalize(&ty::substitute_with(t, map, self_ty))
    }

    /// What a projection is known to implement: the bounds its trait puts on the
    /// associated type, `type Iter : Iterate`, as seen through the projection's trait
    /// arguments, with `Self` read as the projection itself (spec §8.5).
    pub fn assoc_bounds(&self, p: &ty::Proj) -> Vec<TraitRef> {
        let decl =
            self.assoc_decls.get(&p.trait_sym).and_then(|d| d.iter().find(|a| *a.name == *p.name));
        let Some(decl) = decl else { return Vec::new() };
        let me = Ty::Assoc(Rc::new(p.clone()));
        let map: HashMap<u32, Ty> = self
            .type_params(p.trait_sym)
            .iter()
            .map(|d| d.param.id)
            .zip(p.trait_args.iter().cloned())
            .collect();
        decl.bounds
            .iter()
            .map(|b| TraitRef {
                trait_sym: b.trait_sym,
                args: b.args.iter().map(|a| ty::substitute_with(a, &map, Some(&me))).collect(),
                span: b.span,
            })
            .collect()
    }

    /// A trait's own type, as `Self` is spelled in the trait's default bodies: the trait
    /// itself, whose closure is what every implementer has (spec §7.6, T-0242). `None` for
    /// anything else.
    pub fn self_trait_bounds(&self, t: &Ty) -> Option<Vec<TraitRef>> {
        let Ty::Named { sym, args } = t else { return None };
        matches!(self.get(*sym), Some(ItemSig::Trait(_)))
            .then(|| vec![TraitRef { trait_sym: *sym, args: args.clone(), span: Span::new(0, 0) }])
    }

    /// What a type nobody has chosen yet may do — a parameter's bounds, or a projection's
    /// (spec §8.1, §8.5). Empty for anything else, which has implementations instead.
    pub fn abstract_bounds(&self, t: &Ty) -> Vec<TraitRef> {
        match t {
            Ty::Param(p) => self.bounds_of(p).to_vec(),
            Ty::Assoc(p) => self.assoc_bounds(p),
            _ => Vec::new(),
        }
    }

    /// One of a trait's methods, as seen through `r` applied to `self_ty` (spec §7.6).
    ///
    /// Three substitutions happen at once: the trait's own parameters become `r`'s
    /// arguments, its associated types become the implementer's choices, and `Self` becomes
    /// the type the trait is applied to. Reading `Mul<f32>`'s `mul` off a `Vec3` that chose
    /// `type Output = Vec3` therefore gives `fn mul(&self, rhs: &f32) -> Vec3`.
    pub fn trait_method(&self, r: &TraitRef, self_ty: &Ty, name: &str) -> Option<FnSig> {
        let sig = self.struct_sig(r.trait_sym)?.methods.get(name)?;
        let mut map = subst_map(r, self.type_params(r.trait_sym));
        map.extend(self.assoc_bindings(r, self_ty));
        Some(FnSig {
            params: sig
                .params
                .iter()
                .map(|p| ParamSig {
                    name: p.name.clone(),
                    ty: self.subst_with(&p.ty, &map, Some(self_ty)),
                    has_default: p.has_default,
                    caller_default: p.caller_default.clone(),
                    c_cast: p.c_cast.clone(),
                    tie: p.tie.clone(),
                    into: p.into.clone(),
                    ty_span: p.ty_span,
                    nonnull: p.nonnull,
                    frees: p.frees,
                    span_len: p.span_len.clone(),
                })
                .collect(),
            ret: self.subst_with(&sig.ret, &map, Some(self_ty)),
            ..sig.clone()
        })
    }

    /// A later phase's own `T`, kept with this table: for answers that are a function of the
    /// finished table, which it works out once (T-0291). `None` while the table is still
    /// being built, when an answer may change as declarations arrive.
    pub fn kept<T: std::any::Any + Default>(&self) -> Option<std::rc::Rc<T>> {
        self.kept.get()
    }

    pub fn struct_sig(&self, id: SymbolId) -> Option<&StructSig> {
        match self.sigs.get(&id)? {
            ItemSig::Struct(s) | ItemSig::Trait(s) => Some(s),
            _ => None,
        }
    }

    /// The value of the enum `sym`'s variant `index`: a variant with none written is one more
    /// than the one before it, and the first is 0 (spec §7.4).
    pub fn enum_value(&self, sym: SymbolId, index: usize) -> Option<i128> {
        let ItemSig::Enum { values, .. } = self.sigs.get(&sym)? else { return None };
        let from = (0..=index).rev().find_map(|i| Some((i, values.get(i).copied().flatten()?)));
        Some(from.map_or(index as i128, |(i, v)| v + (index - i) as i128))
    }

    /// Does the enum `sym` name no variant for 0, so that it has no default (spec §7.4,
    /// D-0192)? A header's enum is C's, which zeroes one and may hold any number in it, and
    /// 0 of a `#[flags]` enum is no flag.
    fn enum_without_zero(&self, sym: SymbolId) -> bool {
        match self.sigs.get(&sym) {
            Some(ItemSig::Enum { variants, foreign: false, flags: false, .. }) => {
                (0..variants.len()).all(|i| self.enum_value(sym, i) != Some(0))
            }
            _ => false,
        }
    }

    /// Where a type's methods are: a struct's or trait's signature, or a union's methods
    /// (spec §7.5). For method lookup only — a union has no fields or constructors, and
    /// asking [`TypeTable::struct_sig`] about one rightly says so.
    pub fn methods_sig(&self, id: SymbolId) -> Option<&StructSig> {
        match self.sigs.get(&id)? {
            ItemSig::Struct(s) | ItemSig::Trait(s) => Some(s),
            ItemSig::Union { methods, .. } => Some(methods),
            _ => None,
        }
    }

    /// `sym` and then each of its bases, nearest first. Stops at a cycle, which
    /// `flatten_bases` has already reported and broken (spec §7.3, 18.32).
    /// The struct that declares the field `name` of `sym`: `sym` itself, or the base it
    /// inherited the field from. A derived struct's fields begin with copies of its bases',
    /// and a field's visibility is its declaring struct's to grant (spec §4, T-0570).
    pub fn field_declarer(&self, sym: SymbolId, name: &str) -> SymbolId {
        self.with_bases(sym)
            .into_iter()
            .find(|x| {
                self.struct_sig(*x).is_some_and(|s| {
                    s.fields[s.inherited.min(s.fields.len())..].iter().any(|f| f.name == name)
                })
            })
            .unwrap_or(sym)
    }

    pub fn with_bases(&self, sym: SymbolId) -> Vec<SymbolId> {
        let mut chain = vec![sym];
        let mut at = self.struct_sig(sym).and_then(|s| s.base);
        while let Some(b) = at {
            if chain.contains(&b) {
                break;
            }
            chain.push(b);
            at = self.struct_sig(b).and_then(|s| s.base);
        }
        chain
    }

    /// Which type in `sym`'s chain declares a method of this name — `sym` itself if it
    /// does, else the nearest base that does. A derived type's own method wins, which is
    /// what makes `override` a replacement rather than an ambiguity (spec §7.3).
    pub fn method_owner(&self, sym: SymbolId, name: &str) -> Option<SymbolId> {
        self.with_bases(sym)
            .into_iter()
            .find(|s| self.methods_sig(*s).is_some_and(|x| x.overloads.contains_key(name)))
    }

    /// `sym` at `args`, seen as its ancestor `target`: the type arguments `target` has in
    /// that chain. `Button : Panel<i32>` seen as `Panel` is `[i32]`; `Slider<f32>`, with
    /// `Slider<T> : Panel<T>`, is `[f32]`. Empty when `target` is not generic, and `args`
    /// themselves when `target` is `sym` (spec §7.3, T-0035).
    pub fn args_as(&self, sym: SymbolId, args: &[Ty], target: SymbolId) -> Vec<Ty> {
        let mut at = sym;
        let mut at_args = args.to_vec();
        for _ in 0..self.with_bases(sym).len() {
            if at == target {
                return at_args;
            }
            let Some(s) = self.struct_sig(at) else { break };
            let Some(base) = s.base else { break };
            let map: HashMap<u32, Ty> = self
                .type_params(at)
                .iter()
                .map(|p| p.param.id)
                .zip(at_args.iter().cloned())
                .collect();
            at_args = s.base_args.iter().map(|t| self.subst(t, &map)).collect();
            at = base;
        }
        if at == target {
            at_args
        } else {
            Vec::new()
        }
    }

    /// Does `sym` inherit from `base`, at any depth? A `&Derived` is usable as a `&Base`
    /// exactly when this is true (spec §7.3, 18.32).
    pub fn inherits_from(&self, sym: SymbolId, base: SymbolId) -> bool {
        sym != base
            && (self.with_bases(sym).contains(&base)
                || self.struct_sig(sym).is_some_and(|s| s.foreign_bases.contains(&base)))
    }

    /// What stops code in `module`, inside the functions of `within`, from building a `t` at
    /// its default (spec §6.2). A type with constructors needs one callable with no arguments
    /// and visible from there, as in C++. One without is its fields, each judged from the
    /// type that declares it, which is what builds it. `Box`, `Rc` and `Weak` default to
    /// `null` whatever their constructors take (§14.5).
    pub fn missing_default(
        &self,
        res: &Resolution,
        t: &Ty,
        module: ModuleId,
        within: Option<SymbolId>,
    ) -> Option<NoDefault> {
        self.missing_default_within(res, t, module, within, 0)
    }

    fn missing_default_within(
        &self,
        res: &Resolution,
        t: &Ty,
        module: ModuleId,
        within: Option<SymbolId>,
        depth: usize,
    ) -> Option<NoDefault> {
        // A struct cannot hold itself inline; the bound only keeps a checker bug from looping.
        if depth > 32 {
            return None;
        }
        match t {
            Ty::Param(_) => Some(NoDefault::Param),
            Ty::Fn { .. } | Ty::Ref { .. } => Some(NoDefault::NeverNull),
            Ty::Array { elem, .. } => {
                self.missing_default_within(res, elem, module, within, depth + 1)
            }
            Ty::Tuple(parts) => parts
                .iter()
                .find_map(|p| self.missing_default_within(res, p, module, within, depth + 1)),
            Ty::Named { sym, args } => {
                // A union's default is its first variant, with its payload at its defaults.
                if let Some(ItemSig::Union { variants, .. }) = self.sigs.get(sym) {
                    let v = variants.first()?;
                    let own =
                        v.fields.iter().map(|f| f.has_default).chain(std::iter::repeat(false));
                    return self
                        .payload_types(*sym, args, v)
                        .iter()
                        .zip(own)
                        .filter(|(_, has_default)| !has_default)
                        .find_map(|(t, _)| {
                            self.missing_default_within(res, t, module, Some(*sym), depth + 1)
                        })
                        .filter(|n| matches!(n, NoDefault::NeverNull | NoDefault::Enum(_)));
                }
                if self.enum_without_zero(*sym) {
                    return Some(NoDefault::Enum(*sym));
                }
                let sig = self.struct_sig(*sym)?;
                let symbol = res.symbol(*sym);
                let handle = symbol.module == res.prelude
                    && matches!(symbol.name.as_str(), "Box" | "Rc" | "Weak");
                if sig.is_union || handle {
                    return None;
                }
                if sig.no_default {
                    return Some(NoDefault::Struct(*sym));
                }
                if !sig.ctors.is_empty() {
                    let reachable = |c: &FnSig| {
                        within == Some(*sym)
                            || match c.vis {
                                Vis::Public => true,
                                Vis::Protected => {
                                    within.is_some_and(|w| self.inherits_from(w, *sym))
                                }
                                Vis::Module => symbol.module == module,
                                Vis::Private => false,
                            }
                    };
                    let has = sig.ctors.iter().any(|c| c.required() == 0 && reachable(c));
                    return (!has).then_some(NoDefault::Struct(*sym));
                }
                if let Some(base) = sig.base {
                    let base = Ty::Named { sym: base, args: sig.base_args.clone() };
                    let base = ty::substitute(&base, &self.param_map(*sym, args));
                    let found = self.missing_default_within(
                        res,
                        &base,
                        symbol.module,
                        Some(*sym),
                        depth + 1,
                    );
                    if found.is_some() {
                        return found;
                    }
                }
                self.field_types(*sym, args, &sig.fields).iter().zip(&sig.fields).find_map(
                    |(ft, f)| {
                        if f.has_default || f.declared_in.is_some() {
                            return None;
                        }
                        self.missing_default_within(res, ft, symbol.module, Some(*sym), depth + 1)
                    },
                )
            }
            _ => None,
        }
    }

    /// A generic type's parameters, by id, mapped to `args`.
    fn param_map(&self, sym: SymbolId, args: &[Ty]) -> HashMap<u32, Ty> {
        self.type_params(sym).iter().zip(args).map(|(p, a)| (p.param.id, a.clone())).collect()
    }

    /// Does anything `sym` inherits from declare a `drop`, or is otherwise move-only in
    /// its own right? The derived type inherits that: C++ runs the base's destructor and
    /// has already deleted its copy operations (spec §6.3, §7.3, 18.32).
    pub fn base_has_drop(&self, sym: SymbolId) -> bool {
        self.with_bases(sym)
            .into_iter()
            .skip(1)
            .filter_map(|b| self.struct_sig(b))
            .any(|s| s.drop.is_some() || s.cpp_owned)
    }

    /// The first `virtual fn` with no body that `sym` has not been given a body for —
    /// which is what makes a type **abstract**: there is nothing to call, so no value of
    /// it can exist (spec §7.3, 18.32).
    ///
    /// The nearest declaration of a name wins, so a derived type that overrides a
    /// body-less `virtual` with a real one is concrete again.
    pub fn abstract_method(&self, sym: SymbolId) -> Option<(SymbolId, String)> {
        let chain = self.with_bases(sym);
        // Nearly every type has none, and the ties check asks at every call.
        let none = |m: &FnSig| m.dispatch != Dispatch::Virtual || m.has_body;
        if chain.iter().all(|s| self.struct_sig(*s).is_none_or(|s| s.methods.values().all(none))) {
            return None;
        }
        let mut seen: Vec<&str> = Vec::new();
        let mut found: Option<(SymbolId, String)> = None;
        for s in &chain {
            let Some(sig) = self.struct_sig(*s) else { continue };
            for key in &sig.method_keys {
                let name = key.split('#').next().unwrap_or(key);
                // A nearer declaration of the same name has already decided this one.
                if seen.contains(&name) {
                    continue;
                }
                seen.push(name);
                let Some(m) = sig.methods.get(key) else { continue };
                if m.dispatch == Dispatch::Virtual && !m.has_body && found.is_none() {
                    found = Some((*s, name.to_owned()));
                }
            }
        }
        found
    }

    pub fn is_generic(&self, id: SymbolId) -> bool {
        match self.sigs.get(&id) {
            Some(ItemSig::Fn(sig)) => sig.is_generic(),
            // A trait is generic in `Self` whether or not it is written with parameters:
            // its body talks about a type it does not choose.
            Some(ItemSig::Trait(_)) => true,
            _ => !self.type_params(id).is_empty(),
        }
    }

    // --- ownership, the type-level half of spec §6 -------------------------
    //
    // Flow analysis asks these constantly and so does codegen, so they live next to the
    // signatures they read rather than being recomputed in each consumer. The
    // flow-sensitive half — *which* value is moved *where* — is `dz_flow`.

    /// Does a value of this type need work when it dies (spec §6.5)?
    ///
    /// True for a type with a `drop`, and for anything holding one, because C++ will
    /// generate the destructor that runs it. `own ^T` on its own does not: the pointer is
    /// released by the `drop` its struct is required to have (DZ0412), not by itself.
    pub fn needs_drop(&self, ty: &Ty) -> bool {
        match ty {
            // Fields are read through the instantiation: `Pair<Owner>` needs a drop because
            // its `T` fields are `Owner`s, which the declaration alone cannot say.
            Ty::Named { sym: id, args } => match self.get(*id) {
                // An imported C++ class's destructor is its drop (T-0352).
                // A base's `drop` runs when its derived value dies (spec §6.5, §7.3), so a
                // derived struct with nothing of its own to drop still needs one: answered from
                // its own fields alone, `Sub : Plain` never ran `Plain`'s drop (T-0569).
                Some(ItemSig::Struct(s)) => {
                    s.drop.is_some()
                        || s.cpp_owned
                        || self.base_has_drop(*id)
                        || self.field_types(*id, args, &s.fields).iter().any(|t| self.needs_drop(t))
                }
                Some(ItemSig::Union { variants, .. }) => variants
                    .iter()
                    .any(|v| self.payload_types(*id, args, v).iter().any(|t| self.needs_drop(t))),
                _ => false,
            },
            // Inside a generic body `T` may be anything, so it is assumed to need dropping.
            // That is the conservative answer, and the one that keeps flow analysis honest
            // about a body checked once for every `T` it will ever be given (spec §8.2).
            Ty::Param(_) | Ty::Assoc(_) => true,
            // A fixed array's elements die with it. A slice is a view and owns nothing.
            Ty::Array { elem, .. } => self.needs_drop(elem),
            Ty::Tuple(parts) => parts.iter().any(|t| self.needs_drop(t)),
            // A `T?` holds a `T`, and drops it. Answered `false`, a `List<String?>` never
            // dropped its strings (T-0293).
            Ty::Optional(inner) => self.needs_drop(inner),
            _ => false,
        }
    }

    /// Spec §6.3. A type is copyable if it declares a `copy`, or if it declares neither
    /// `copy` nor `drop`, has no `own` field, and every field is copyable.
    ///
    /// Everything not named here is copyable: primitives, pointers, references and slices
    /// are all bit-copies, and a `^T` copies the pointer, not the pointee — `own ^T` is
    /// the spelling that says otherwise.
    pub fn copyable(&self, ty: &Ty) -> bool {
        // Asked again from inside `copyable_guarded`, through an `impl Copy`'s bounds, it
        // carries on with that question's stack: see `COPY_STACK`.
        let mut stack = COPY_STACK.with(|s| s.borrow().clone());
        self.copyable_guarded(ty, &mut stack)
    }

    /// Is this plain data, which copies by itself (spec §6.3, D-0106)? A type that is
    /// [`TypeTable::copyable`] with no `impl Clone` anywhere in it: no `drop`, no `own`
    /// field, no `clone` of its own, every field plain. A copy and a move of it are the
    /// same bytes, so a program cannot tell them apart; anything else moves, and is copied
    /// only by `a.clone()`. A type parameter is never plain, whatever its bounds: a generic
    /// body moves a `T`, so it means one thing for every instance (D-0033).
    pub fn plain(&self, ty: &Ty) -> bool {
        self.copyable(ty) && !self.clones_itself(ty, &mut Vec::new())
    }

    /// Whether some bit pattern of `ty`'s size is no value of it: a `bool`, a `char`, an
    /// enum, any pointer or reference, a function, or a struct, array or tuple holding one.
    /// A number never is, nor is a C union, whose members are each checked where they are
    /// read (spec §15.2, T-0380).
    pub fn has_invalid_values(&self, ty: &Ty) -> bool {
        self.invalid_values(ty, &mut Vec::new())
    }

    fn invalid_values(&self, ty: &Ty, stack: &mut Vec<SymbolId>) -> bool {
        match ty {
            Ty::Int(_) | Ty::Float(_) | Ty::IntLit | Ty::FloatLit | Ty::Void | Ty::Error => false,
            Ty::Array { elem, .. } => self.invalid_values(elem, stack),
            Ty::Tuple(parts) => parts.iter().any(|t| self.invalid_values(t, stack)),
            Ty::Named { sym, args } => {
                if stack.contains(sym) {
                    return false;
                }
                stack.push(*sym);
                let answer = match self.get(*sym) {
                    Some(ItemSig::Struct(s)) if s.is_union => false,
                    Some(ItemSig::Struct(s)) => self
                        .field_types(*sym, args, &s.fields)
                        .iter()
                        .any(|t| self.invalid_values(t, stack)),
                    _ => true,
                };
                stack.pop();
                answer
            }
            _ => true,
        }
    }

    /// Whether some part of `ty` is copied by code, an `impl Clone`'s, or may be: a type
    /// parameter.
    fn clones_itself(&self, ty: &Ty, stack: &mut Vec<SymbolId>) -> bool {
        match ty {
            Ty::Param(_) | Ty::Assoc(_) => true,
            Ty::Array { elem: inner, .. } | Ty::Optional(inner) => self.clones_itself(inner, stack),
            Ty::Tuple(parts) => parts.iter().any(|t| self.clones_itself(t, stack)),
            Ty::Named { sym, args } => {
                if stack.contains(sym) {
                    return false;
                }
                stack.push(*sym);
                let answer = match self.get(*sym) {
                    Some(ItemSig::Struct(s)) => {
                        s.copy.is_some()
                            || self
                                .field_types(*sym, args, &s.fields)
                                .iter()
                                .any(|t| self.clones_itself(t, stack))
                    }
                    Some(ItemSig::Union { variants, .. }) => variants.iter().any(|v| {
                        self.payload_types(*sym, args, v)
                            .iter()
                            .any(|t| self.clones_itself(t, stack))
                    }),
                    // A trait is a value only as `Self` in its own default bodies, where it
                    // stands for every implementer: like a type parameter, it may be any
                    // type, so it is never plain (D-0106, T-0241).
                    Some(ItemSig::Trait(_)) => true,
                    _ => false,
                };
                stack.pop();
                answer
            }
            _ => false,
        }
    }

    /// Is this an imported handle — a C struct whose header never defines it (spec §15.2)?
    pub fn is_opaque(&self, ty: &Ty) -> bool {
        matches!(ty, Ty::Named { sym, .. }
            if matches!(self.get(*sym), Some(ItemSig::Struct(s)) if s.opaque))
    }

    /// Is `p` bounded by `Copy`, directly or through a supertrait (spec §8.2)?
    pub fn param_is_copy(&self, p: &ty::Param) -> bool {
        self.abstract_is_copy(&Ty::Param(p.clone()))
    }

    /// Is a type nobody has chosen yet bounded by `Copy` — a parameter by its bounds, a
    /// projection by the ones its trait puts on it (spec §8.2, §8.5)?
    pub fn abstract_is_copy(&self, t: &Ty) -> bool {
        let Some(copy) = self.copy_trait else { return false };
        self.trait_closure(&self.abstract_bounds(t), t).iter().any(|r| r.trait_sym == copy)
    }

    /// The prelude's `Copy` trait, if the prelude declares it.
    pub fn copy_trait(&self) -> Option<SymbolId> {
        self.copy_trait
    }

    fn copyable_guarded(&self, ty: &Ty, stack: &mut Vec<SymbolId>) -> bool {
        match ty {
            // An `own ^T` *value* is one pointer, and reading it is a bit-copy like any
            // other. What `own` makes move-only is the **struct that declares it**, which
            // is the rule immediately below — spec §6.3 is careful to say "`own` on a
            // field". Treating the pointer itself as move-only would make `if handle !=
            // null` inside the type's own `drop` a diagnostic, which is absurd.
            Ty::Array { elem, .. } => self.copyable_guarded(elem, stack),
            // A `T?` holds a `T`, so it copies exactly when that does. It used to fall to the
            // catch-all below, which let `or` take a move-only `T` out of a `&T?`.
            Ty::Optional(inner) => self.copyable_guarded(inner, stack),
            Ty::Tuple(parts) => parts.iter().all(|t| self.copyable_guarded(t, stack)),
            Ty::Named { sym: id, args } => {
                // A struct cannot contain itself by value (`contain.rs`), so a cycle here means the
                // program is already ill-formed; stop rather than recurse forever.
                if stack.contains(id) {
                    return true;
                }
                stack.push(*id);
                let answer = match self.get(*id) {
                    Some(ItemSig::Struct(s)) => {
                        // A handle has no size here, so there is nothing to copy.
                        if s.opaque {
                            false
                        } else if s.copy.is_some() {
                            // An `impl Copy` makes the type copyable wherever it applies:
                            // `impl<T: Copy> Copy for Buffer<T>` covers `Buffer<f32>` and
                            // not `Buffer<File>`, which is move-only (spec §6.1, §8.2).
                            match self.copy_impls.get(id) {
                                Some(&i) => {
                                    let saved = COPY_STACK.with(|s| s.replace(stack.clone()));
                                    let applies = self.impl_applies(&self.impls[i], ty).is_some();
                                    COPY_STACK.with(|s| *s.borrow_mut() = saved);
                                    applies
                                }
                                None => true,
                            }
                        } else if s.drop.is_some() || s.cpp_owned {
                            false
                        } else if self.base_has_drop(*id) {
                            // A base's `drop` is the derived type's too: C++ runs it as
                            // part of `~Derived()`, and it deleted the base's copy
                            // operations, so a `Derived` is move-only whether or not it
                            // declares anything itself (spec §6.3, §7.3, 18.32). Without
                            // this the checker would allow a copy that C++ refuses, which
                            // is a compiler bug by invariant 7.
                            false
                        } else {
                            // "no `own` field, and every field is copyable" (spec §6.3),
                            // read through the instantiation so `Pair<Owner>` is move-only.
                            self.field_types(*id, args, &s.fields).iter().all(|t| {
                                !matches!(t, Ty::OwnPtr { .. }) && self.copyable_guarded(t, stack)
                            })
                        }
                    }
                    // A union is copyable only when every variant is (spec §7.5, 18.52).
                    Some(ItemSig::Union { variants, .. }) => variants.iter().all(|v| {
                        self.payload_types(*id, args, v)
                            .iter()
                            .all(|t| self.copyable_guarded(t, stack))
                    }),
                    _ => true,
                };
                stack.pop();
                answer
            }
            // An unbounded `T` may be *moved* and nothing more (spec §8.2). Treating it as
            // copyable would let `fn dup<T>(a: T) -> (T, T) { return (a, a) }` through, and
            // the instantiation for a move-only type would then duplicate a resource. A
            // `T: Copy` is what says otherwise.
            Ty::Param(p) => self.param_is_copy(p),
            // `T::Item` likewise, by what its trait says of it: `Iterate`'s `Item` may be
            // anything, so it is moved, never copied (spec §8.5).
            Ty::Assoc(_) => self.abstract_is_copy(ty),
            _ => true,
        }
    }

    /// A declaration's field types as seen from one instantiation of it (spec §8.4).
    pub fn field_types(&self, sym: SymbolId, args: &[Ty], fields: &[FieldSig]) -> Vec<Ty> {
        let map: HashMap<u32, Ty> =
            self.type_params(sym).iter().map(|p| p.param.id).zip(args.iter().cloned()).collect();
        fields.iter().map(|f| self.subst(&f.ty, &map)).collect()
    }

    /// What a union variant holds, as types: its fields as the instance `args` sees them,
    /// or the struct a bare variant carries (spec §7.5, 18.45). A carried struct has no
    /// field list of its own on the variant, so reading `fields` alone missed it — and with
    /// it any `drop` it has.
    pub fn payload_types(&self, sym: SymbolId, args: &[Ty], v: &VariantSig) -> Vec<Ty> {
        let mut types = self.field_types(sym, args, &v.fields);
        types.extend(v.carries.map(Ty::plain));
        types
    }

    /// Whether a union needs special members that switch on its tag: some variant has a
    /// payload C++ cannot copy, build or destroy without running code (spec §7.5, 18.52).
    pub fn union_is_trivial(&self, sym: SymbolId, args: &[Ty]) -> bool {
        let Some(ItemSig::Union { variants, .. }) = self.get(sym) else { return true };
        variants.iter().all(|v| {
            let special = v.carries.and_then(|c| self.struct_sig(c)).is_some_and(|s| {
                !s.ctors.is_empty() || s.copy.is_some() || s.base.is_some() || s.polymorphic
            });
            !special && self.payload_types(sym, args, v).iter().all(|t| self.trivially_copyable(t))
        })
    }

    /// Spec §5.5's `is_trivially_copyable`: no `drop`, no `copy`, and every field trivially
    /// copyable — a type `memcpy` may duplicate. Stricter than [`TypeTable::copyable`],
    /// which a user-written `copy` satisfies.
    /// Whether a value of `ty` may be moved by copying its bytes and forgetting the source
    /// (`T::is_relocatable`, spec §14.3, D-0105). A Dazzle move is its fields' moves and a
    /// reset of the source, never code of the program's own, so for every type Dazzle
    /// defines, copying the bytes into raw memory and not dropping the source is the same
    /// move, less the reset nobody reads. Not for an imported C++ class with a destructor,
    /// whose move constructor is C++ code, nor an opaque C handle, nor a type parameter.
    pub fn relocatable(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Named { sym, args } => match self.get(*sym) {
                Some(ItemSig::Struct(s)) => {
                    !s.opaque
                        && !s.cpp_owned
                        && self
                            .field_types(*sym, args, &s.fields)
                            .iter()
                            .all(|t| self.relocatable(t))
                }
                Some(ItemSig::Union { variants, .. }) => variants
                    .iter()
                    .all(|v| self.payload_types(*sym, args, v).iter().all(|t| self.relocatable(t))),
                _ => true,
            },
            Ty::Array { elem, .. } => self.relocatable(elem),
            Ty::Tuple(parts) => parts.iter().all(|t| self.relocatable(t)),
            Ty::Optional(inner) | Ty::Fallible(inner) => self.relocatable(inner),
            Ty::Param(_) | Ty::Assoc(_) => false,
            _ => true,
        }
    }

    pub fn trivially_copyable(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Named { sym, args } => match self.get(*sym) {
                Some(ItemSig::Struct(s)) => {
                    // A C++ class with a virtual function is **never** trivially
                    // copyable — the standard requires none, and it carries a vtable
                    // pointer that a `memcpy` between two objects would corrupt. So a
                    // polymorphic Dazzle struct must answer `false` here, or `Buffer<T>`
                    // would take its `memcpy` path over one (spec §5.5, §7.3, 18.32).
                    !s.opaque
                        && !s.polymorphic
                        && s.drop.is_none()
                        && !s.cpp_owned
                        && s.copy.is_none()
                        && !self.base_has_drop(*sym)
                        && self
                            .field_types(*sym, args, &s.fields)
                            .iter()
                            .all(|t| !matches!(t, Ty::OwnPtr { .. }) && self.trivially_copyable(t))
                }
                Some(ItemSig::Union { variants, .. }) => variants.iter().all(|v| {
                    self.payload_types(*sym, args, v).iter().all(|t| self.trivially_copyable(t))
                }),
                _ => true,
            },
            Ty::Array { elem, .. } => self.trivially_copyable(elem),
            Ty::Tuple(parts) => parts.iter().all(|t| self.trivially_copyable(t)),
            // As its `T` is: answered `true`, a `List<String?>` copied its strings' bytes
            // and two lists freed one (T-0293).
            Ty::Optional(inner) => self.trivially_copyable(inner),
            // Unknown until monomorphization, where the query is answered for real.
            Ty::Param(_) | Ty::Assoc(_) => false,
            _ => true,
        }
    }

    /// Why `ty` is move-only, phrased for the `help:` of a diagnostic. `None` when it is
    /// copyable after all.
    pub fn move_only_because(&self, ty: &Ty) -> Option<String> {
        if self.copyable(ty) {
            return None;
        }
        Some(match ty {
            Ty::Param(_) => {
                "a generic parameter can only be cloned when it is bounded by `Clone` (spec \
                 §8.2)"
                    .to_owned()
            }
            Ty::Assoc(_) => {
                "an associated type of a generic parameter can only be cloned when its trait \
                 bounds it by `Clone` (spec §8.5)"
                    .to_owned()
            }
            Ty::Named { sym: id, .. } => match self.get(*id) {
                Some(ItemSig::Struct(s)) if s.copy.is_some() => {
                    "its `impl Clone` does not apply to these type arguments (spec §8.2)".to_owned()
                }
                Some(ItemSig::Struct(s)) if s.cpp_owned => {
                    "the C++ class it is imported from has a destructor, so copying its \
                     bytes would destroy the same resource twice (spec §15.2)"
                        .to_owned()
                }
                Some(ItemSig::Struct(s)) if s.drop.is_some() => {
                    "it declares a `drop`, so copying it would release the same resource \
                     twice"
                        .to_owned()
                }
                Some(ItemSig::Struct(s)) => {
                    match s.fields.iter().find(|f| matches!(f.ty, Ty::OwnPtr { .. })) {
                        Some(f) => format!(
                            "its field `{}` is `own`, so the struct is responsible for what it points at",
                            f.name
                        ),
                        None => {
                            let field = s
                                .fields
                                .iter()
                                .find(|f| !self.copyable(&f.ty))
                                .map(|f| f.name.clone())
                                .unwrap_or_default();
                            format!("its field `{field}` is move-only")
                        }
                    }
                }
                _ => "it owns a resource".to_owned(),
            },
            _ => "it owns a resource".to_owned(),
        })
    }
}

pub struct CheckResult {
    pub table: TypeTable,
    /// Every checked body, resolved and typed (spec §17.1). Flow analysis (M5) and
    /// codegen consume this rather than the AST.
    pub hir: Hir,
    pub diagnostics: Diagnostics,
}

/// Check every module in the workspace.
///
/// `map` is here so a diagnostic can carry the **edit** that resolves it and not only a
/// sentence describing one (spec §17.4): the missing arms of a `switch` go in at a
/// particular offset, indented to match the code around them, and only the source text
/// says where that is. Nothing else in checking reads it.
pub fn check(
    ws: &Workspace,
    res: &Resolution,
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    map: &SourceMap,
) -> CheckResult {
    check_from(ws, res, files, map, None)
}

/// The checker's state once the modules below some layer end are checked, and nothing else
/// yet: the standard library and its headers, then a project's imported headers, then every
/// module but its root ([`Workspace::layer_ends`], T-0023).
///
/// A layer sees nothing past itself, and `dz_project` numbers its modules, files and so its
/// symbols first, so this state is the same in every analysis where what the layer holds is
/// the same. Kept, it stands in for checking those modules again: the standard library for
/// every project it is loaded into, a project's headers and dependencies while only its
/// root is edited (spec §17.2).
#[derive(Clone)]
pub struct Layer {
    table: TypeTable,
    hir: Hir,
    diags: Diagnostics,
    next_param: u32,
    consts: HashMap<SymbolId, (ConstDecl, ModuleId, FileId)>,
    impl_params: HashMap<ImplKey, Vec<ParamDef>>,
    impl_at: HashMap<ImplKey, usize>,
    /// The `T?`s the layer's modules wrote, checked once every `impl` is known.
    written_optionals: Vec<(FileId, Span, Ty)>,
    /// How many modules are below it.
    end: u32,
    /// How many symbols the layer's resolution had: the cheap check that a layer is being
    /// reused against the resolution it was made from.
    symbols: usize,
}

/// The first layer's name before there were others.
pub type PreludeLayer = Layer;

impl Layer {
    /// How many modules are below it.
    pub fn end(&self) -> u32 {
        self.end
    }

    /// Whether it can stand for its modules in `ws`: it ends where one of `ws`'s layers
    /// does, and its resolution numbered as many symbols below it as `res` does.
    fn fits(&self, ws: &Workspace, res: &Resolution) -> bool {
        ws.layer_ends().contains(&self.end) && self.symbols == symbols_below(res, self.end)
    }
}

/// Check the prelude's layer alone, for [`check_from`] to start from.
pub fn check_prelude(
    ws: &Workspace,
    res: &Resolution,
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    map: &SourceMap,
) -> Layer {
    let mut cx = Ctx::new(ws, res, map);
    let end = ws.layer_ends().first().copied().unwrap_or(ws.len() as u32);
    cx.check_layer(files, 0..end);
    cx.snapshot(end)
}

/// [`check`], starting from a layer already checked when `start` is given.
///
/// The caller vouches that `start` was made from the same modules below its end: the same
/// text, `#if` flags and imported headers. Every other input is the workspace's own and
/// cannot reach into the layer. A layer that does not fit the workspace is not used.
pub fn check_from(
    ws: &Workspace,
    res: &Resolution,
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    map: &SourceMap,
    start: Option<&Layer>,
) -> CheckResult {
    check_layered(ws, res, files, map, start.cloned(), None, None)
}

/// What a check asks before it copies out a layer it has made, and is then handed it: the
/// layer's end, whether it is wanted, and the layer. Copying one costs about what checking
/// the standard library does, so a layer the caller would only throw away is not made.
pub type Keep<'a> = (&'a dyn Fn(u32) -> bool, &'a mut dyn FnMut(Layer));

/// [`check_from`], handing each layer this check makes past `start` that `keep` wants to it,
/// for the next check of a program sharing it to start from.
pub fn check_keeping(
    ws: &Workspace,
    res: &Resolution,
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    map: &SourceMap,
    start: Option<&Layer>,
    keep: Keep<'_>,
) -> CheckResult {
    check_layered(ws, res, files, map, start.cloned(), Some(keep), None)
}

/// [`check_from`], handing over a layer nothing else will use, so it is not copied: about
/// 5 ms of a small program's build, where the layer is made and used once (T-0025).
pub fn check_with(
    ws: &Workspace,
    res: &Resolution,
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    map: &SourceMap,
    start: Layer,
) -> CheckResult {
    check_layered(ws, res, files, map, Some(start), None, None)
}

/// [`check_from`], putting back each function body whose text and the program's interface
/// are what they were when `reuse` kept it, rather than checking it again, and leaving in
/// `reuse` what this check made (T-0023, [`reuse`]). `salt` is whatever else decides what
/// the program's text means: the `#if` flags, the headers imported. Each layer this check
/// makes, past `start`, is handed to `keep`. For the editor, which checks the same program
/// on every pause in typing.
#[allow(clippy::too_many_arguments)]
pub fn check_from_reusing(
    ws: &Workspace,
    res: &Resolution,
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    map: &SourceMap,
    start: Option<&Layer>,
    keep: Keep<'_>,
    reuse: &mut reuse::BodyReuse,
    salt: u64,
) -> CheckResult {
    let session = reuse.begin(reuse::interface(files, map, salt));
    let mut session = Some(session);
    let result = check_layered(ws, res, files, map, start.cloned(), Some(keep), Some(&mut session));
    if let Some(s) = session {
        reuse.end(s);
    }
    result
}

/// Check in the workspace's layers, one after another, from `start` when it fits: each
/// layer's four passes over its own modules before the next layer's begin. Every check
/// makes the same layers whether or not it starts from one kept, so what a kept layer
/// stands for is exactly what checking its modules would make here.
fn check_layered(
    ws: &Workspace,
    res: &Resolution,
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    map: &SourceMap,
    start: Option<Layer>,
    mut keep: Option<Keep<'_>>,
    reuse: Option<&mut Option<reuse::Session>>,
) -> CheckResult {
    let mut cx = Ctx::new(ws, res, map);
    let mut at = 0;
    if let Some(layer) = start.filter(|l| l.fits(ws, res)) {
        at = layer.end;
        cx.restore(layer);
    }
    // Every body this check makes goes through the kept ones; a kept layer's bodies are
    // in the layer already.
    let mut reuse = reuse;
    if let Some(r) = &mut reuse {
        cx.reuse = r.take();
    }
    let n = ws.len() as u32;
    for end in ws.layer_ends().iter().copied().chain([n]) {
        if end <= at {
            continue;
        }
        cx.check_layer(files, at..end);
        at = end;
        if end < n {
            if let Some((wanted, keep)) = keep.as_mut() {
                if wanted(end) {
                    keep(cx.snapshot(end));
                }
            }
        }
    }
    if let Some(r) = reuse {
        *r = cx.reuse.take();
    }
    cx.refuse_optional_nullables();
    cx.diags.sort_by_position();
    cx.table.elements.freeze();
    cx.table.kept.freeze();
    CheckResult { table: cx.table, hir: cx.hir, diagnostics: cx.diags }
}

/// How many symbols are in the modules below `end`, which resolution numbers first.
fn symbols_below(res: &Resolution, end: u32) -> usize {
    res.symbols.iter().take_while(|s| s.module.0 < end).count()
}

impl<'a> Ctx<'a> {
    fn new(ws: &'a Workspace, res: &'a Resolution, map: &'a SourceMap) -> Ctx<'a> {
        let mut cx = Ctx {
            ws,
            res,
            map,
            diags: Diagnostics::new(),
            table: TypeTable {
                tests: Vec::new(),
                benches: Vec::new(),
                exports: Vec::new(),
                sigs: Default::default(),
                elements: Default::default(),
                kept: Default::default(),
                foreign_ints: HashMap::new(),
                printf_fns: HashSet::new(),
                type_params: HashMap::new(),
                param_bounds: HashMap::new(),
                assoc_params: HashMap::new(),
                assoc_decls: HashMap::new(),
                declared_traits: HashMap::new(),
                copy_trait: None,
                drop_trait: None,
                send_trait: None,
                share_trait: None,
                reference_trait: None,
                synchronises_trait: None,
                handles: Vec::new(),
                std_module: None,
                thread_locals: HashSet::new(),
                not_inherited: HashSet::new(),
                impls: Vec::new(),
                impls_by_head: HashMap::new(),
                drop_impls: HashMap::new(),
                copy_impls: HashMap::new(),
                prelude_names: HashMap::new(),
                std_structs: std::collections::HashSet::new(),
                view_structs: std::collections::HashSet::new(),
            },
            hir: Hir::default(),
            module: ModuleId(0),
            file: FileId(0),
            param_scopes: Vec::new(),
            next_param: 0,
            consts: HashMap::new(),
            impl_params: HashMap::new(),
            impl_at: HashMap::new(),
            written_optionals: Vec::new(),
            reuse: None,
        };
        cx.table.copy_trait = cx.prelude_trait("Clone");
        cx.table.drop_trait = cx.prelude_trait("Drop");
        cx.table.send_trait = cx.prelude_trait("Send");
        cx.table.share_trait = cx.prelude_trait("Share");
        cx.table.reference_trait = cx.prelude_trait("Reference");
        cx.table.synchronises_trait = cx.prelude_trait("Synchronises");
        cx.table.std_module = Some(cx.res.prelude);
        cx.table.handles =
            ["Rc", "Weak"].iter().filter_map(|n| cx.res.lookup(cx.res.prelude, n)).collect();
        // The standard library's traits, `Float` and `Integer` among them, by name (spec §14.4).
        for (i, s) in res.symbols.iter().enumerate() {
            if s.module == res.prelude && s.kind == SymbolKind::Trait {
                cx.table.prelude_names.insert(SymbolId(i as u32), s.name.clone());
            }
            if s.module == res.prelude && s.kind == SymbolKind::Struct {
                cx.table.std_structs.insert(SymbolId(i as u32));
            }
        }
        cx
    }

    /// A written `T?` whose `T` is `Nullable` (spec §5.6, D-0127): the type is already the one that
    /// may hold nothing, which is what lets `if let` and `or` use it as it is. A generic's
    /// own `T?` given such a type is not written, and stays an optional like every other
    /// instance's.
    fn refuse_optional_nullables(&mut self) {
        let written = std::mem::take(&mut self.written_optionals);
        let nullable = self.prelude_trait("Nullable");
        let bound =
            nullable.map(|n| TraitRef { trait_sym: n, args: Vec::new(), span: Span::DUMMY });
        // A signature's types are lowered more than once: one mistake, one diagnostic.
        let mut seen = HashSet::new();
        for (file, span, inner) in written {
            if !seen.insert((file, span.start, span.end)) {
                continue;
            }
            // `(^T)?`: a pointer may already be null, so it is not a type (spec §5.6, D-0138
            // point 5), the same rule as a `Nullable` type's, for C's empty case (T-0574).
            if matches!(inner, Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
                let shown = self.name_of(&inner);
                self.diags.push(
                    Diagnostic::error(
                        codes::OPTIONAL_NULLABLE,
                        format!("`{shown}` may already be null, so it has no optional"),
                    )
                    .at(file, span, format!("write `{shown}`"))
                    .with_help(
                        "a pointer already says it may be absent: write it without `?`, and \
                         test it with `== null` or `or`; a safe reference or nothing is `(&T)?` \
                         (spec 5.6)",
                    ),
                );
                continue;
            }
            if !bound.as_ref().is_some_and(|b| self.table.implements(&inner, b)) {
                continue;
            }
            let shown = self.name_of(&inner);
            self.diags.push(
                Diagnostic::error(
                    codes::OPTIONAL_NULLABLE,
                    format!("`{shown}` is `Nullable`, so it has no optional"),
                )
                .at(file, span, format!("write `{shown}`"))
                .with_help(
                    "a `Nullable` type already says it may hold nothing: write it without `?`, \
                     and test it with `== null`, `if let` or `or` (spec 5.6)",
                ),
            );
        }
    }

    /// Check one layer of the workspace: the prelude's when `prelude` is true, which needs
    /// nothing from outside it, and otherwise everything else, which needs it done first.
    /// Each pass below runs over a whole layer before the next starts.
    /// The state the modules below `end` left, to stand for checking them again.
    fn snapshot(&self, end: u32) -> Layer {
        Layer {
            table: self.table.clone(),
            hir: self.hir.clone(),
            diags: self.diags.clone(),
            next_param: self.next_param,
            consts: self.consts.clone(),
            impl_params: self.impl_params.clone(),
            impl_at: self.impl_at.clone(),
            written_optionals: self.written_optionals.clone(),
            end,
            symbols: symbols_below(self.res, end),
        }
    }

    /// Start from `layer`, as if its modules had just been checked here.
    fn restore(&mut self, layer: Layer) {
        self.table = layer.table;
        self.hir = layer.hir;
        self.diags = layer.diags;
        self.next_param = layer.next_param;
        self.consts = layer.consts;
        self.impl_params = layer.impl_params;
        self.impl_at = layer.impl_at;
        self.written_optionals = layer.written_optionals;
    }

    /// Check the modules numbered in `layer`, every pass over all of them before the next.
    fn check_layer(
        &mut self,
        files: &HashMap<ModuleId, Vec<ParsedFile>>,
        layer: std::ops::Range<u32>,
    ) {
        let ws = self.ws;
        let in_layer = |m: ModuleId| layer.contains(&m.0);

        // Imported headers first: their signatures come from libclang, and a Dazzle signature
        // may name one of their types (spec §15.2).
        self.collect_foreign(&in_layer);

        // Four passes, in strict dependency order. Each exists because the one before it
        // supplies something the next cannot do without, whatever order declarations appear in
        // — which is the point, since order never matters inside a module (spec §3.2).
        //
        //   0. Generic parameters and associated types: what names *are* types.
        //   1. Bounds and trait lists: `Mul<f32>` needs `Mul`'s parameter list to check its
        //      argument count, and the trait may be declared after the struct using it.
        //   2. Signatures: a field of type `Buffer<f32>` needs both of the above.
        //   3. Bodies.
        let run = |cx: &mut Ctx, f: &dyn Fn(&mut Ctx, &Item)| {
            for module in ws.modules().filter(|m| in_layer(m.id)) {
                cx.module = module.id;
                if let Some(module_files) = files.get(&module.id) {
                    for pf in module_files {
                        cx.file = pf.file;
                        for item in &pf.ast.items {
                            f(cx, item);
                        }
                    }
                }
            }
        };
        let impls_before = self.table.impls.len();
        run(self, &|cx, it| cx.collect_type_params(it));
        run(self, &|cx, it| cx.collect_trait_refs(it));
        run(self, &|cx, it| cx.collect_item(it));
        // `: Base` needs every struct's signature to exist before any base can be resolved,
        // and then the bases flattened parent-first — so it is its own pass, after 2 and
        // before any body is checked (spec §7.3, 18.32).
        run(self, &|cx, it| cx.collect_base(it));
        self.flatten_bases(&in_layer);
        // Every field is known, and nothing has yet asked what a type holds.
        let types = self.table.sigs.iter().filter(|(sym, sig)| {
            matches!(sig, ItemSig::Struct(_) | ItemSig::Union { .. })
                && in_layer(self.res.symbol(**sym).module)
        });
        let types = types.map(|(sym, _)| *sym).collect();
        self.check_containment(types);
        // `impl Drop` and `impl Copy` fill in their struct's special members, which every
        // later question about ownership reads — so after every signature exists, and before
        // any body is checked (spec §6.1).
        self.attach_special_impls(impls_before);
        self.check_allocator_impls(impls_before);
        // What an exported struct holds is in its header (spec §15.5), so every field is
        // known by now.
        run(self, &|cx, it| cx.check_export(it));
        let made = self.hir.len();
        run(self, &check::item);
        self.check_value_cycles(made);
    }
}

/// What the recipes of every import that declares the C++ class `cpp` say of it, `f`'s
/// first (spec §15.1, §15.2): one class, one Dazzle type whichever imports read it, described
/// once by the import its symbol is (`unify_foreign_types`), with every recipe's word on its
/// members (T-0747).
fn shared_trust(
    ws: &dz_project::Workspace,
    this: ModuleId,
    f: &dz_project::Foreign,
    cpp: &str,
) -> dz_project::Trust {
    use dz_project::cppimport::DeclKind;
    let mut trust = f.trust.clone();
    for module in ws.modules().filter(|m| m.id != this) {
        let Some(other) = &module.foreign else { continue };
        let declares = other
            .header
            .decls
            .iter()
            .any(|d| d.cpp == cpp && matches!(d.kind, DeclKind::Struct { .. }));
        if declares {
            trust.merge(other.trust.clone());
        }
    }
    trust
}

impl Ctx<'_> {
    /// Signatures for every imported header's declarations (spec §15.2).
    ///
    /// A C struct's fields all have a default, zero, as `{}` gives them in C++ — so a
    /// literal names only the fields it sets. An unscoped enumerator or an integer macro is
    /// an untyped integer, as a literal is, since C code passes them where an `int` or an
    /// `unsigned` is wanted; a float macro written with `f` is an `f32`. Calling a C
    /// function is safe code: what it does with a pointer is the header's promise, and
    /// §15.1 calls raylib without `unsafe`.
    fn collect_foreign(&mut self, in_layer: &dyn Fn(ModuleId) -> bool) {
        use dz_project::cppimport::{ConstValue, DeclKind};
        let ws = self.ws;
        for module in ws.modules().filter(|m| in_layer(m.id)) {
            let Some(f) = &module.foreign else { continue };
            for (index, d) in f.header.decls.iter().enumerate() {
                let Some(sym) = self.res.foreign_decl.get(&(module.id, index)).copied() else {
                    continue;
                };
                // A type another import also declares is that import's to describe, when
                // its symbol is the one both use (spec §15.2).
                if self.res.symbol(sym).module != module.id {
                    continue;
                }
                let span =
                    |l: dz_project::cppimport::Loc| Span::new(l.start as usize, l.end as usize);
                let foreign = match &d.kind {
                    DeclKind::Fn { params, .. } => foreign_unsafe(
                        &f.trust,
                        &d.qualified(),
                        f.header.takes_pointer(params),
                        params,
                    ),
                    _ => None,
                };
                let text = match &d.kind {
                    DeclKind::Fn { params, .. } => {
                        text_unsafe(&f.trust, &d.qualified(), params, foreign.is_some())
                    }
                    _ => None,
                };
                if let DeclKind::Fn { printf: true, .. } = &d.kind {
                    self.table.printf_fns.insert(sym);
                }
                let sig = match &d.kind {
                    DeclKind::Fn { params, ret, ret_cast, .. } => ItemSig::Fn(FnSig {
                        tie_keys: Vec::new(),
                        ret_cast: *ret_cast,
                        // A C++ class's own `virtual` is its business: Dazzle calls it
                        // through C++'s dispatch and never declares one (spec §15.2).
                        dispatch: Dispatch::Static,
                        variadic: None,
                        params: self.foreign_params(module.id, &f.trust, &d.qualified(), params),
                        // Text the recipe says lives as long as the program, measured once
                        // where it is returned (spec §15.1, T-0421).
                        ret: if f.trust.static_text.contains(&d.qualified())
                            && dz_project::text_pointer(ret)
                        {
                            Ty::ConstStr
                        } else {
                            self.foreign_ty(module.id, ret)
                        },
                        fallible: false,
                        takes_self: None,
                        is_mut: false,
                        is_unsafe: foreign.is_some(),
                        foreign_unsafe: foreign,
                        text_unsafe: text,
                        owns_result: f.trust.owns.contains(&d.qualified()),
                        statics: Vec::new(),
                        vis: Vis::Public,
                        span: span(d.loc),
                        generics: Vec::new(),
                        has_body: true,
                        ret_ties: Vec::new(),
                        kills: Vec::new(),
                        kills_span: None,
                        kills_unknown: true,
                        main_thread: !f.trust.thread_safe.covers(&d.qualified()),
                        main_thread_span: None,
                        no_heap: None,
                        entry_point: false,
                        sends: Vec::new(),
                        sends_span: None,
                        lends: Vec::new(),
                        lends_span: None,
                        ret_span: None,
                        ret_home: Vec::new(),
                        ret_in_span: None,
                    }),
                    DeclKind::Struct {
                        fields,
                        opaque,
                        is_union,
                        methods,
                        move_only,
                        consts,
                        bases,
                        type_params,
                    } => {
                        // A handle for a standard library template's instances,
                        // `lib::std::vector<i32>`, takes their arguments (D-0150).
                        if *type_params > 0 {
                            let defs: Vec<ParamDef> = (0..*type_params)
                                .map(|i| {
                                    let id = self.next_param;
                                    self.next_param += 1;
                                    ParamDef {
                                        param: ty::Param {
                                            name: Rc::from(format!("T{i}").as_str()),
                                            id,
                                            view: false,
                                            pack: false,
                                            reference: false,
                                            bounds: None,
                                        },
                                        bounds: Vec::new(),
                                        default: None,
                                        span: span(d.loc),
                                    }
                                })
                                .collect();
                            self.table.type_params.insert(sym, defs);
                        }
                        let mut sig = StructSig {
                            fields: fields
                                .iter()
                                .map(|x| FieldSig {
                                    name: x.name.clone(),
                                    ty: {
                                        let ty = self.foreign_ty(module.id, &x.ty);
                                        let at = format!("{}.{}", d.qualified(), x.name);
                                        if f.trust.same_thread.contains(&at) {
                                            same_thread_fn(ty)
                                        } else {
                                            ty
                                        }
                                    },
                                    vis: Vis::Public,
                                    has_default: true,
                                    span: span(x.loc),
                                    decl: span(x.loc),
                                    foreign: true,
                                    bitfield: x.bitfield,
                                    bit_width: x.width,
                                    read_only: x.read_only,
                                    declared_in: None,
                                    tie: None,
                                    c_cast: x.c_cast.clone(),
                                    c_name: x.c_name.clone(),
                                })
                                .collect(),
                            opaque: *opaque,
                            is_union: *is_union,
                            // C bytes copy, so a class whose copy constructor is code is
                            // moved, not copied, through C (T-0352).
                            cpp_owned: match f.header.layouts.get(&d.cpp) {
                                Some(l) if f.header.cpp => l.destructs || l.boxed,
                                _ => *move_only,
                            },
                            ctor_only: f.header.cpp
                                && f.header.layouts.get(&d.cpp).is_some_and(|l| l.ctor_only),
                            packed: f.header.cpp
                                && f.header.layouts.get(&d.cpp).is_some_and(|l| l.packed),
                            ..StructSig::default()
                        };
                        sig.foreign_bases = bases
                            .iter()
                            .filter_map(|b| {
                                match self.foreign_ty(
                                    module.id,
                                    &dz_project::cppimport::CType::Named(b.clone()),
                                ) {
                                    Ty::Named { sym, .. } => Some(sym),
                                    _ => None,
                                }
                            })
                            .collect();
                        // A class two imports declare is described once, by the one its
                        // symbol is, and each recipe's word on its methods holds: imgui's
                        // `thread_safe` constructor stays so where a backend's import also
                        // reads `imgui.h` (T-0747).
                        let trust = shared_trust(ws, module.id, f, &d.cpp);
                        self.foreign_methods(
                            module.id,
                            f,
                            &trust,
                            &d.qualified(),
                            methods,
                            &mut sig,
                        );
                        self.foreign_operators(module.id, f, &trust, sym, &d.qualified(), methods);
                        sig.consts = consts
                            .iter()
                            .map(|c| AssocConst {
                                name: c.name.clone(),
                                ty: self.foreign_ty(module.id, &c.ty),
                                vis: Vis::Public,
                                span: span(c.loc),
                                foreign: c.value.c_literal(),
                            })
                            .collect();
                        // A C++ class C++ does not make by zeroing it is made at its default
                        // by its default constructor, so one with none has no default: an
                        // abstract class, or one with a member that cannot be made with no
                        // arguments (T-0368).
                        let unmade = f.header.cpp
                            && f.header
                                .layouts
                                .get(&d.cpp)
                                .is_some_and(|l| (l.constructs || l.boxed) && !l.default_ctor);
                        sig.no_default = unmade
                            || !sig.ctors.is_empty() && sig.ctors.iter().all(|c| c.required() > 0);
                        ItemSig::Struct(sig)
                    }
                    DeclKind::Enum { backing, variants, .. } => ItemSig::Enum {
                        backing: foreign_int(*backing),
                        variants: variants
                            .iter()
                            .map(|v| VariantSig {
                                name: v.name.clone(),
                                fields: Vec::new(),
                                span: span(v.loc),
                                carries: None,
                            })
                            .collect(),
                        values: variants.iter().map(|v| Some(v.value)).collect(),
                        foreign: true,
                        flags: false,
                    },
                    // A variable keeps the type it is declared with, as a Dazzle `const`
                    // does (T-0359).
                    DeclKind::Const { ty: Some(t), .. } => {
                        ItemSig::Const(loader_fn(self.foreign_ty(module.id, t)))
                    }
                    DeclKind::Const { value, .. } => ItemSig::Const(match value {
                        ConstValue::Int(v) => {
                            self.table.foreign_ints.insert(sym, *v);
                            Ty::IntLit
                        }
                        ConstValue::Float { single: true, .. } => Ty::Float(FloatTy::F32),
                        ConstValue::Float { .. } => Ty::FloatLit,
                        // A macro whose expansion is not a number but has a type of its
                        // own: raylib's `RAYWHITE` is a `Color` (spec §15.2).
                        ConstValue::Typed(t) => loader_fn(self.foreign_ty(module.id, t)),
                    }),
                    // A global variable: a static C++ owns, touched on the main thread (T-0364).
                    DeclKind::Static { ty } => {
                        ItemSig::Static(loader_fn(self.foreign_ty(module.id, ty)))
                    }
                    // The alias's name already leads to its target's symbol.
                    DeclKind::Alias { .. } => continue,
                    DeclKind::FnType { ty } => ItemSig::TypeAlias(self.foreign_ty(module.id, ty)),
                };
                self.table.sigs.insert(sym, sig);
            }
        }
    }

    /// A C++ class's member functions as Dazzle methods and constructors (spec §15.2).
    ///
    /// They land in exactly the places a Dazzle `impl` block fills, so overload resolution,
    /// visibility and receiver-mutability all work on them without a second mechanism —
    /// C++ overloading by argument types is what §18.27's method keys already express.
    fn foreign_methods(
        &mut self,
        module: ModuleId,
        foreign: &dz_project::Foreign,
        trust: &dz_project::Trust,
        owner: &str,
        methods: &[dz_project::cppimport::Method],
        sig: &mut StructSig,
    ) {
        // An operator is no method a program names: its class implements a trait for it
        // (`foreign_operators`).
        for m in methods.iter().filter(|m| m.op.is_none()) {
            let f = self.foreign_method_sig(module, foreign, trust, owner, m);
            if m.is_ctor {
                sig.ctors.push(f);
                continue;
            }
            // A second method of the same name is an overload, keyed the way §18.27 keys
            // one, and resolved at the call site by its argument types (spec §15.3).
            let existing = sig.overloads.entry(m.name.clone()).or_default();
            let key = match existing.len() {
                0 => m.name.clone(),
                n => format!("{}#{n}", m.name),
            };
            existing.push(key.clone());
            sig.method_keys.push(key.clone());
            sig.methods.insert(key, f);
        }
    }

    /// An imported free function's parameters as Dazzle's (spec §15.2), with what its
    /// recipe says of them (spec §15.1, T-0378): the pointer `frees` names is freed by the
    /// call, and a pointer `spans` pairs with a length is a slice, the length left out.
    fn foreign_params(
        &mut self,
        module: ModuleId,
        trust: &dz_project::Trust,
        name: &str,
        params: &[dz_project::cppimport::Param],
    ) -> Vec<ParamSig> {
        let freed = trust.frees.iter().find(|(f, _)| f == name).map(|(_, at)| *at);
        let spans: Vec<(usize, usize)> =
            trust.spans.iter().filter(|(f, ..)| f == name).map(|(_, p, n)| (*p, *n)).collect();
        let mut out = Vec::new();
        for (i, p) in params.iter().enumerate() {
            if spans.iter().any(|(_, n)| *n == i) {
                continue;
            }
            let mut ty = self.foreign_ty(module, &p.ty);
            let span_len = spans.iter().find(|(at, _)| *at == i).map(|(_, n)| {
                // `int *out` with its count is `[]mut i32`, `const int *` a `[]i32`.
                if let Ty::Ptr { mutable, inner } = &ty {
                    ty = Ty::Slice { mutable: *mutable, elem: inner.clone() };
                }
                (*n, self.foreign_ty(module, &params[*n].ty))
            });
            if trust.same_thread.iter().any(|f| f == name) {
                ty = same_thread_fn(ty);
            }
            out.push(ParamSig {
                name: p.name.clone(),
                ty,
                has_default: p.has_default,
                caller_default: None,
                c_cast: p.c_cast.clone(),
                tie: None,
                into: None,
                ty_span: None,
                nonnull: p.nonnull && span_len.is_none(),
                frees: freed == Some(i),
                span_len,
            });
        }
        out
    }

    /// One C++ member function's signature as a Dazzle method's (spec §15.2).
    fn foreign_method_sig(
        &mut self,
        module: ModuleId,
        foreign: &dz_project::Foreign,
        trust: &dz_project::Trust,
        owner: &str,
        m: &dz_project::cppimport::Method,
    ) -> FnSig {
        use dz_project::cppimport::Receiver;
        {
            let span = Span::new(m.loc.start as usize, m.loc.end as usize);
            // A receiver is a pointer to the object, which C++ may keep as it may keep any
            // pointer it is given; a constructor's is the object being made.
            let receives = m.receiver.is_some() || m.is_ctor;
            let unsafe_why = foreign_unsafe(
                trust,
                &format!("{owner}::{}", m.name),
                receives || foreign.header.takes_pointer(&m.params),
                &m.params,
            );
            FnSig {
                tie_keys: Vec::new(),
                dispatch: Dispatch::Static,
                variadic: None,
                params: m
                    .params
                    .iter()
                    .map(|p| ParamSig {
                        name: p.name.clone(),
                        ty: {
                            let ty = self.foreign_ty(module, &p.ty);
                            let at = format!("{owner}::{}", m.name);
                            if trust.same_thread.contains(&at) {
                                same_thread_fn(ty)
                            } else {
                                ty
                            }
                        },
                        has_default: p.has_default,
                        caller_default: None,
                        c_cast: p.c_cast.clone(),
                        tie: None,
                        into: None,
                        ty_span: None,
                        nonnull: p.nonnull,
                        frees: false,
                        span_len: None,
                    })
                    .collect(),
                ret: self.foreign_ty(module, &m.ret),
                ret_cast: m.ret_cast,
                fallible: false,
                takes_self: m.receiver.map(|r| matches!(r, Receiver::Ref | Receiver::MutRef)),
                is_mut: matches!(m.receiver, Some(Receiver::MutRef)),
                is_unsafe: unsafe_why.is_some(),
                text_unsafe: text_unsafe(
                    trust,
                    &format!("{owner}::{}", m.name),
                    &m.params,
                    unsafe_why.is_some(),
                ),
                foreign_unsafe: unsafe_why,
                owns_result: trust.owns.contains(&format!("{owner}::{}", m.name)),
                statics: Vec::new(),
                vis: Vis::Public,
                span,
                generics: Vec::new(),
                has_body: true,
                ret_ties: Vec::new(),
                kills: Vec::new(),
                kills_span: None,
                kills_unknown: true,
                main_thread: !trust.thread_safe.covers(&format!("{owner}::{}", m.name)),
                main_thread_span: None,
                no_heap: None,
                entry_point: false,
                sends: Vec::new(),
                sends_span: None,
                lends: Vec::new(),
                lends_span: None,
                ret_span: None,
                ret_home: Vec::new(),
                ret_in_span: None,
            }
        }
    }

    /// A C++ class's operators as implementations of the operator traits (spec §11.2,
    /// §15.2, T-0358): `operator+` is `impl Add<Rhs> for Vec2`, whose `add` calls it through
    /// its wrapper. Each records the operator's index among the class's methods, which is
    /// how lowering finds that wrapper, since the implementation has no body.
    fn foreign_operators(
        &mut self,
        module: ModuleId,
        foreign: &dz_project::Foreign,
        trust: &dz_project::Trust,
        sym: SymbolId,
        owner: &str,
        methods: &[dz_project::cppimport::Method],
    ) {
        use dz_project::cppimport::Operator;
        let self_ty = Ty::plain(sym);
        for (k, m) in methods.iter().enumerate() {
            let Some(op) = m.op else { continue };
            let (trait_name, method) = op.trait_method();
            let Some(trait_sym) = self.prelude_trait(trait_name) else { continue };
            let mut f = self.foreign_method_sig(module, foreign, trust, owner, m);
            let span = f.span;
            // The receiver is the trait's: `&mut self` for what changes the object.
            f.is_mut = matches!(
                op,
                Operator::AddAssign
                    | Operator::SubAssign
                    | Operator::MulAssign
                    | Operator::DivAssign
                    | Operator::RemAssign
                    | Operator::IndexMut
            );
            f.takes_self = Some(true);
            // What it may end is what its trait says, as for any implementation (spec §6.7,
            // §11.2): the compound assignments declare `kills self`. A C++ method of no
            // trait may end anything. So may a non-`const` `operator[]`, unlike a Dazzle
            // `IndexMut`: C++'s may grow the object, as `std::map`'s inserts, and a view into
            // it dies at every `g[i]` (T-0374). A `const` one changes nothing.
            let non_const = matches!(m.receiver, Some(dz_project::cppimport::Receiver::MutRef));
            f.kills_unknown = f.is_mut && (op != Operator::IndexMut || non_const);
            let operand = || f.params.first().map(|p| p.ty.peeled().clone());
            let (args, output) = match op {
                Operator::Eq => (Vec::new(), None),
                Operator::Cmp => {
                    let Some(ordering) = self.prelude_enum("Ordering") else { continue };
                    f.ret = Ty::plain(ordering);
                    (Vec::new(), None)
                }
                Operator::Neg => (Vec::new(), Some(f.ret.clone())),
                Operator::Index | Operator::IndexMut => {
                    let Some(i) = f.params.first().map(|p| p.ty.clone()) else { continue };
                    (vec![i], Some(f.ret.peeled().clone()))
                }
                Operator::AddAssign
                | Operator::SubAssign
                | Operator::MulAssign
                | Operator::DivAssign
                | Operator::RemAssign => {
                    let Some(rhs) = operand() else { continue };
                    (vec![rhs], None)
                }
                _ => {
                    let Some(rhs) = operand() else { continue };
                    (vec![rhs], Some(f.ret.clone()))
                }
            };
            let assoc_types = output
                .map(|ty| AssocType {
                    name: "Output".into(),
                    ty: Some(ty),
                    bounds: Vec::new(),
                    span,
                    is_view: false,
                })
                .into_iter()
                .collect();
            let file = foreign.files.get(m.loc.file as usize).copied().unwrap_or(self.file);
            let imp = ImplSig {
                trait_ref: TraitRef { trait_sym, args, span },
                self_ty: self_ty.clone(),
                generics: Vec::new(),
                methods: HashMap::from([(method.to_owned(), f)]),
                method_order: vec![method.to_owned()],
                assoc_types,
                module,
                file,
                span,
                block_span: span,
                foreign: Some(k),
            };
            let idx = self.table.impls.len();
            self.table.impls_by_head.entry(impls::impl_head(&imp.self_ty)).or_default().push(idx);
            self.table.impls.push(imp);
        }
    }

    /// A C type as Dazzle names it (spec §15.2).
    fn foreign_ty(&self, module: ModuleId, t: &dz_project::cppimport::CType) -> Ty {
        use dz_project::cppimport::CType;
        match t {
            CType::Void => Ty::Void,
            CType::Bool => Ty::Bool,
            CType::Int(i) => Ty::Int(foreign_int(*i)),
            CType::Size { signed: true } => Ty::Int(IntTy::Isize),
            CType::Size { signed: false } => Ty::Int(IntTy::Usize),
            CType::Float { bits: 32 } => Ty::Float(FloatTy::F32),
            CType::Float { .. } => Ty::Float(FloatTy::F64),
            // C's `const char*`, which C owns: untied, and it may be null (spec §15.2).
            CType::CStr => Ty::RawCStr,
            CType::Ptr { mutable, pointee } => {
                Ty::Ptr { mutable: *mutable, inner: Rc::new(self.foreign_ty(module, pointee)) }
            }
            CType::Ref { mutable, referent } => {
                Ty::Ref { mutable: *mutable, inner: Rc::new(self.foreign_ty(module, referent)) }
            }
            CType::Array { len, elem } => {
                Ty::Array { len: *len, elem: Rc::new(self.foreign_ty(module, elem)) }
            }
            // A C function pointer may be null, as a literal or a `let` with no value leaves
            // it, and as C may hand one back: `fn(…)?`, called through `or` or `if let`
            // (spec §15.2, T-0381). It is the C pointer itself, null for `none`.
            CType::Fn { params, ret } => Ty::Optional(Rc::new(Ty::Fn {
                params: params.iter().map(|p| self.foreign_ty(module, p)).collect(),
                ret: Rc::new(self.foreign_ty(module, ret)),
                // A C function pointer says nothing of what it kills (spec §6.7), nor where
                // the library calls it: a plain `fn`, so a `#[main_thread]` function is not
                // one, unless the recipe's `same_thread` names it ([`same_thread_fn`],
                // spec §22.5, D-0151).
                kills: FnKills::Unknown,
                main_thread: ty::MainThread(false),
                view: false,
            })),
            CType::Named(n) => self.res.foreign(module, n).map(Ty::plain).unwrap_or(Ty::Error),
            // `std::vector<int>`, behind a pointer: the handle with its arguments (D-0150).
            CType::Instance { template, args, .. } => match self.res.foreign(module, template) {
                Some(sym) => Ty::Named {
                    sym,
                    args: args.iter().map(|a| self.foreign_ty(module, a)).collect(),
                },
                None => Ty::Error,
            },
            // A view, which the importer keeps only as a parameter: `std::string_view` takes a
            // `str` and `std::span<const T>` a `&[]T`, which the wrapper views without a copy
            // (D-0147).
            CType::StrView => Ty::Str,
            CType::Span { mutable, elem } => {
                Ty::Slice { mutable: *mutable, elem: Rc::new(self.foreign_ty(module, elem)) }
            }
            // The importer leaves out whatever uses one, so this is never reached.
            CType::Unsupported(_) | CType::Std(_) => Ty::Error,
        }
    }
}

/// A C function pointer, `(fn(…))?`, the library calls back only on the calling thread, as
/// the recipe's `same_thread` says: a `#[main_thread] fn`, which any function fits and which
/// Dazzle calls on the main thread (spec §15.1, §22.5, D-0151). Anything else is as it is.
fn same_thread_fn(ty: Ty) -> Ty {
    let on_main = |t: &Ty| match t {
        Ty::Fn { params, ret, kills, view, .. } => Some(Ty::Fn {
            params: params.clone(),
            ret: ret.clone(),
            kills: kills.clone(),
            main_thread: ty::MainThread(true),
            view: *view,
        }),
        _ => None,
    };
    match &ty {
        Ty::Optional(inner) => on_main(inner).map(|f| Ty::Optional(Rc::new(f))).unwrap_or(ty),
        other => on_main(other).unwrap_or(ty),
    }
}

/// A function pointer a global variable holds, or a macro names, as a loader's are: glad's
/// `glClear` is `#define glClear glad_glClear` over a global the loader fills. It stays a
/// plain `fn`, called as a function is, rather than `fn(…)?` at every OpenGL call: the user
/// is to decide whether it is (T-0381).
fn loader_fn(ty: Ty) -> Ty {
    // Dazzle calls it, and never hands it to C: on the main thread, as it was before a C
    // function pointer became a plain `fn` (D-0151).
    let ty = same_thread_fn(ty);
    match ty {
        Ty::Optional(inner) if matches!(*inner, Ty::Fn { .. }) => (*inner).clone(),
        other => other,
    }
}

/// Whether an imported function is `unsafe` to call, and why (spec §15.2, D-0094 point 6):
/// it is listed in `keeps`, or it takes a pointer and no recipe vouched for its library.
fn foreign_unsafe(
    trust: &dz_project::Trust,
    name: &str,
    takes_pointer: bool,
    params: &[dz_project::cppimport::Param],
) -> Option<ForeignUnsafe> {
    let recipe = trust.recipe.clone();
    // One whose only pointers are C strings is checked argument by argument instead
    // (`text_unsafe`): a literal title is safe to give `InitWindow`, which keeps it.
    let only_text = !takes_pointer && takes_text(params);
    match &trust.keeps {
        Some(keeps) if !only_text && keeps.iter().any(|k| k == name) => {
            Some(ForeignUnsafe::Keeps { recipe })
        }
        None if takes_pointer => Some(ForeignUnsafe::Unvouched { recipe }),
        _ => None,
    }
}

/// A C string is a pointer to the text, which C may keep like any pointer. Text that lives as
/// long as the program is safe to hand it, so the call is not unsafe as a whole: each
/// argument is checked where it is passed, when no recipe vouches for the library with
/// `keeps`, or when it lists the function as one that keeps a pointer. A function unsafe to
/// call already needs nothing more (spec §15.2, T-0615).
fn text_unsafe(
    trust: &dz_project::Trust,
    name: &str,
    params: &[dz_project::cppimport::Param],
    already: bool,
) -> Option<ForeignUnsafe> {
    if !takes_text(params) || already {
        return None;
    }
    let recipe = trust.recipe.clone();
    match &trust.keeps {
        None => Some(ForeignUnsafe::Unvouched { recipe }),
        Some(keeps) if keeps.iter().any(|k| k == name) => Some(ForeignUnsafe::Keeps { recipe }),
        Some(_) => None,
    }
}

/// Whether a parameter is a C string, `const char*` (spec §15.2).
fn takes_text(params: &[dz_project::cppimport::Param]) -> bool {
    params.iter().any(|p| matches!(p.ty, dz_project::cppimport::CType::CStr))
}

fn foreign_int(i: dz_project::cppimport::CInt) -> IntTy {
    match (i.bits, i.signed) {
        (8, true) => IntTy::I8,
        (16, true) => IntTy::I16,
        (32, true) => IntTy::I32,
        (8, false) => IntTy::U8,
        (16, false) => IntTy::U16,
        (32, false) => IntTy::U32,
        (_, false) => IntTy::U64,
        (_, true) => IntTy::I64,
    }
}

pub(crate) struct Ctx<'a> {
    pub(crate) ws: &'a Workspace,
    pub(crate) res: &'a Resolution,
    /// The source, for building fixes only — see [`check`].
    pub(crate) map: &'a SourceMap,
    pub(crate) diags: Diagnostics,
    pub(crate) table: TypeTable,
    pub(crate) hir: Hir,
    pub(crate) module: ModuleId,
    pub(crate) file: FileId,
    /// Generic parameters in scope while a type is being lowered, innermost scope last
    /// (spec §8.1). A struct's parameters are in scope for its members, and a generic
    /// method adds its own on top.
    ///
    /// Signature collection and body checking both push the **same** [`ParamDef`]s, read
    /// back from the table rather than allocated twice — otherwise a field's type and the
    /// same type written in a method body would be two different `Ty::Param`s.
    pub(crate) param_scopes: Vec<HashMap<String, Ty>>,
    next_param: u32,
    /// Every module-level `const`: its declaration and where it was written. Kept so array
    /// lengths and un-annotated constants can be folded before any body is checked, across
    /// modules and in any declaration order (spec §5.3, §8.3).
    consts: HashMap<SymbolId, (ConstDecl, ModuleId, FileId)>,
    /// An `impl`'s parameters from pass 0, until pass 1 builds its [`ImplSig`]. An
    /// implementation has no symbol, so it is keyed by where it is written, and what it is.
    pub(crate) impl_params: HashMap<ImplKey, Vec<ParamDef>>,
    /// Where each `impl` landed in [`TypeTable::impls`], by the same key.
    pub(crate) impl_at: HashMap<ImplKey, usize>,
    /// Each `T?` written over a named type or a parameter, checked once every `impl` is
    /// known ([`Ctx::refuse_optional_nullables`]).
    pub(crate) written_optionals: Vec<(FileId, Span, Ty)>,
    /// The bodies an earlier check of this program kept, while the program's own layer is
    /// checked for the editor ([`check_from_reusing`]).
    pub(crate) reuse: Option<reuse::Session>,
}

impl<'a> Ctx<'a> {
    pub(crate) fn error(
        &mut self,
        code: &'static str,
        span: Span,
        msg: impl Into<String>,
        label: impl Into<String>,
    ) {
        self.diags.push(Diagnostic::error(code, msg.into()).at(self.file, span, label.into()));
    }

    pub(crate) fn error_help(
        &mut self,
        code: &'static str,
        span: Span,
        msg: impl Into<String>,
        label: impl Into<String>,
        help: impl Into<String>,
    ) {
        self.diags.push(
            Diagnostic::error(code, msg.into())
                .at(self.file, span, label.into())
                .with_help(help.into()),
        );
    }

    /// What the source says at `span`, for a help that writes it out put right.
    pub(crate) fn text(&self, span: Span) -> Option<&'a str> {
        self.map.get(self.file).text().get(span.range())
    }

    /// Report what [`ties::check_fn_types`] found, each with its fix where it has one: the
    /// `in p@*` a function type must say, which keeps the reading it had with none (T-0465).
    pub(crate) fn report_fn_types(&mut self, found: Vec<ties::FnTypeError>) {
        for ties::FnTypeError { error: e, fix } in found {
            let mut d = Diagnostic::error(e.code, e.message)
                .at(self.file, e.span, e.label)
                .with_help(e.help);
            if let Some((span, text)) = fix {
                let title = format!("write `{}`", text.trim());
                d = d.with_fix(title, vec![Edit { file: self.file, span, text }]);
            }
            self.diags.push(d);
        }
    }

    /// Render a type for a diagnostic.
    pub(crate) fn name_of(&self, t: &Ty) -> String {
        type_name(self.res, t)
    }

    /// `Mul<f32>` — a trait reference as it would be written, for a diagnostic.
    pub(crate) fn trait_ref_name(&self, r: &TraitRef) -> String {
        trait_ref_name(self.res, &self.table, r)
    }

    /// An insertion just inside the closing brace of the construct `span` covers, with
    /// every line of `lines` indented one step past whatever line the construct opened on.
    ///
    /// All the layout knowledge a fix needs is here, so no caller reproduces it: read the
    /// opening line's own indent from the source, add four spaces, and put the text on its
    /// own lines before the brace. Returns `None` rather than guess when the span does not
    /// end in a `}` — a `switch` recovered from a syntax error, say — because an edit that
    /// is only probably right is worse than no fix at all.
    pub(crate) fn insert_inside_braces(&self, span: Span, lines: &[String]) -> Option<Edit> {
        let text = self.map.try_get(self.file)?.text();
        let (start, end) = (span.start as usize, span.end as usize);
        if end > text.len() || start >= end || !text[..end].ends_with('}') {
            return None;
        }
        let brace = end - 1;
        // The indent of the line the construct starts on: `switch` may itself be nested.
        let line_start = text[..start].rfind('\n').map_or(0, |n| n + 1);
        let outer: String =
            text[line_start..start].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let inner = format!("{outer}    ");

        let mut body = String::new();
        for line in lines {
            body.push_str(&inner);
            body.push_str(line);
            body.push('\n');
        }
        // Where the closing brace already sits on a line of its own, that line's indent is
        // *replaced* rather than inserted before — inserting would leave a line of trailing
        // spaces above the arms. Otherwise (`switch x {}` all on one line) the break before
        // the brace is ours to add.
        let line_of_brace = text[..brace].rfind('\n').map_or(0, |n| n + 1);
        let alone = text[line_of_brace..brace].chars().all(|c| c == ' ' || c == '\t');
        let from = if alone { line_of_brace } else { brace };
        let mut out = String::new();
        if !alone {
            out.push('\n');
        }
        out.push_str(&body);
        out.push_str(&outer);
        Some(Edit { file: self.file, span: Span::new(from, brace), text: out })
    }
}

/// Symbol and type names for [`dz_hir::dump`], which stores ids and no text of its own.
pub struct Names<'a> {
    pub res: &'a Resolution,
}

impl dz_hir::dump::Names for Names<'_> {
    fn name_of_symbol(&self, id: SymbolId) -> String {
        self.res.symbol(id).name.clone()
    }

    fn name_of_type(&self, ty: &Ty) -> String {
        type_name(self.res, ty)
    }
}

/// Render a type as it is written in source.
pub fn type_name(res: &Resolution, t: &Ty) -> String {
    type_name_at(res, None, t)
}

/// A type as it would be **written in `file`** (spec §3.3).
///
/// The plain [`type_name`] gives a declaration's own name, which is what a message about
/// the declaration wants. An editor wants something else: the spelling you would have to
/// type at that position. An imported header's type is `rl::Vector2` in the file that
/// wrote `import cpp "raylib.h" as rl`, and there is no other way to name it — showing
/// `Vector2` in a hint offers a name that would not compile.
pub fn type_name_in_file(res: &Resolution, file: FileId, t: &Ty) -> String {
    type_name_at(res, Some(file), t)
}

/// How a named type is written in `file`: bare when that name reaches it there — declared
/// in the module, imported by `{ … }`, chosen in `[names]`, or from an opened dependency —
/// and `key::Name` when it arrives through a dependency key (spec §3.2).
fn qualified_for(res: &Resolution, file: FileId, sym: SymbolId) -> String {
    let symbol = res.symbol(sym);
    let name = symbol.name.clone();
    let Some(&module) = res.file_module.get(&file) else { return name };
    if module == symbol.module || res.lookup_in_file(module, file, &name) == Some(sym) {
        return name;
    }
    match res.module_spelling(file, symbol.module) {
        Some(key) => format!("{key}::{name}"),
        None => name,
    }
}

fn type_name_at(res: &Resolution, file: Option<FileId>, t: &Ty) -> String {
    let name_of = |t: &Ty| type_name_at(res, file, t);
    match t {
        Ty::Error => "{unknown}".to_owned(),
        Ty::Never => "!".to_owned(),
        Ty::Void => "void".to_owned(),
        Ty::Bool => "bool".to_owned(),
        Ty::Char => "char".to_owned(),
        Ty::Int(i) => i.name().to_owned(),
        Ty::Float(f) => f.name().to_owned(),
        Ty::Str => "&str".to_owned(),
        Ty::ConstStr => "const &str".to_owned(),
        Ty::CStr => "&cstr".to_owned(),
        Ty::ConstCStr => "const &cstr".to_owned(),
        Ty::RawCStr => "^cstr".to_owned(),
        Ty::IntLit => "{integer}".to_owned(),
        Ty::FloatLit => "{float}".to_owned(),
        Ty::Ptr { mutable, inner } => {
            format!("^{}{}", if *mutable { "mut " } else { "" }, name_of(inner))
        }
        Ty::OwnPtr { mutable, inner } => {
            format!("own ^{}{}", if *mutable { "mut " } else { "" }, name_of(inner))
        }
        Ty::Ref { mutable, inner } => {
            format!("&{}{}", if *mutable { "mut " } else { "" }, name_of(inner))
        }
        // Text and a slice that may be absent are a reference or nothing, as written (T-0323).
        Ty::Optional(i) if matches!(**i, Ty::Str) => "(&str)?".to_owned(),
        Ty::Optional(i) if matches!(**i, Ty::Slice { .. }) => match &**i {
            Ty::Slice { mutable, elem } => {
                format!("(&{}[]{})?", if *mutable { "mut " } else { "" }, name_of(elem))
            }
            _ => unreachable!(),
        },
        // A reference or nothing, parenthesised as it is written: `&i32?` would read as a
        // reference to an optional (T-0323), and `const &str?` as much (T-0611).
        Ty::Optional(i)
            if matches!(
                **i,
                Ty::Ref { .. }
                    | Ty::Fn { .. }
                    | Ty::ConstStr
                    | Ty::CStr
                    | Ty::ConstCStr
                    | Ty::ConstSlice(_)
            ) =>
        {
            format!("({})?", name_of(i))
        }
        Ty::Optional(i) => format!("{}?", name_of(i)),
        // Not writable in source: the type of a `!->` call before its `or` (spec §9).
        Ty::Fallible(i) => format!("!-> {}", name_of(i)),
        Ty::Array { len, elem } => format!("[{len}]{}", name_of(elem)),
        // A slice is borrowed, as text is (spec §5.3, D-0093).
        Ty::Slice { mutable, elem } => {
            format!("&{}[]{}", if *mutable { "mut " } else { "" }, name_of(elem))
        }
        Ty::ConstSlice(elem) => format!("const &[]{}", name_of(elem)),
        Ty::Range(e) => format!("{}..{}", name_of(e), name_of(e)),
        // A tuple of one has a comma, as it is written (spec §5.4); a pack, which is any
        // number, has none.
        Ty::Tuple(elems)
            if elems.len() == 1
                && !matches!(&elems[0], Ty::Each(_))
                && !matches!(&elems[0], Ty::Param(p) if p.pack) =>
        {
            format!("({},)", name_of(&elems[0]))
        }
        Ty::Tuple(elems) => {
            format!("({})", elems.iter().map(&name_of).collect::<Vec<_>>().join(", "))
        }
        // With its clauses, as written: two function types that differ only there must not
        // read the same in a mismatch (T-0300).
        Ty::Fn { params, ret, kills, main_thread, view } => {
            let (names, clauses) = match kills {
                FnKills::Known { names, results, paths, sends, homes, lends, .. } => {
                    let tied: Vec<_> = results.iter().chain(homes.iter()).cloned().collect();
                    let clauses = format!(
                        "{}{}{}{}",
                        dz_ast::dump::in_str(&tied),
                        dz_ast::dump::kills_str(paths, true),
                        dz_ast::dump::sends_in(sends, true),
                        dz_ast::dump::lends_str(lends, true)
                    );
                    (&names[..], clauses)
                }
                FnKills::Unknown => (&[][..], String::new()),
            };
            let params: Vec<String> = params
                .iter()
                .enumerate()
                .map(|(i, p)| match names.get(i).filter(|n| !n.is_empty()) {
                    Some(n) if !clauses.is_empty() => format!("{n}: {}", name_of(p)),
                    _ => name_of(p),
                })
                .collect();
            // A fallible one's result is its value's, after `!->`.
            let ret = match &**ret {
                Ty::Fallible(value) => format!("!-> {}", name_of(value)),
                other => format!("-> {}", name_of(other)),
            };
            format!(
                "{}{}fn({}) {ret}{clauses}",
                if main_thread.0 { "#[main_thread] " } else { "" },
                if *view { "view " } else { "" },
                params.join(", "),
            )
        }
        Ty::Builtin(b) => b.name().to_owned(),
        Ty::Named { sym: id, args } => {
            let own = &res.symbol(*id).name;
            let name = match file {
                // A declaration lifted out of a body is `main::Parsed`, shown as written: only
                // its own body names it, so it never needs a module in front.
                _ if dz_resolve::is_lifted(own) => dz_resolve::shown(own).to_owned(),
                Some(f) => qualified_for(res, f, *id),
                None => own.clone(),
            };
            if args.is_empty() {
                name
            } else {
                // As written in source: `Buffer<f32>`, never a mangled instantiation name.
                // Diagnostics quote user syntax (principle 4, §1). A pack's types are
                // written one by one, `Query<i32, f64>` (spec §8.7).
                let mut shown: Vec<String> = Vec::with_capacity(args.len());
                for (i, a) in args.iter().enumerate() {
                    match a {
                        Ty::Tuple(parts) if res.symbol(*id).packed && i + 1 == args.len() => {
                            shown.extend(parts.iter().map(&name_of))
                        }
                        _ => shown.push(name_of(a)),
                    }
                }
                let args = shown.join(", ");
                format!("{name}<{args}>")
            }
        }
        Ty::Variant(id, i, _) => {
            let owner = res.symbol(*id);
            let variant =
                owner.members.iter().filter(|m| m.sort == dz_resolve::MemberSort::Variant).nth(*i);
            match variant {
                Some(v) => format!("{}::{}", dz_resolve::shown(&owner.name), v.name),
                None => dz_resolve::shown(&owner.name).to_owned(),
            }
        }
        Ty::SelfTy => "Self".to_owned(),
        // A pack stands only in a list, where it is written `..T` (spec §8.7).
        Ty::Param(p) if p.pack => format!("..{}", p.name),
        // `..usize per A` where the type does not name its pack (T-0520).
        Ty::Each(e) if !e.ty.mentions_param(e.pack.element().id) => {
            format!("..{} per {}", name_of(&e.ty), e.pack.name)
        }
        Ty::Each(e) => format!("..{}", name_of(&e.ty)),
        Ty::Param(p) => p.name.to_string(),
        // As written: `T::Item`, and `C::Iter::Item` for a projection of one (spec §8.5).
        Ty::Assoc(p) => format!("{}::{}", name_of(&p.on), p.name),
    }
}

impl<'a> Ctx<'a> {
    // --- generic parameters (spec §8.1) -----------------------------------

    /// Allocate the parameters of one declaration and resolve their bounds.
    ///
    /// Bounds are resolved here rather than lazily because a bound that names something
    /// which is not a trait is a mistake worth reporting once, at the declaration, instead
    /// of at every use of the parameter.
    fn declare_params(&mut self, g: &Generics) -> Vec<ParamDef> {
        self.check_packs(g);
        let mut defs = Vec::new();
        // A duplicate name is not checked here: name resolution binds generic parameters
        // through the same path as any other binding, so `<T, T>` is already DZ0306
        // (spec §7.1). Checking it again would be two diagnostics for one mistake.
        // Bounds and defaults are *not* resolved here: they may name a trait declared later
        // in the same module, whose own parameter list has to exist first. Pass 1 fills them
        // in, once every declaration's parameters are allocated.
        for p in &g.params {
            let name = p.name.name.clone();
            let id = self.next_param;
            self.next_param += 1;
            defs.push(ParamDef {
                param: ty::Param {
                    name: Rc::from(name.as_str()),
                    id,
                    view: p.is_view || p.is_ref,
                    pack: p.is_pack,
                    reference: p.is_ref,
                    bounds: None,
                },
                bounds: Vec::new(),
                default: None,
                span: p.name.span,
            });
        }
        defs
    }

    /// Where a pack may be declared (spec §8.7): last in its list, without a default. Each
    /// mistake is reported, and the pack is then kept as one, so its uses check.
    fn check_packs(&mut self, g: &Generics) {
        let last = g.params.len().saturating_sub(1);
        for (i, p) in g.params.iter().enumerate().filter(|(_, p)| p.is_pack) {
            let name = &p.name.name;
            if i != last {
                self.error_help(
                    codes::BAD_PACK_DECLARATION,
                    p.span,
                    format!("the pack `..{name}` is not the last type parameter"),
                    "a pack before another parameter",
                    "a pack takes every type argument after the fixed ones, so it comes last, \
                     and there is at most one (spec §8.7)",
                );
            }
            if let Some(d) = &p.default {
                self.error_help(
                    codes::BAD_PACK_DECLARATION,
                    d.span,
                    format!("the pack `..{name}` cannot have a default"),
                    "a default on a pack",
                    "a call that writes no type for it already makes it empty (spec §8.7)",
                );
            }
        }
    }

    /// Resolve one bound or implements-entry to the trait it names, with its arguments.
    ///
    /// `self_ty` is what the trait is being applied to, which is what an omitted argument's
    /// default means: `struct Vec3 : Mul` fills `Rhs = Self` with `Vec3` (spec §11.2).
    fn trait_bound(&mut self, path: &Path, self_ty: &Ty) -> Option<TraitRef> {
        let last = path.segments.last()?;
        let names: Vec<&str> = path.segments.iter().map(|s| s.name.name.as_str()).collect();
        let (sym, used) = self.res.path_item(self.module, self.file, &names)?;
        if used != names.len() {
            return None;
        }
        if self.res.symbol(sym).kind == SymbolKind::Trait {
            let args = self.trait_args(sym, last, self_ty);
            return Some(TraitRef { trait_sym: sym, args, span: path.span });
        }
        let name = self.res.symbol(sym).name.clone();
        let what = self.res.symbol(sym).kind.describe_a();
        self.error_help(
            codes::NOT_A_TRAIT,
            path.span,
            format!("`{name}` is {what}, not a trait"),
            "not a trait",
            "a bound names a trait, which is the whole of what the parameter may then do \
             inside the body (spec §8.1)",
        );
        None
    }

    // --- constant folding (spec §5.3, §8.3) --------------------------------

    /// Fold an integer constant expression: literals, unary `-`, the arithmetic and bitwise
    /// operators, and the names of other constants — what an array length needs. `None`
    /// for anything else, for an overflow or a division by zero, and for a cycle between
    /// constants.
    pub(crate) fn const_int(&self, e: &Expr) -> Option<i128> {
        self.fold_int(e, self.module, self.file, 0)
    }

    /// The value of the integer constant `sym`, folded where it is declared.
    pub(crate) fn const_value(&self, sym: SymbolId) -> Option<i128> {
        let (decl, module, file) = self.consts.get(&sym)?;
        self.fold_int(&decl.value, *module, *file, 0)
    }

    fn fold_int(&self, e: &Expr, module: ModuleId, file: FileId, depth: u32) -> Option<i128> {
        // Deep enough for any honest chain of constants; a cycle hits it and yields None.
        if depth > 64 {
            return None;
        }
        let fold = |x: &Expr| self.fold_int(x, module, file, depth + 1);
        match &e.kind {
            ExprKind::Int(text) => parse_int_literal(text),
            ExprKind::Unary { op: UnaryOp::Neg, operand } => fold(operand)?.checked_neg(),
            ExprKind::Binary { op, lhs, rhs } => {
                let (a, b) = (fold(lhs)?, fold(rhs)?);
                match op {
                    BinaryOp::Add => a.checked_add(b),
                    BinaryOp::Sub => a.checked_sub(b),
                    BinaryOp::Mul => a.checked_mul(b),
                    BinaryOp::Div => a.checked_div(b),
                    BinaryOp::Rem => a.checked_rem(b),
                    BinaryOp::Shl => u32::try_from(b).ok().and_then(|s| a.checked_shl(s)),
                    BinaryOp::Shr => u32::try_from(b).ok().and_then(|s| a.checked_shr(s)),
                    BinaryOp::BitAnd => Some(a & b),
                    BinaryOp::BitOr => Some(a | b),
                    BinaryOp::BitXor => Some(a ^ b),
                    _ => None,
                }
            }
            ExprKind::Path(p) => {
                if let Some(v) = self.foreign_const(p, module, file) {
                    return self.table.foreign_ints.get(&v).copied();
                }
                let sym = self.const_symbol(p, module, file)?;
                let (decl, m, f) = self.consts.get(&sym)?;
                self.fold_int(&decl.value, *m, *f, depth + 1)
            }
            _ => None,
        }
    }

    /// The constant a path names, resolved from the file the path was written in.
    fn const_symbol(&self, p: &Path, module: ModuleId, file: FileId) -> Option<SymbolId> {
        let names: Vec<&str> = p.segments.iter().map(|s| s.name.name.as_str()).collect();
        let (sym, used) = self.res.path_item(module, file, &names)?;
        if used != names.len() {
            return None;
        }
        self.consts.contains_key(&sym).then_some(sym)
    }

    /// The imported constant with no type of its own a path names, as [`Self::const_symbol`]
    /// finds one of Dazzle's: an integer macro or an enumerator, or a float macro (§15.2).
    fn foreign_const(&self, p: &Path, module: ModuleId, file: FileId) -> Option<SymbolId> {
        let names: Vec<&str> = p.segments.iter().map(|s| s.name.name.as_str()).collect();
        let (sym, used) = self.res.path_item(module, file, &names)?;
        let untyped = |t: &Ty| t.is_untyped_literal();
        let named = used == names.len()
            && !self.consts.contains_key(&sym)
            && matches!(self.table.get(sym), Some(ItemSig::Const(t)) if untyped(t));
        named.then_some(sym)
    }

    /// `t` as written in `file` of `module`, which need not be the one being read.
    fn lower_type_in(&mut self, t: &Type, module: ModuleId, file: FileId) -> Ty {
        let saved = (self.module, self.file);
        (self.module, self.file) = (module, file);
        let ty = self.lower_type(t);
        (self.module, self.file) = saved;
        ty
    }

    /// The type of an un-annotated constant's value (spec §2.5): what its literals, its casts
    /// and the constants it names make it, or an error where those do not say. An untyped literal stays untyped here so that `4 * N`
    /// with a `u8` `N` is a `u8`, and is defaulted only at the very end.
    fn const_value_type(&mut self, e: &Expr, module: ModuleId, file: FileId, depth: u32) -> Ty {
        if depth > 64 {
            return Ty::Error;
        }
        match &e.kind {
            ExprKind::Int(text) => literal_suffix_type(text).unwrap_or(Ty::IntLit),
            ExprKind::Float(text) => literal_suffix_type(text).unwrap_or(Ty::FloatLit),
            ExprKind::Str(_) | ExprKind::RawStr(_) => Ty::Str,
            ExprKind::Char(_) => Ty::Char,
            ExprKind::Bool(_) => Ty::Bool,
            ExprKind::Unary { op: UnaryOp::Neg, operand } => {
                self.const_value_type(operand, module, file, depth + 1)
            }
            ExprKind::Unary { op: UnaryOp::BitNot, operand } => {
                self.const_value_type(operand, module, file, depth + 1)
            }
            ExprKind::Unary { op: UnaryOp::Not, .. } => Ty::Bool,
            // `5 as i64` says its type itself, read where it is written (T-0840).
            ExprKind::Cast { ty, .. } => self.lower_type_in(ty, module, file),
            ExprKind::Binary { op, lhs, rhs } => match op {
                BinaryOp::Eq
                | BinaryOp::Ne
                | BinaryOp::Lt
                | BinaryOp::Gt
                | BinaryOp::Le
                | BinaryOp::Ge
                | BinaryOp::And
                | BinaryOp::Or => Ty::Bool,
                _ => {
                    let a = self.const_value_type(lhs, module, file, depth + 1);
                    let b = self.const_value_type(rhs, module, file, depth + 1);
                    ty::join(&a, &b).unwrap_or(Ty::Error)
                }
            },
            ExprKind::Path(p) => {
                if let Some(sym) = self.foreign_const(p, module, file) {
                    let Some(ItemSig::Const(t)) = self.table.get(sym) else { return Ty::Error };
                    return t.clone();
                }
                let Some(sym) = self.const_symbol(p, module, file) else { return Ty::Error };
                let Some((decl, m, f)) = self.consts.get(&sym).cloned() else {
                    return Ty::Error;
                };
                match &decl.ty {
                    // An annotated constant is its annotation, lowered where it was written.
                    Some(t) => self.lower_type_in(t, m, f),
                    None => self.const_value_type(&decl.value, m, f, depth + 1),
                }
            }
            _ => Ty::Error,
        }
    }

    /// A type written inside `sym`'s declaration, as seen from an instantiation of it
    /// (spec §8.4). `^T` from `Buffer<T>` becomes `^f32` when read off a `Buffer<f32>`.
    ///
    /// A mismatched argument count cannot happen — `type_args` already made the list the
    /// right length — but if it somehow did, the shorter list wins and the leftover
    /// parameters stay themselves rather than being silently paired up wrongly.
    pub(crate) fn instantiate(&self, sym: SymbolId, args: &[Ty], t: &Ty) -> Ty {
        if args.is_empty() || !t.has_params() {
            return t.clone();
        }
        let map: HashMap<u32, Ty> = self
            .table
            .type_params(sym)
            .iter()
            .map(|p| p.param.id)
            .zip(args.iter().cloned())
            .collect();
        self.table.subst(t, &map)
    }

    /// A whole signature as seen from an instantiation (spec §8.4).
    pub(crate) fn instantiate_sig(&self, sym: SymbolId, args: &[Ty], sig: &FnSig) -> FnSig {
        if args.is_empty() {
            return sig.clone();
        }
        FnSig {
            params: sig
                .params
                .iter()
                .map(|p| ParamSig {
                    name: p.name.clone(),
                    ty: self.instantiate(sym, args, &p.ty),
                    has_default: p.has_default,
                    caller_default: p.caller_default.clone(),
                    c_cast: p.c_cast.clone(),
                    tie: p.tie.clone(),
                    into: p.into.clone(),
                    ty_span: p.ty_span,
                    nonnull: p.nonnull,
                    frees: p.frees,
                    span_len: p.span_len.clone(),
                })
                .collect(),
            ret: self.instantiate(sym, args, &sig.ret),
            // A method's own parameters may be bounded by the type's: `fn sort_in<O:
            // SortOrder<T>>` on `List<T>` is bounded, on a `List<u32>`, by `SortOrder<u32>`
            // (T-0486). Left as `T`, no impl matched the bound.
            generics: sig
                .generics
                .iter()
                .map(|d| ParamDef {
                    bounds: d
                        .bounds
                        .iter()
                        .map(|b| TraitRef {
                            args: b.args.iter().map(|a| self.instantiate(sym, args, a)).collect(),
                            ..b.clone()
                        })
                        .collect(),
                    default: d.default.as_ref().map(|t| self.instantiate(sym, args, t)),
                    ..d.clone()
                })
                .collect(),
            ..sig.clone()
        }
    }

    /// One of the prelude's traits, by name (spec §11.2, §18.23).
    ///
    /// Looked up rather than hard-coded as a symbol id, because the prelude is ordinary
    /// Dazzle source: if `Ord` is renamed there, this follows. Returns `None` only if the
    /// prelude failed to compile, in which case its own diagnostics already say why and the
    /// operator is left alone rather than reported twice.
    pub(crate) fn prelude_trait(&self, name: &str) -> Option<SymbolId> {
        self.prelude_decl(name, SymbolKind::Trait)
    }

    /// `Ordering`, which `Ord::cmp` returns and the four ordering operators test against.
    pub(crate) fn prelude_enum(&self, name: &str) -> Option<SymbolId> {
        self.prelude_decl(name, SymbolKind::Enum)
    }

    pub(crate) fn prelude_decl(&self, name: &str, kind: SymbolKind) -> Option<SymbolId> {
        let sym = self.res.lookup(self.res.prelude, name)?;
        (self.res.symbol(sym).kind == kind).then_some(sym)
    }

    /// `std`'s `Error`, what a failed `!->` call carries (spec §9.2): a struct of the
    /// prelude, named `Error` everywhere with no import (T-0617).
    pub(crate) fn error_ty(&self) -> Ty {
        self.prelude_decl("Error", SymbolKind::Struct).map_or(Ty::Error, Ty::plain)
    }

    /// What `Self` means inside `sym`'s body: the declaration applied to its own
    /// parameters, so `Self` inside `Buffer<T>` is `Buffer<T>` and not a bare `Buffer`.
    pub(crate) fn self_type_of(&self, sym: SymbolId) -> Ty {
        let args = self.table.type_params(sym).iter().map(ParamDef::as_arg).collect();
        Ty::Named { sym, args }
    }

    /// Report what is wrong with `f`'s tie paths, once every type's fields are known
    /// (spec §6.7). `privileged` is the type whose private members `f` sees.
    pub(crate) fn check_ties(
        &mut self,
        f: &FnDecl,
        sig: &FnSig,
        self_ty: Option<Ty>,
        privileged: Option<SymbolId>,
    ) {
        // The clauses of function types among its parameters and result (§6.7), reported
        // at the type that holds them.
        let ret_span = f.ret.as_ref().map_or(f.name.span, |r| r.span);
        let spans = f.params.iter().map(|p| p.ty.span).chain(std::iter::repeat(ret_span));
        // The written types, where they line up with the signature's, for a fix's place.
        let aligned = sig.params.len() == f.params.len();
        let written = f
            .params
            .iter()
            .map(|p| aligned.then_some(&p.ty))
            .chain(std::iter::repeat(None))
            .take(sig.params.len())
            .chain([f.ret.as_ref()]);
        for ((t, span), ast) in
            sig.params.iter().map(|p| &p.ty).chain([&sig.ret]).zip(spans).zip(written)
        {
            let found = ties::check_fn_types(&self.table, self.res, self.module, t, ast, span);
            self.report_fn_types(found);
        }
        let scope = ties::Scope {
            table: &self.table,
            res: self.res,
            module: self.module,
            name: &f.name.name,
            sig,
            self_ty,
            privileged,
        };
        if let Some(untied) = ties::untied_result(&scope, f) {
            let e = untied.error;
            let mut d = Diagnostic::error(e.code, e.message)
                .at(self.file, e.span, e.label)
                .with_help(e.help);
            if let Some((span, text)) = untied.fix {
                // Every input is never wrong, but which one the result is in is the
                // author's to narrow, and a `const &str` is right only for static text,
                // so either is offered rather than applied.
                let title = if e.code == codes::RESULT_TIE_AMBIGUOUS {
                    format!("say where it points:{text}")
                } else if e.code == codes::RESULT_IN_MISSING {
                    format!("write `{}`", text.trim())
                } else {
                    format!("return `{text}`")
                };
                let edit = Edit { file: self.file, span, text };
                d = if untied.certain {
                    d.with_fix(title, vec![edit])
                } else {
                    d.with_suggestion(title, vec![edit])
                };
            }
            self.diags.push(d);
        }
        if sig.kills.is_empty()
            && sig.ret_ties.is_empty()
            && sig.ret_home.is_empty()
            && sig.sends.is_empty()
            && sig.lends.is_empty()
            && f.params.iter().all(|p| p.tie.is_none() && p.into.is_none())
        {
            return;
        }
        // A constructor runs on `self` and is written with no receiver (spec §7.3).
        let is_ctor = f.self_param.is_none() && sig.takes_self.is_some();
        let mut errors = ties::check(&scope, &f.params);
        errors.extend(ties::check_into(&scope, &f.params, is_ctor));
        for e in errors {
            self.error_help(e.code, e.span, e.message, e.label, e.help);
        }
    }

    /// The argument list for a trait reference, filling omitted trailing arguments from the
    /// trait's parameter defaults (spec §11.2).
    fn trait_args(&mut self, trait_sym: SymbolId, seg: &PathSegment, self_ty: &Ty) -> Vec<Ty> {
        let params: Vec<ParamDef> = self.table.type_params(trait_sym).to_vec();
        let mut written: Vec<Ty> = seg
            .generics
            .iter()
            .map(|t| match &t.kind {
                TypeKind::Expand(inner, per) => self.lower_expansion(inner, per.as_deref(), t.span),
                _ => self.lower_type(t),
            })
            .collect();
        // A pack takes the rest, as the tuple of them (spec §8.7).
        if params.last().is_some_and(|d| d.param.pack) && written.len() + 1 >= params.len() {
            let rest = written.split_off(params.len() - 1);
            written.push(Ty::Tuple(rest));
        }
        if written.len() > params.len() {
            let name = self.res.symbol(trait_sym).name.clone();
            let (wanted, got) = (params.len(), written.len());
            self.error_help(
                codes::WRONG_TYPE_ARG_COUNT,
                seg.span,
                format!(
                    "`{name}` takes {wanted} type {}, but {got} {} given",
                    plural(wanted, "argument"),
                    if got == 1 { "was" } else { "were" }
                ),
                format!("expected {wanted}, found {got}"),
                format!("`{name}` is declared with {wanted} type {}", plural(wanted, "parameter")),
            );
        }
        let empty = HashMap::new();
        let mut args = Vec::with_capacity(params.len());
        for (i, p) in params.iter().enumerate() {
            match written.get(i) {
                Some(t) => args.push(t.clone()),
                None => match &p.default {
                    // `Rhs = Self` becomes the type the trait is applied to.
                    Some(d) => args.push(ty::substitute_with(d, &empty, Some(self_ty))),
                    None => {
                        let name = self.res.symbol(trait_sym).name.clone();
                        let pn = p.name();
                        self.error_help(
                            codes::WRONG_TYPE_ARG_COUNT,
                            seg.span,
                            format!("`{name}` needs a type argument for `{pn}`"),
                            format!("`{pn}` has no default"),
                            format!("write `{name}<{pn}>` (spec §8.1)"),
                        );
                        args.push(Ty::Error);
                    }
                },
            }
        }
        args
    }

    /// Bring the parameters pass 0 allocated for `sym` into scope. Always pushes a scope,
    /// even an empty one, so every `push` has exactly one `pop`.
    pub(crate) fn push_declared_params(&mut self, sym: SymbolId) {
        let defs = self.table.type_params.get(&sym).cloned().unwrap_or_default();
        self.push_params(&defs);
        // A trait's associated types are in scope for its own members, so `fn get(&self) ->
        // Item` resolves (spec §8.5). They go in the same scope as the generic parameters,
        // since neither can shadow the other — both are names the declaration introduces.
        let assoc: Vec<(String, Ty)> = self
            .table
            .assoc_params(sym)
            .iter()
            .map(|(n, p)| (n.clone(), Ty::Param(p.clone())))
            .collect();
        if let Some(scope) = self.param_scopes.last_mut() {
            scope.extend(assoc);
        }
    }

    /// Bring a declaration's parameters into scope for whatever is lowered next.
    pub(crate) fn push_params(&mut self, defs: &[ParamDef]) {
        let scope =
            defs.iter().map(|d| (d.name().to_owned(), Ty::Param(d.param.clone()))).collect();
        self.param_scopes.push(scope);
    }

    pub(crate) fn pop_params(&mut self) {
        self.param_scopes.pop();
    }

    pub(crate) fn param_in_scope(&self, name: &str) -> Option<Ty> {
        self.param_scopes.iter().rev().find_map(|s| s.get(name).cloned())
    }

    // --- resolving syntax types into `Ty` ---------------------------------

    /// Lower a written type, refusing an imported handle anywhere a value of it would have
    /// to exist: its header never defines it, so nothing here knows its size (spec §15.2,
    /// §18.40). Behind a pointer — which is how a C library hands one out — it is fine.
    pub(crate) fn lower_type(&mut self, t: &Type) -> Ty {
        self.lower_checked_type(t, false)
    }

    /// [`Self::lower_type`], where `behind_handle` says `t` is the argument of a `Box`, an
    /// `Rc` or a `Weak` ([`Self::is_prelude_handle`]), which may
    /// itself be abstract ([`Self::abstract_by_value`]).
    pub(crate) fn lower_checked_type(&mut self, t: &Type, behind_handle: bool) -> Ty {
        let ty = self.lower_type_inner(t);
        // An abstract type has a method with no body, so a value of it would have nothing
        // to call. Behind a reference or a pointer it is exactly what `virtual` is for
        // (spec §7.3, 18.32). Checked here, as a handle's by-value use is, so C++ never
        // has to report it — a C++ error in generated code is a compiler bug (invariant 7).
        // A `Box`, an `Rc` or a `Weak` holds its value behind a pointer and drops it as the
        // type it was made as, so one of an abstract base is what one of a derived type
        // converts to (spec §7.3, §14.5, D-0064, D-0104; T-0232).
        let by_value = match &ty {
            Ty::Named { .. } if behind_handle => None,
            _ => self.abstract_by_value(&ty),
        };
        if let Some(sym) = by_value {
            if let Some((owner, method)) = self.table.abstract_method(sym) {
                let name = self.res.symbol(sym).name.clone();
                let owner = self.res.symbol(owner).name.clone();
                self.error_help(
                    codes::ABSTRACT_TYPE,
                    t.span,
                    format!("`{name}` is abstract, so there is no value of it"),
                    "abstract type by value",
                    format!(
                        "`{owner}::{method}` is a `virtual fn` with no body — write \
                         `&{name}` or `^{name}` and pass a type that overrides it \
                         (spec §7.3)"
                    ),
                );
            }
        }
        if let Some(sym) = self.opaque_by_value(&ty) {
            let name = self.res.symbol(sym).name.clone();
            self.error_help(
                codes::OPAQUE_BY_VALUE,
                t.span,
                format!("`{name}` has no definition in its header"),
                "its size is unknown here",
                format!(
                    "the header only declares `{name}`, so it is a handle: write `^{name}` \
                     or `^mut {name}` and let the library make one (spec §15.2)"
                ),
            );
        }
        ty
    }

    /// The first abstract struct inside `t` that is not behind a pointer or a reference.
    /// Same shape as [`Ctx::opaque_by_value`], and for the same reason: both are types
    /// that exist only to be pointed at (spec §7.3, §15.2). Not inside a type argument:
    /// each is lowered, and checked, where it is written ([`Ctx::type_args`]), and looking
    /// again from every type around it reported one mistake once for each,
    /// `Box<List<Shape>>` three times.
    fn abstract_by_value(&self, t: &Ty) -> Option<SymbolId> {
        match t {
            Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Ref { .. } => None,
            Ty::Named { sym, .. } if self.table.abstract_method(*sym).is_some() => Some(*sym),
            Ty::Array { elem, .. } | Ty::Slice { elem, .. } => self.abstract_by_value(elem),
            Ty::Optional(i) | Ty::Fallible(i) | Ty::Range(i) => self.abstract_by_value(i),
            Ty::Tuple(parts) => parts.iter().find_map(|p| self.abstract_by_value(p)),
            Ty::Fn { params, ret, .. } => {
                params.iter().chain(std::iter::once(&**ret)).find_map(|p| self.abstract_by_value(p))
            }
            _ => None,
        }
    }

    /// Whether `sym` is one of `std`'s handles to a value they hold behind a pointer, and
    /// which a handle to a derived type converts to: `Box`, `Rc` and `Weak` (spec §14.5,
    /// D-0064, D-0104). Its argument may be abstract (T-0232).
    pub(crate) fn is_prelude_handle(&self, sym: SymbolId) -> bool {
        let symbol = self.res.symbol(sym);
        symbol.module == self.res.prelude && matches!(symbol.name.as_str(), "Box" | "Rc" | "Weak")
    }

    /// The first imported handle inside `t` that is not behind a pointer, if there is one.
    fn opaque_by_value(&self, t: &Ty) -> Option<SymbolId> {
        match t {
            // Behind a pointer is where a handle belongs, and a reference is what `or`
            // makes of that pointer — no more a value of it than the pointer was.
            Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Ref { .. } => None,
            Ty::Named { sym, .. } if self.table.is_opaque(t) => Some(*sym),
            Ty::Array { elem, .. } | Ty::Slice { elem, .. } => self.opaque_by_value(elem),
            Ty::Optional(i) | Ty::Fallible(i) | Ty::Range(i) => self.opaque_by_value(i),
            Ty::Tuple(parts) => parts.iter().find_map(|p| self.opaque_by_value(p)),
            Ty::Named { args, .. } => args.iter().find_map(|a| self.opaque_by_value(a)),
            Ty::Fn { params, ret, .. } => {
                params.iter().chain(std::iter::once(&**ret)).find_map(|p| self.opaque_by_value(p))
            }
            _ => None,
        }
    }

    /// A spelling of text that is no longer one, `DZ0575`, with the edit that respells it:
    /// `edit` replaces `at` (spec §5.3, D-0093).
    fn str_spelling(&mut self, at: Span, wrote: &str, wanted: &str, why: &str) {
        let d = Diagnostic::error(codes::STR_NOT_BORROWED, format!("`{wrote}` is not a type"))
            .at(self.file, at, format!("write `{wanted}`"))
            .with_help(format!("{why} (spec §5.3)"));
        let d = match self.written_fix(at, wrote, wanted) {
            Some(edit) => d.with_fix(format!("write `{wanted}`"), vec![edit]),
            None => d,
        };
        self.diags.push(d);
    }

    /// A C string spelled as a value, `DZ0578`, respelled as `wanted` (spec §5.3, T-0112).
    fn cstr_spelling(&mut self, at: Span, wrote: &str, wanted: &str) {
        let d = Diagnostic::error(codes::CSTR_NOT_BORROWED, format!("`{wrote}` is not a type"))
            .at(self.file, at, format!("write `{wanted}`"))
            .with_help(
                "a C string is borrowed from what owns it, so it is written as a reference: \
                 `&cstr`; a literal's is `const &cstr`, and C's own pointer `^cstr` (spec §5.3, \
                 §15.2)",
            );
        let d = match self.written_fix(at, wrote, wanted) {
            Some(edit) => d.with_fix(format!("write `{wanted}`"), vec![edit]),
            None => d,
        };
        self.diags.push(d);
    }

    /// A slice spelled as a value, `DZ0577`, with the edit that respells it as `wanted`:
    /// the whole type is rewritten, so the edit is offered only where the source is
    /// written in this file, not a macro's expansion (spec §5.3, T-0110).
    fn slice_spelling(&mut self, at: Span, mutable: bool, wanted: &str) {
        let wrote = self
            .map
            .try_get(self.file)
            .and_then(|f| f.text().get(at.start as usize..at.end as usize).map(str::to_owned));
        let shown = wrote.clone().unwrap_or_else(|| wanted.trim_start_matches('&').to_owned());
        let d = Diagnostic::error(codes::SLICE_NOT_BORROWED, format!("`{shown}` is not a type"))
            .at(self.file, at, format!("write `{wanted}`"))
            .with_help(if mutable {
                "a slice is borrowed from what owns its elements, so it is written as a \
                 reference, and the reference says it may write them (spec §5.3)"
            } else {
                "a slice is borrowed from what owns its elements, so it is written as a \
                 reference (spec §5.3)"
            });
        // Only where the type is written out, `[]` and all, in this file.
        let d = match wrote {
            Some(w)
                if w.trim_start().starts_with("[]")
                    || w.starts_with("&[]")
                    || w.starts_with("const") =>
            {
                d.with_fix(
                    format!("write `{wanted}`"),
                    vec![Edit { file: self.file, span: at, text: wanted.to_owned() }],
                )
            }
            _ => d,
        };
        self.diags.push(d);
    }

    /// The edit replacing `at` with `wanted`, when `at` is written as `wrote` in the file:
    /// a macro's tokens are at its invocation (§12), where the edit would land on the
    /// invocation instead.
    pub(crate) fn written_fix(&self, at: Span, wrote: &str, wanted: &str) -> Option<Edit> {
        let text = self.map.try_get(self.file)?.text();
        let here = text.get(at.start as usize..at.end as usize)?;
        let same = here.split_whitespace().eq(wrote.split_whitespace());
        same.then(|| Edit { file: self.file, span: at, text: wanted.to_owned() })
    }

    fn lower_type_inner(&mut self, t: &Type) -> Ty {
        match &t.kind {
            // Text is borrowed: `&str`, never a bare `str` (spec §5.3, D-0093).
            TypeKind::Path(p) if is_bare_str(p) => {
                self.str_spelling(
                    t.span,
                    "str",
                    "&str",
                    "text is borrowed from what owns it, so it is written as a reference",
                );
                Ty::Str
            }
            // Text that may be absent is `(&str)?`, a reference or nothing, as every safe view
            // that may be absent is; `^` is C's pointer, and C's text is `^cstr` (T-0323).
            TypeKind::Ptr { mutable, inner } if is_bare_str_type(inner) => {
                let wrote = if *mutable { "^mut str" } else { "^str" };
                self.str_spelling(
                    t.span,
                    wrote,
                    "(&str)?",
                    "text that may be absent is a reference or nothing, empty when it is \
                     `none`; `^` is C's pointer",
                );
                Ty::Optional(Rc::new(Ty::Str))
            }
            TypeKind::Ref { mutable, inner } if is_bare_str_type(inner) => {
                if *mutable {
                    self.str_spelling(
                        t.span,
                        "&mut str",
                        "&str",
                        "text is only read through a reference; to change it, change the \
                         `String` that owns it",
                    );
                }
                Ty::Str
            }
            // `(&str)?` is text that may be absent; `str?` is that, misspelt (T-0323).
            TypeKind::Optional(i)
                if is_bare_str_type(i.ungrouped()) || is_str_ref(i.ungrouped()) =>
            {
                if is_bare_str_type(i.ungrouped()) {
                    self.str_spelling(
                        t.span,
                        "str?",
                        "(&str)?",
                        "text is borrowed, so text that may be absent is a reference or nothing",
                    );
                }
                Ty::Optional(Rc::new(Ty::Str))
            }
            // `(&T)?`, a reference or nothing: the safe optional a lookup hands back, tied as a
            // reference is, where `^T` is C's pointer, read only in `unsafe` (T-0305 row 1,
            // T-0323). `(&[]T)?` is the slice's, as it always was, and `(&cstr)?` a C string or
            // nothing, C's `NULL` (T-0712).
            TypeKind::Optional(i) if matches!(i.ungrouped().kind, TypeKind::Ref { .. }) => {
                let inner = self.lower_type_inner(i.ungrouped());
                match inner {
                    Ty::Ref { .. } | Ty::Slice { .. } | Ty::CStr => Ty::Optional(Rc::new(inner)),
                    _ => Ty::Error,
                }
            }
            // A slice is borrowed, as text is: `&[]T`, `&mut []T`, never a bare `[]T`
            // (spec §5.3, D-0093, T-0110).
            TypeKind::Slice { mutable, elem } => {
                let elem = self.lower_type_inner(elem);
                let shown =
                    self.name_of(&Ty::Slice { mutable: *mutable, elem: Rc::new(elem.clone()) });
                self.slice_spelling(t.span, *mutable, &shown);
                Ty::Slice { mutable: *mutable, elem: Rc::new(elem) }
            }
            TypeKind::Ref { mutable, inner } if matches!(inner.kind, TypeKind::Slice { .. }) => {
                let TypeKind::Slice { mutable: inner_mut, elem } = &inner.kind else {
                    return Ty::Error;
                };
                let elem = Rc::new(self.lower_type_inner(elem));
                if *inner_mut {
                    // `&[]mut T`: the writability is the reference's, `&mut []T`.
                    let shown = self.name_of(&Ty::Slice { mutable: true, elem: elem.clone() });
                    self.slice_spelling(t.span, true, &shown);
                }
                Ty::Slice { mutable: *mutable || *inner_mut, elem }
            }
            // A slice that may be absent is the slice pointer, which may be null (§5.6).
            // A slice that may be absent is `(&[]T)?`, as every safe view that may be absent is
            // a reference or nothing; `^` is C's pointer (T-0323).
            TypeKind::Ptr { mutable, inner } if matches!(inner.kind, TypeKind::Slice { .. }) => {
                let TypeKind::Slice { elem, .. } = &inner.kind else { return Ty::Error };
                let elem = Rc::new(self.lower_type_inner(elem));
                let ty = Ty::Optional(Rc::new(Ty::Slice { mutable: *mutable, elem }));
                let wanted = self.name_of(&ty);
                let d = Diagnostic::error(
                    codes::SLICE_NOT_BORROWED,
                    format!("a slice that may be absent is `{wanted}`"),
                )
                .at(self.file, t.span, format!("write `{wanted}`"))
                .with_help(
                    "a slice that may be absent is a reference or nothing, empty when it is \
                     `none`; `^` is C's pointer (spec §5.6)",
                );
                let written = self
                    .map
                    .try_get(self.file)
                    .and_then(|f| f.text().get(t.span.start as usize..t.span.end as usize))
                    .is_some_and(|s| s.starts_with('^'));
                let d = if written {
                    let edit = Edit { file: self.file, span: t.span, text: wanted.clone() };
                    d.with_fix(format!("write `{wanted}`"), vec![edit])
                } else {
                    d
                };
                self.diags.push(d);
                ty
            }
            // `const &[]T`, a table in static storage.
            TypeKind::Const(inner)
                if matches!(&inner.kind, TypeKind::Ref { mutable: false, inner }
                    if matches!(inner.kind, TypeKind::Slice { mutable: false, .. })) =>
            {
                let TypeKind::Ref { inner, .. } = &inner.kind else { return Ty::Error };
                let TypeKind::Slice { elem, .. } = &inner.kind else { return Ty::Error };
                Ty::ConstSlice(Rc::new(self.lower_type_inner(elem)))
            }
            TypeKind::Const(inner)
                if matches!(inner.kind, TypeKind::Slice { mutable: false, .. }) =>
            {
                let TypeKind::Slice { elem, .. } = &inner.kind else { return Ty::Error };
                let elem = Rc::new(self.lower_type_inner(elem));
                let shown = self.name_of(&Ty::ConstSlice(elem.clone()));
                self.slice_spelling(t.span, false, &shown);
                Ty::ConstSlice(elem)
            }
            // A C string is borrowed, as text is: `&cstr`; a literal's is `const &cstr`, and
            // C's own pointer `^cstr` (spec §5.3, §15.2, T-0112).
            TypeKind::Path(p) if is_bare_named(p, "cstr") => {
                self.cstr_spelling(t.span, "cstr", "&cstr");
                Ty::CStr
            }
            TypeKind::Ref { mutable, inner } if is_bare_cstr_type(inner) => {
                if *mutable {
                    self.cstr_spelling(t.span, "&mut cstr", "&cstr");
                }
                Ty::CStr
            }
            TypeKind::Ptr { mutable, inner } if is_bare_cstr_type(inner) => {
                if *mutable {
                    self.cstr_spelling(t.span, "^mut cstr", "^cstr");
                }
                Ty::RawCStr
            }
            TypeKind::Const(inner)
                if matches!(&inner.kind, TypeKind::Ref { mutable: false, inner }
                    if is_bare_cstr_type(inner)) =>
            {
                Ty::ConstCStr
            }
            TypeKind::Const(inner) if is_bare_cstr_type(inner) => {
                self.cstr_spelling(t.span, "const cstr", "const &cstr");
                Ty::ConstCStr
            }
            TypeKind::Path(p) => self.lower_path_type(p, t.span),
            TypeKind::Ptr { mutable, inner } => {
                Ty::Ptr { mutable: *mutable, inner: Rc::new(self.lower_type_inner(inner)) }
            }
            TypeKind::OwnPtr { mutable, inner } => {
                Ty::OwnPtr { mutable: *mutable, inner: Rc::new(self.lower_type_inner(inner)) }
            }
            TypeKind::Ref { mutable, inner } => {
                Ty::Ref { mutable: *mutable, inner: Rc::new(self.lower_type_inner(inner)) }
            }
            // `(fn(i32) -> bool)?`: the parentheses group what the `?` applies to, as they do
            // for `(&T)?` above, rather than making a tuple of one (spec §20, T-0094).
            TypeKind::Optional(i) => {
                let inner = self.lower_type_inner(i.ungrouped());
                // Whether `inner` is `Nullable` waits for every `impl` to be collected
                // ([`Ctx::refuse_optional_nullables`]), which refuses a pointer's there too.
                if matches!(
                    inner,
                    Ty::Named { .. } | Ty::Param(_) | Ty::Ptr { .. } | Ty::OwnPtr { .. }
                ) {
                    self.written_optionals.push((self.file, t.span, inner.clone()));
                }
                Ty::Optional(Rc::new(inner))
            }
            TypeKind::Array { size, elem } => {
                let elem = Rc::new(self.lower_type_inner(elem));
                match self.const_int(size).and_then(|v| u64::try_from(v).ok()) {
                    Some(len) => Ty::Array { len, elem },
                    None => {
                        self.error_help(
                            codes::TYPE_MISMATCH,
                            size.span,
                            "array length must be a constant",
                            "not a non-negative constant",
                            "an array length is an integer made of literals, operators and \
                             other `const`s, folded at compile time (spec §5.3, §8.3)",
                        );
                        // Not a slice: an unusable length makes the whole type unusable,
                        // and `Ty::Error` is what stops the mistake cascading.
                        Ty::Error
                    }
                }
            }
            TypeKind::Tuple(elems) => Ty::Tuple(self.lower_type_list(elems)),
            TypeKind::Group(inner) => self.lower_type_inner(inner),
            TypeKind::Expand(inner, _) => {
                let shown = dz_ast::dump::type_str(inner);
                self.error_help(
                    codes::BAD_PACK_USE,
                    t.span,
                    format!("`..{shown}` is not a type of its own"),
                    "a pack's types outside a list",
                    format!(
                        "`..{shown}` stands for several types, so it is written where several \
                         may go: a tuple, `(..{shown})`, or a function type's parameters, \
                         `fn(..{shown})` (spec §8.7)"
                    ),
                );
                Ty::Error
            }
            TypeKind::Fn {
                params,
                param_names,
                ret,
                fallible,
                ret_ties,
                kills,
                sends,
                lends,
                main_thread,
                view,
            } => {
                let names: Vec<String> = param_names
                    .iter()
                    .map(|n| n.as_ref().map(|n| n.name.clone()).unwrap_or_default())
                    .collect();
                let sent = sends.iter().flat_map(|s| [&s.what, &s.to]);
                let statics = self.tie_statics(kills.iter().chain(ret_ties).chain(sent), &names);
                // An `in` ending at `@home` says whose home an owned result is in, as a
                // declaration's does (D-0097); the rest say where a view points.
                let (homes, results): (Vec<_>, Vec<_>) =
                    ret_ties.iter().cloned().partition(ties::ends_at_home);
                let sent = sends.iter().flat_map(|s| [&s.what, &s.to]);
                let keys = self.tie_keys(kills.iter().chain(ret_ties).chain(sent).chain(lends));
                Ty::Fn {
                    params: self.lower_type_list(params),
                    // `!->`: a call through it is fallible, as a fallible function's is, so
                    // its result is the one such a call has (spec §8.1, §9).
                    ret: Rc::new({
                        let r = ret.as_ref().map(|r| self.lower_type_inner(r)).unwrap_or(Ty::Void);
                        if *fallible {
                            Ty::fallible(r)
                        } else {
                            r
                        }
                    }),
                    kills: FnKills::Known {
                        names: names.into(),
                        results: results.into(),
                        paths: kills.iter().cloned().collect(),
                        statics: statics.into(),
                        sends: sends.iter().cloned().collect(),
                        homes: homes.into(),
                        lends: lends.iter().cloned().collect(),
                        keys: keys.into(),
                    },
                    main_thread: ty::MainThread(*main_thread),
                    view: *view,
                }
            }
            // `const &str`, and nothing else yet: static slices wait for a program that
            // needs them (spec §5.3).
            // `const &str`: the constness is the reference's, since what it points at never
            // dies (spec §5.3, D-0093).
            TypeKind::Const(inner) if is_bare_str_type(inner) => {
                self.str_spelling(
                    t.span,
                    "const str",
                    "const &str",
                    "static text is borrowed too, from memory that never dies",
                );
                Ty::ConstStr
            }
            TypeKind::Const(inner) => match self.lower_type_inner(inner) {
                Ty::Str => Ty::ConstStr,
                Ty::Error => Ty::Error,
                other => {
                    let shown = self.name_of(&other);
                    self.error_help(
                        codes::CONST_NOT_STR,
                        t.span,
                        format!("`const {shown}` is not a type"),
                        "only `const &str` is",
                        "`const` before a type says its memory is static, and only text has \
                         that so far: `const &str`, a literal or a constant's (spec §5.3)",
                    );
                    Ty::Error
                }
            },
            TypeKind::SelfType => Ty::SelfTy,
            TypeKind::Error => Ty::Error,
        }
    }

    /// A list of types in which `..T` may stand, spliced: a tuple's, or a function type's
    /// parameters (spec §8.7).
    fn lower_type_list(&mut self, ts: &[Type]) -> Vec<Ty> {
        ts.iter()
            .map(|t| match &t.kind {
                TypeKind::Expand(inner, per) => self.lower_expansion(inner, per.as_deref(), t.span),
                _ => self.lower_type_inner(t),
            })
            .collect()
    }

    /// `..T` in a list: `T` names a pack in scope, as written, and nothing else. With `per`,
    /// `..usize per A`, the type is repeated once for each type of the pack `A`, which it
    /// need not name (T-0520).
    pub(crate) fn lower_expansion(&mut self, inner: &Type, per: Option<&Type>, span: Span) -> Ty {
        if let Some(per) = per {
            let Some(Ty::Param(pack)) = self.pack_named(per) else {
                let shown = dz_ast::dump::type_str(per);
                self.error_help(
                    codes::BAD_PACK_USE,
                    per.span,
                    format!("`per` takes a pack, and `{shown}` is not one"),
                    "not a pack",
                    "`..R per A` is `R` once for each type of the pack `A`, declared `<..A>` \
                     (spec §8.7)",
                );
                return Ty::Error;
            };
            let mut scope = HashMap::new();
            scope.insert(pack.name.to_string(), Ty::Param(pack.element()));
            self.param_scopes.push(scope);
            let lowered = self.lower_type_inner(inner);
            self.param_scopes.pop();
            if lowered.is_wildcard() {
                return Ty::Error;
            }
            return ty::each(pack, lowered);
        }
        if let Some(pack) = self.pack_named(inner) {
            return pack;
        }
        // `..Option<A>`: the type written once, with the pack's name standing for each of
        // its types, as C++ writes `Option<Ts>...` (spec §8.7).
        let mut names = Vec::new();
        names_in_type(inner, &mut names);
        let mut packs: Vec<ty::Param> = Vec::new();
        for n in &names {
            if let Some(Ty::Param(p)) = self.param_in_scope(n) {
                if p.pack && !packs.contains(&p) {
                    packs.push(p);
                }
            }
        }
        let shown = dz_ast::dump::type_str(inner);
        match packs.as_slice() {
            [pack] => {
                let pack = pack.clone();
                let mut scope = HashMap::new();
                scope.insert(pack.name.to_string(), Ty::Param(pack.element()));
                self.param_scopes.push(scope);
                let lowered = self.lower_type_inner(inner);
                self.param_scopes.pop();
                if lowered.is_wildcard() {
                    return Ty::Error;
                }
                ty::each(pack, lowered)
            }
            [] => {
                self.error_help(
                    codes::BAD_PACK_USE,
                    span,
                    format!("`{shown}` names no pack, so `..{shown}` is not a type"),
                    "`..` before a type with no pack in it",
                    "`..` repeats a type once for each type of a pack it names, `..Option<A>` \
                     for `<..A>`; a list of known types is written out, `(A, B)` (spec §8.7)",
                );
                Ty::Error
            }
            _ => {
                self.error_help(
                    codes::BAD_PACK_USE,
                    span,
                    format!("`..{shown}` names more than one pack"),
                    "two packs in one pattern",
                    "a pattern is repeated over one pack; name one, and pass the others on \
                     as packs of their own (spec §8.7)",
                );
                Ty::Error
            }
        }
    }

    /// The pack `t` names, when it is a pack's name alone.
    pub(crate) fn pack_named(&self, t: &Type) -> Option<Ty> {
        let TypeKind::Path(p) = &t.kind else { return None };
        let [seg] = &p.segments[..] else { return None };
        if !seg.generics.is_empty() {
            return None;
        }
        match self.param_in_scope(&seg.name.name)? {
            Ty::Param(q) if q.pack => Some(Ty::Param(q)),
            _ => None,
        }
    }

    pub(crate) fn lower_path_type(&mut self, p: &Path, span: Span) -> Ty {
        let Some(first) = p.segments.first() else {
            return Ty::Error;
        };
        if let Some(p) = self.field_type_path(p) {
            return self.lower_path_type(&p, span);
        }
        let name = first.name.name.as_str();
        // A `#for`'s `f`, whose type is `f::Type` and nothing else (spec §13.6).
        if let Some(Ty::Param(q)) = self.param_in_scope(name) {
            if q.is_field() && *q.name != *name {
                return self.not_a_field_type(p, &q, span);
            }
        }

        if p.segments.len() == 1 {
            // A generic parameter shadows everything: inside `struct Buffer<T>`, `T` is
            // the parameter even if a `T` is declared at module scope (spec §8.1).
            if let Some(param) = self.param_in_scope(name) {
                if matches!(&param, Ty::Param(q) if q.pack) {
                    self.error_help(
                        codes::BAD_PACK_USE,
                        span,
                        format!("`{name}` is a pack, not a type"),
                        "a pack written as one type",
                        format!(
                            "a pack stands for several types: write `..{name}` where several \
                             may go, `(..{name})` or `fn(..{name})`, or take its values as \
                             `args: ..{name}` (spec §8.7)"
                        ),
                    );
                    return Ty::Error;
                }
                return param;
            }
            if let Some(builtin) = builtin_type(name) {
                return builtin;
            }
            if let Some(sym) = self.res.lookup_in_file(self.module, self.file, name) {
                return self.named_or_error(sym, first, span);
            }
            // In scope everywhere, as a built-in type's name is, though `std` declares it.
            if name == "Error" {
                return self.error_ty();
            }
            return self.not_a_type(p, span);
        }

        // `T::Item`, and `C::Iter::Item` through a projection's own bounds (spec §8.5).
        if let Some(param) = self.param_in_scope(name) {
            let mut on = param;
            for seg in &p.segments[1..] {
                on = self.project_named(on, &seg.name, span);
            }
            return on;
        }

        // `module::Type`, and `header::ns::Type` for a C++ namespace, which the path walks
        // through one segment at a time (spec §15.2).
        // And `rl::shapes::Rectangle` through a public dependency (spec §3.2). A path may
        // also start at a namespace named bare, by a dependency's `namespaces` or an
        // opened header: `ImGui::Style` (spec §15.2).
        let bare_namespace = || {
            self.res
                .lookup_in_file(self.module, self.file, name)
                .is_some_and(|s| self.res.symbol(s).kind == SymbolKind::Namespace)
        };
        if self.res.module_alias(self.file, name).is_some() || bare_namespace() {
            let names: Vec<&str> = p.segments.iter().map(|s| s.name.name.as_str()).collect();
            let Some((sym, used)) = self.res.path_item(self.module, self.file, &names) else {
                return Ty::Error;
            };
            // A namespace the path stopped inside is not a type.
            if used != names.len() || self.res.symbol(sym).kind == SymbolKind::Namespace {
                return self.not_a_type(p, span);
            }
            return self.named_or_error(sym, &p.segments[used - 1], span);
        }
        self.not_a_type(p, span)
    }

    /// Whether nothing has said yet what is wrong at `span`. A name that resolves to nothing,
    /// or that an import which failed would have given, is told by name resolution, and one
    /// mistake is one error (invariant 6), so nothing is added to a program it refused.
    pub(crate) fn untold(&self, span: Span) -> bool {
        !self.res.diagnostics.has_errors()
            && !self.diags.iter().any(|d| {
                d.severity == dz_diag::Severity::Error
                    && d.primary_span().is_some_and(|(f, s)| {
                        f == self.file && s.start < span.end && span.start < s.end
                    })
            })
    }

    /// A path to something that is not a type, where one is written: a parameter's name, `m: n`,
    /// a variant, `m: Kind::A`, a method or a namespace (spec §3.3, T-0839). It was an error no
    /// one was told of, until the backend met it.
    fn not_a_type(&mut self, p: &Path, span: Span) -> Ty {
        if !self.untold(span) {
            return Ty::Error;
        }
        let names: Vec<&str> = p.segments.iter().map(|s| s.name.name.as_str()).collect();
        let shown = names.join("::");
        let found = self.res.path_item(self.module, self.file, &names);
        let member = found.filter(|(_, used)| *used < names.len()).map(|(sym, used)| {
            let s = self.res.symbol(sym);
            (names[..used].join("::"), s.kind, s.member(names[used]).map(|m| m.sort))
        });
        let (what, help) = match &member {
            Some((owner, _, Some(dz_resolve::MemberSort::Variant))) => (
                format!("`{shown}` is a variant, not a type"),
                format!("a variant is one value of its type: write `{owner}`"),
            ),
            Some((owner, _, Some(_))) => (
                format!("`{shown}` is a member of `{owner}`, not a type"),
                "a type is named here: a struct, a union, an enum or a built-in one".to_owned(),
            ),
            _ if found.is_some() => (
                format!("`{shown}` is not a type"),
                "a type is named here: a struct, a union, an enum or a built-in one".to_owned(),
            ),
            _ => (
                format!("`{shown}` is a value, not a type"),
                "write the type itself; to have the same one twice, make the function generic, \
                 `fn f<T>(a: T, b: T)` (spec §8.1)"
                    .to_owned(),
            ),
        };
        self.error_help(codes::TYPE_MISMATCH, span, what, "not a type", help);
        Ty::Error
    }

    /// `on::name`: an associated type of a type nobody has chosen yet, from whichever of its
    /// bounds declares it — `T::Item` for a `T: Iterate` (spec §8.5).
    ///
    /// Supertraits count, as they do for a bound's methods. Two bounds that both declare
    /// `name` are ambiguous rather than resolved by order: a `T: Mul<f32> + Mul<Vec2>` has
    /// an `Output` for each, and nothing in `T::Output` says which.
    pub(crate) fn project_named(&mut self, on: Ty, name: &Ident, span: Span) -> Ty {
        if on.is_error() {
            return Ty::Error;
        }
        let shown = self.name_of(&on);
        let bounds = self.table.abstract_bounds(&on);
        let mut found: Vec<TraitRef> = Vec::new();
        for r in self.table.trait_closure(&bounds, &on) {
            let declares =
                self.table.assoc_params(r.trait_sym).iter().any(|(n, _)| *n == name.name);
            if declares && !found.iter().any(|x| x.trait_sym == r.trait_sym && x.args == r.args) {
                found.push(r);
            }
        }
        // In the order the bounds were written, supertraits after, so a message lists them
        // as the reader wrote them.
        let written = |r: &TraitRef| {
            bounds
                .iter()
                .position(|b| b.trait_sym == r.trait_sym && b.args == r.args)
                .unwrap_or(bounds.len())
        };
        found.sort_by_key(written);
        let n = &name.name;
        match found.len() {
            1 => {
                let r = found.remove(0);
                Ty::Assoc(Rc::new(ty::Proj {
                    on,
                    trait_sym: r.trait_sym,
                    trait_args: r.args,
                    name: Rc::from(n.as_str()),
                }))
            }
            0 => {
                let help = if n == "Target" && matches!(&on, Ty::Param(_)) {
                    format!(
                        "`Target` is the type a reference points at, which a `ref` parameter \
                         has: write `ref {shown}`, which then takes only a `&T` or a `&mut T` \
                         (spec §22.8)"
                    )
                } else if bounds.is_empty() {
                    format!(
                        "`{shown}` has no bounds, so it has no associated types — bound it by \
                         a trait that declares `type {n}` (spec §8.5)"
                    )
                } else {
                    format!(
                        "an associated type comes from a bound: none of `{shown}`'s declares \
                         `type {n}` (spec §8.5)"
                    )
                };
                self.error_help(
                    codes::NO_ASSOC_TYPE,
                    span,
                    format!("`{shown}` has no associated type `{n}`"),
                    "no bound declares it",
                    help,
                );
                Ty::Error
            }
            _ => {
                let traits: Vec<String> = found
                    .iter()
                    .map(|r| self.name_of(&Ty::Named { sym: r.trait_sym, args: r.args.clone() }))
                    .collect();
                self.error_help(
                    codes::AMBIGUOUS_ASSOC_TYPE,
                    span,
                    format!("`{shown}::{n}` could be the `{n}` of `{}`", traits.join("` or `")),
                    "ambiguous associated type",
                    format!(
                        "each of those implementations chooses its own `{n}`; bound `{shown}` \
                         by only one trait that declares it (spec §8.5, §18.29)"
                    ),
                );
                Ty::Error
            }
        }
    }

    /// Lower a written type-argument list against what the declaration expects (spec §8.1).
    ///
    /// A wrong count yields the parameters' own count of `Ty::Error`s rather than the
    /// written arguments, so that everything downstream still sees a well-formed
    /// instantiation and the one mistake produces one diagnostic.
    fn type_args(&mut self, sym: SymbolId, seg: &PathSegment) -> Vec<Ty> {
        let wanted = self.table.type_params(sym).len();
        let handle = self.is_prelude_handle(sym);
        // An imported handle's arguments, `lib::std::vector<lib::std::string>`, only name
        // types: nothing holds a value of one, so a handle is a fine argument (D-0150).
        let named_only = self.table.is_opaque(&Ty::plain(sym));
        let args: Vec<Ty> = seg
            .generics
            .iter()
            .map(|t| match &t.kind {
                TypeKind::Expand(inner, per) => self.lower_expansion(inner, per.as_deref(), t.span),
                _ if named_only => self.lower_type_inner(t),
                _ => self.lower_checked_type(t, handle),
            })
            .collect();
        // A pack takes every argument after the fixed ones, as the tuple of them, so a
        // `Query<i32, f64>` is a `Query` of one argument, `(i32, f64)` (spec §8.7).
        let pack = self.table.type_params(sym).last().is_some_and(|d| d.param.pack);
        if pack && !args.is_empty() && args.len() + 1 >= wanted {
            let fixed = wanted - 1;
            let params: Vec<ParamDef> = self.table.type_params(sym).to_vec();
            for ((def, arg), written) in params.iter().zip(&args).zip(&seg.generics).take(fixed) {
                self.check_view_arg(sym, def, arg, written.span);
            }
            let mut grouped = args[..fixed].to_vec();
            grouped.push(Ty::Tuple(args[fixed..].to_vec()));
            return grouped;
        }
        if args.len() == wanted {
            let params: Vec<ParamDef> = self.table.type_params(sym).to_vec();
            for ((def, arg), written) in params.iter().zip(&args).zip(&seg.generics) {
                self.check_view_arg(sym, def, arg, written.span);
            }
            return args;
        }
        let name = self.res.symbol(sym).name.clone();

        // A bare `Buffer` *inside* `Buffer<T>` means `Buffer<T>` — its own parameters are
        // in scope, and writing them out again would be noise. `Self` is the other
        // spelling of the same thing.
        if args.is_empty() {
            let own: Vec<ParamDef> = self.table.type_params(sym).to_vec();
            if own.iter().all(|p| self.param_in_scope(p.name()) == Some(Ty::Param(p.param.clone())))
            {
                return own.iter().map(ParamDef::as_arg).collect();
            }
            self.error_help(
                codes::WRONG_TYPE_ARG_COUNT,
                seg.span,
                format!("`{name}` needs type arguments"),
                format!("expected {wanted}, found none"),
                format!(
                    "write `{name}<{}>` (spec §8.1)",
                    own.iter().map(|p| p.name()).collect::<Vec<_>>().join(", ")
                ),
            );
            return vec![Ty::Error; wanted];
        }

        let got = args.len();
        self.error_help(
            codes::WRONG_TYPE_ARG_COUNT,
            seg.span,
            format!(
                "`{name}` takes {wanted} type {}, but {got} {} given",
                plural(wanted, "argument"),
                if got == 1 { "was" } else { "were" }
            ),
            format!("expected {wanted}, found {got}"),
            format!("`{name}` is declared with {wanted} type {}", plural(wanted, "parameter")),
        );
        vec![Ty::Error; wanted]
    }

    /// Each variant of `owner` has a name of its own (spec §7.4, §7.5, T-0835).
    fn variants_named_once(&mut self, owner: SymbolId, variants: &[VariantSig]) {
        for (i, v) in variants.iter().enumerate() {
            let Some(first) = variants[..i].iter().find(|x| x.name == v.name) else { continue };
            let shown = self.res.symbol(owner).name.clone();
            self.diags.push(
                Diagnostic::error(
                    codes::DUPLICATE_DEFINITION,
                    format!("`{shown}` has two variants named `{}`", v.name),
                )
                .at(self.file, v.span, "declared again here")
                .with_secondary(self.file, first.span, "first declared here")
                .with_help("each variant has a name of its own; remove or rename one"),
            );
        }
    }

    /// A constant, function or variant with the name of `other`, another of them in `owner`:
    /// each is reached as `owner::name`, which would name either (spec §7.3, §7.5, T-0835).
    fn member_named_twice(&mut self, owner: SymbolId, name: &str, span: Span, other: &str) {
        let shown = self.res.symbol(owner).name.clone();
        self.error_help(
            codes::DUPLICATE_DEFINITION,
            span,
            format!("`{shown}::{name}` is declared twice"),
            format!("the name of {other} of the same type"),
            format!(
                "a type's constants, functions and variants are all reached as \
                 `{shown}::name`, so each has a name of its own; rename one (spec §7.3)"
            ),
        );
    }

    /// A field and a function member of one type with the same name (spec §7.3, T-0205):
    /// `what` is the second, at `span`, and `other` what it clashes with.
    fn field_method_clash(&mut self, name: &str, span: Span, what: &str, other: &str) {
        self.error_help(
            codes::FIELD_METHOD_SAME_NAME,
            span,
            format!("{what} `{name}` has the name of {other}"),
            format!("a second `{name}` in one type"),
            format!(
                "a field and a method may not share a name: inside a method a bare `{name}` \
                 would name either; rename one, a getter `{name}()` say to `get_{name}()` or \
                 the field to `m_{name}` (spec §7.3)"
            ),
        );
    }

    /// A view stored where it may outlive what it views (spec §6.7, D-0093): `place` is
    /// what holds it, "a static" or "a union's payload".
    fn check_view_storage(&mut self, ty: &Ty, span: Span, place: &str) {
        if !self.table.stored_as_view(ty) {
            return;
        }
        let shown = self.name_of(ty);
        self.error_help(
            codes::REF_IN_FIELD,
            span,
            format!("{place} cannot hold `{shown}`, which {}", self.table.stored_view_word(ty)),
            "a view lives only where a reference does",
            "a view lives in a local, a parameter or a result; keep it there, or store what \
             it views (spec §6.7)",
        );
    }

    /// A view given to a type parameter that is not `view` (spec §6.7, D-0093): a container's
    /// element, a `Box`'s contents, a plain generic's argument. `owner` declares `def`.
    pub(crate) fn check_view_arg(&mut self, owner: SymbolId, def: &ParamDef, arg: &Ty, span: Span) {
        if def.param.view || !self.table.stored_as_view(arg) {
            return;
        }
        // A trait's argument stores nothing: `ImplicitAs<&str>` names a conversion, and
        // `Div<&str>` an operand (D-0093, point 7).
        if self.res.symbol(owner).kind == SymbolKind::Trait {
            return;
        }
        let shown = self.name_of(arg);
        let name = self.res.symbol(owner).name.clone();
        let p = def.name();
        self.error_help(
            codes::REF_IN_FIELD,
            span,
            format!(
                "`{shown}` {}, and `{name}`'s `{p}` is not a `view` parameter",
                self.table.stored_view_word(arg)
            ),
            if self.table.placed_as_view(arg) {
                "a view given where it could be stored"
            } else {
                "a reference given where it could be stored"
            },
            format!(
                "a view lives only where a reference does, never in another value's field or \
                 a plain type argument; keep it in a local, or declare the parameter `view {p}` \
                 where `{name}` only passes it on or holds it as `List` does (spec §6.7)"
            ),
        );
    }

    /// Lower `Name<A, B>` once the declaration it names is known.
    fn named_or_error(&mut self, sym: SymbolId, seg: &PathSegment, span: Span) -> Ty {
        match self.res.symbol(sym).kind {
            SymbolKind::Struct | SymbolKind::Union | SymbolKind::Enum | SymbolKind::Trait => {
                let args = self.type_args(sym, seg);
                Ty::Named { sym, args }
            }
            SymbolKind::TypeAlias => match self.table.get(sym) {
                Some(ItemSig::TypeAlias(ty)) => ty.clone(),
                _ => Ty::Error,
            },
            other => {
                let name = self.res.symbol(sym).name.clone();
                self.error(
                    codes::TYPE_MISMATCH,
                    span,
                    format!("`{name}` is {} and cannot be used as a type", other.describe_a()),
                    "not a type",
                );
                Ty::Error
            }
        }
    }

    // --- signature collection ---------------------------------------------

    /// Pass 0: what names are types — one declaration's generic parameters, and the
    /// associated types a trait names but does not choose (spec §8.1, §8.5).
    ///
    /// A *method*'s own parameters are not done here. They are allocated with its
    /// signature, which is safe because nothing can name them before that signature
    /// exists — unlike a type's, which any other declaration may instantiate.
    ///
    /// **A trait's associated type is a generic parameter in disguise.** Inside the trait,
    /// `Item` is a type nobody has chosen yet, exactly like `T` inside `Buffer<T>`; the only
    /// difference is who chooses it later (§8.5). Modelling it as a `Ty::Param` means the
    /// bound checking, substitution and diagnostics built for parameters all apply to it
    /// unchanged.
    fn collect_type_params(&mut self, item: &Item) {
        // `impl World { … }`: its methods were joined to the struct, whose parameters they
        // use (spec §7.3, D-0139).
        if matches!(&item.kind, ItemKind::Impl(i) if i.inherent) {
            return;
        }
        if let ItemKind::Impl(i) = &item.kind {
            let defs = self.declare_params(&i.generics);
            self.impl_params.insert(impls::impl_key(self.file, item, i), defs);
            return;
        }
        let Some(sym) = self.symbol_of(item) else { return };
        // Constants are recorded here too: an array length in any signature may name one,
        // and signatures come two passes later.
        if let ItemKind::Const(c) = &item.kind {
            self.consts.insert(sym, (c.clone(), self.module, self.file));
            return;
        }
        let generics = match &item.kind {
            ItemKind::Struct(s) => &s.generics,
            ItemKind::Trait(t) => &t.generics,
            ItemKind::Union(u) => &u.generics,
            ItemKind::Fn(f) => &f.generics,
            _ => return,
        };
        // Known before any field or signature is read, since any of them may name the type
        // (spec §6.7).
        if let ItemKind::Struct(s) = &item.kind {
            if s.is_view {
                self.table.view_structs.insert(sym);
            }
        }
        // A `view` parameter may be given a view, so only something placed as a reference
        // may hold one: a `view struct`, a function, whose parameters are references'
        // places already, or a struct that is a view exactly when its `view` parameter is
        // given one, `List<view T>` (spec §6.7, T-0313).
        let holder = match &item.kind {
            ItemKind::Trait(t) => Some(("trait", t.name.name.as_str())),
            ItemKind::Union(u) => Some(("union", u.name.name.as_str())),
            _ => None,
        };
        if let Some((what, name)) = holder {
            for p in generics.params.iter().filter(|p| p.is_view) {
                let help = if what == "struct" {
                    format!(
                        "declare it `view struct {name}`, which is placed as a reference is, or \
                         drop `view` if `{}` is never given one (spec §6.7)",
                        p.name.name
                    )
                } else {
                    format!(
                        "only a function, an `impl` or a `view struct` takes a `view` \
                         parameter, and a {what} is none of them (spec §6.7)"
                    )
                };
                self.error_help(
                    codes::REF_IN_FIELD,
                    p.span,
                    format!("`{}` is a `view` parameter, so `{name}` may hold a view", p.name.name),
                    "may be given a view",
                    help,
                );
            }
        }
        if !generics.is_empty() {
            let params = self.declare_params(generics);
            self.table.type_params.insert(sym, params);
        }
        if let ItemKind::Trait(t) = &item.kind {
            let mut assoc = Vec::new();
            for m in &t.items {
                let MemberKind::TypeAlias { is_view, name, ty, .. } = &m.kind else { continue };
                // `type Item = X` on a trait chooses it for every implementer, so it is an
                // alias rather than a parameter and needs no id.
                if ty.is_some() {
                    continue;
                }
                let id = self.next_param;
                self.next_param += 1;
                assoc.push((
                    name.name.clone(),
                    ty::Param {
                        name: Rc::from(name.name.as_str()),
                        id,
                        view: *is_view,
                        pack: false,
                        reference: false,
                        bounds: None,
                    },
                ));
            }
            if !assoc.is_empty() {
                self.table.assoc_params.insert(sym, assoc);
            }
        }
    }

    /// Pass 2b: resolve `struct Button : UiElement` to the base's symbol (spec §7.3, 18.32).
    ///
    /// Only the link is made here; the base's fields are copied in afterwards by
    /// [`Ctx::flatten_bases`], which needs every link to exist first so it can work
    /// parent-first and notice a cycle instead of recursing into one.
    fn collect_base(&mut self, item: &Item) {
        let ItemKind::Struct(s) = &item.kind else { return };
        let Some(base) = &s.base else { return };
        let Some(sym) = self.symbol_of(item) else { return };

        // A base is a plain type path, so this is `lower_type`'s work — but the errors it
        // would give ("not a type") are not the ones to give here.
        self.push_declared_params(sym);
        let ty = self.lower_path_type(base, base.span);
        self.pop_params();

        // A generic base is one instance of it, `Panel<i32>` — or, in a generic derived
        // type, one in terms of its own parameters, `Panel<T>` (T-0035). `: Panel` with no
        // arguments has been reported by the lowering, as DZ0534, and comes back an error.
        let (base_sym, base_args) = match &ty {
            Ty::Error => return,
            Ty::Named { sym: b, args } => (*b, args.clone()),
            other => {
                let shown = self.name_of(other);
                self.error_help(
                    codes::BAD_BASE,
                    base.span,
                    format!("`{shown}` cannot be a base"),
                    "not a struct",
                    "`: Base` names one struct to inherit from; a trait is implemented \
                     with `impl Trait for Type { … }` instead (spec §7.3, §7.6)",
                );
                return;
            }
        };

        let kind = self.res.symbol(base_sym).kind;
        let name = self.res.symbol(base_sym).name.clone();
        if base_sym == sym {
            self.error_help(
                codes::BAD_BASE,
                base.span,
                format!("`{name}` cannot inherit from itself"),
                "its own base",
                "a struct that contained itself would have no size (spec §7.3)",
            );
            return;
        }
        if !matches!(self.table.get(base_sym), Some(ItemSig::Struct(_)))
            || kind != SymbolKind::Struct
        {
            let what = match kind {
                SymbolKind::Trait => {
                    "a trait is implemented, not inherited from: write \
                                      `impl Trait for Type { … }` (spec §7.6)"
                }
                SymbolKind::Union => "a union is a sum type; inherit from a struct (§7.5)",
                SymbolKind::Enum => "an enum is a named integer; inherit from a struct (§7.4)",
                _ => "`: Base` names one struct to inherit from (spec §7.3)",
            };
            self.error_help(
                codes::BAD_BASE,
                base.span,
                format!("`{name}` is not a struct"),
                "not a struct",
                what,
            );
            return;
        }
        // A Dazzle struct does not inherit a C++ class (D-0148): a library's virtual
        // functions are implemented in C++ the program writes, which forwards each to a
        // Dazzle function, and the help writes that class to start from.
        if let Some(f) = self.ws.module(self.res.symbol(base_sym).module).foreign.as_ref() {
            let cpp = self.res.cpp_path(base_sym).unwrap_or_default();
            let help = match f.header.forwarders.get(cpp) {
                Some(class) => format!(
                    "write a C++ class of your own that implements it and calls a Dazzle \
                     function from each virtual function, in a C++ file the recipe's \
                     `sources` build, and import a function that makes one (spec §15.6, \
                     D-0148); to start from:\n    {}",
                    class.replace('\n', "\n    ")
                ),
                None => "derive from it in C++, in a file the recipe's `sources` build, and \
                         import that class (spec §15.6, D-0148)"
                    .to_owned(),
            };
            self.error_help(
                codes::BAD_BASE,
                base.span,
                format!("`{name}` is a C++ class, and a Dazzle struct does not inherit one"),
                "a C++ base",
                help,
            );
            return;
        }
        if let Some(ItemSig::Struct(sig)) = self.table.sigs.get_mut(&sym) {
            sig.base = Some(base_sym);
            sig.base_args = base_args;
        }
    }

    /// Pass 2c: copy each base's fields into the types that inherit them (18.32).
    ///
    /// The base's fields come first and the type's own follow, so a field index means the
    /// same thing everywhere and a `&Derived` is a `&Base` at offset zero. Walking
    /// parent-first is what lets a chain of three work from one pass: by the time a type
    /// is flattened its base already holds *its* base's fields.
    ///
    /// Only the types of the layer being checked: an earlier layer's are flattened already,
    /// and doing one again would give it its base's fields twice.
    fn flatten_bases(&mut self, in_layer: &dyn Fn(ModuleId) -> bool) {
        let res = self.res;
        let (with_base, earlier): (Vec<SymbolId>, Vec<SymbolId>) = self
            .table
            .sigs
            .iter()
            .filter_map(|(sym, sig)| match sig {
                ItemSig::Struct(s) if s.base.is_some() => Some(*sym),
                _ => None,
            })
            .partition(|s| in_layer(res.symbol(*s).module));

        // Deterministic order: the map's iteration order is not, and a cycle's diagnostic
        // must land on the same struct every run.
        let mut with_base = with_base;
        with_base.sort_by_key(|s| s.0);

        let mut done: HashSet<SymbolId> = earlier.into_iter().collect();
        for sym in with_base {
            self.flatten_one(sym, &mut done, &mut Vec::new());
        }
    }

    /// Flatten one type, its bases first. `chain` is the path taken to get here, which is
    /// how a cycle is caught and named.
    fn flatten_one(
        &mut self,
        sym: SymbolId,
        done: &mut HashSet<SymbolId>,
        chain: &mut Vec<SymbolId>,
    ) {
        if done.contains(&sym) {
            return;
        }
        let (base, base_args) = match self.table.get(sym) {
            Some(ItemSig::Struct(s)) => (s.base, s.base_args.clone()),
            _ => return,
        };
        let Some(base) = base else {
            done.insert(sym);
            return;
        };
        if chain.contains(&sym) {
            // Break the link before reporting, so nothing downstream can walk the cycle.
            if let Some(ItemSig::Struct(s)) = self.table.sigs.get_mut(&sym) {
                s.base = None;
            }
            let names: Vec<String> = chain
                .iter()
                .chain(std::iter::once(&sym))
                .map(|s| self.res.symbol(*s).name.clone())
                .collect();
            let span = self.res.symbol(sym).span;
            let file = self.res.symbol(sym).file;
            self.diags.push(
                dz_diag::Diagnostic::error(
                    codes::BAD_BASE,
                    format!("`{}` inherits from itself", names.last().cloned().unwrap_or_default()),
                )
                .at(file, span, "this base chain comes back round")
                .with_help(format!(
                    "the chain is {} — a struct cannot contain itself (spec §7.3)",
                    names.join(" : ")
                )),
            );
            done.insert(sym);
            return;
        }
        chain.push(sym);
        self.flatten_one(base, done, chain);
        chain.pop();

        // The base may have lost its link to a cycle just above.
        let Some(ItemSig::Struct(base_sig)) = self.table.get(base) else {
            done.insert(sym);
            return;
        };
        // A generic base's fields are this type's at the base's arguments: `Panel<T>`'s
        // `value: T` is `value: i32` in `Button : Panel<i32>` (T-0035).
        let map: HashMap<u32, Ty> = self
            .table
            .type_params(base)
            .iter()
            .map(|p| p.param.id)
            .zip(base_args.iter().cloned())
            .collect();
        let base_fields: Vec<FieldSig> = base_sig
            .fields
            .iter()
            .map(|f| FieldSig {
                declared_in: Some(f.declared_in.unwrap_or(base)),
                ty: ty::substitute(&f.ty, &map),
                ..f.clone()
            })
            .collect();
        let base_polymorphic = base_sig.polymorphic;

        // A field redeclared in the derived type is an error, not a hiding: two fields of
        // one name in one type would make `self.x` mean two things (spec §7.3).
        let own: Vec<(String, Span)> = match self.table.get(sym) {
            Some(ItemSig::Struct(s)) => s.fields.iter().map(|f| (f.name.clone(), f.span)).collect(),
            _ => Vec::new(),
        };
        for (name, span) in &own {
            if let Some(b) = base_fields.iter().find(|f| &f.name == name) {
                let base_name = self.res.symbol(base).name.clone();
                let decl_in = b.declared_in.unwrap_or(base);
                let file = self.res.symbol(sym).file;
                self.diags.push(
                    dz_diag::Diagnostic::error(
                        codes::SHADOWS_BASE_MEMBER,
                        format!("field `{name}` is already inherited from `{base_name}`"),
                    )
                    .at(file, *span, "redeclared here")
                    .with_label(dz_diag::Label::secondary(
                        self.res.symbol(decl_in).file,
                        b.span,
                        "inherited from here",
                    ))
                    .with_help(
                        "a name means one thing in a type, whichever declaration it came \
                         from — rename this field, or drop it and use the base's (spec §7.3)"
                            .to_owned(),
                    ),
                );
            }
        }

        // Nor may a field and a method share a name across the chain, one inherited and the
        // other this type's own (T-0205): a bare name in a method would mean either.
        let mut base_methods: Vec<String> = Vec::new();
        let mut up = Some(base);
        while let Some(b) = up {
            let Some(ItemSig::Struct(s)) = self.table.get(b) else { break };
            base_methods.extend(s.overloads.keys().cloned());
            up = s.base;
        }
        // In declaration order, so the diagnostics are too; a second method of one name is
        // keyed `name#1` and was told already, by its first.
        let own_methods: Vec<(String, Span, Option<FileId>)> = match self.table.get(sym) {
            Some(ItemSig::Struct(s)) => s
                .method_keys
                .iter()
                .filter(|k| !k.contains('#'))
                .filter_map(|k| {
                    Some((k.clone(), s.methods.get(k)?.span, s.method_files.get(k).copied()))
                })
                .collect(),
            _ => Vec::new(),
        };
        let base_name = self.res.symbol(base).name.clone();
        let saved_file = std::mem::replace(&mut self.file, self.res.symbol(sym).file);
        for (name, span, file) in &own_methods {
            if base_fields.iter().any(|f| &f.name == name) {
                let other = format!("a field inherited from `{base_name}`");
                let written = file.unwrap_or(self.file);
                let here = std::mem::replace(&mut self.file, written);
                self.field_method_clash(name, *span, "method", &other);
                self.file = here;
            }
        }
        for (name, span) in &own {
            if base_methods.contains(name) {
                let other = format!("a method inherited from `{base_name}`");
                self.field_method_clash(name, *span, "field", &other);
            }
        }
        self.file = saved_file;

        if let Some(ItemSig::Struct(s)) = self.table.sigs.get_mut(&sym) {
            s.inherited = base_fields.len();
            let mut fields = base_fields;
            fields.append(&mut s.fields);
            s.fields = fields;
            s.polymorphic = s.polymorphic || base_polymorphic;
        }
        done.insert(sym);
    }

    /// Pass 1: bounds and trait lists (spec §7.6, §8.1).
    ///
    /// Separate from pass 0 because `struct Vec3 : Mul<f32>` has to check its argument
    /// count against `Mul`'s parameter list, and `Mul` may be declared afterwards.
    fn collect_trait_refs(&mut self, item: &Item) {
        if matches!(&item.kind, ItemKind::Impl(i) if i.inherent) {
            return;
        }
        if let ItemKind::Impl(i) = &item.kind {
            self.impl_header(item, i);
            return;
        }
        let Some(sym) = self.symbol_of(item) else { return };
        let traits = match &item.kind {
            ItemKind::Trait(t) => t.supertraits.as_slice(),
            _ => &[][..],
        };

        // A parameter's bounds are resolved here for the same reason, and the parameters
        // themselves already exist, so this fills them in rather than reallocating.
        let generics = match &item.kind {
            ItemKind::Struct(s) => Some(&s.generics),
            ItemKind::Trait(t) => Some(&t.generics),
            ItemKind::Union(u) => Some(&u.generics),
            ItemKind::Fn(f) => Some(&f.generics),
            _ => None,
        };
        if let Some(g) = generics {
            self.push_declared_params(sym);
            self.resolve_param_bounds(sym, g);
            self.pop_params();
        }

        // Associated types, before any signature: a method may return one and be written
        // above it, and order never matters inside a declaration (spec §8.5).
        let members = match &item.kind {
            ItemKind::Struct(s) => Some(s.members.as_slice()),
            ItemKind::Trait(t) => Some(t.items.as_slice()),
            _ => None,
        };
        if let Some(members) = members {
            self.push_declared_params(sym);
            let decls = self.collect_assoc_types(members);
            self.pop_params();
            // Inside the trait's own default bodies an associated type is a parameter, and
            // what it may do is what its declaration bounds it by: `type Iter : Iterate`
            // makes `Iter` an iterator there, as `C::Iter` is one outside (spec §8.5).
            let params = self.table.assoc_params(sym).to_vec();
            for (name, param) in params {
                let Some(decl) = decls.iter().find(|d| d.name == name) else { continue };
                let me = Ty::Param(param.clone());
                let bounds: Vec<TraitRef> = decl
                    .bounds
                    .iter()
                    .map(|b| TraitRef {
                        trait_sym: b.trait_sym,
                        args: b
                            .args
                            .iter()
                            .map(|a| ty::substitute_with(a, &HashMap::new(), Some(&me)))
                            .collect(),
                        span: b.span,
                    })
                    .collect();
                if !bounds.is_empty() {
                    self.table.param_bounds.insert(param.id, bounds);
                }
            }
            if !decls.is_empty() {
                self.table.assoc_decls.insert(sym, decls);
            }
        }

        if !traits.is_empty() {
            self.push_declared_params(sym);
            // A supertrait obliges the eventual implementer, so it is applied to `Self`:
            // `trait Ord : Eq` means every `Ord` is also an `Eq`.
            let self_ty = Ty::SelfTy;
            let resolved: Vec<TraitRef> =
                traits.iter().filter_map(|t| self.trait_bound(t, &self_ty)).collect();
            self.pop_params();
            self.table.declared_traits.insert(sym, resolved);
        }
    }

    /// One declaration's associated types (spec §8.5).
    pub(crate) fn collect_assoc_types(&mut self, members: &[Member]) -> Vec<AssocType> {
        let mut out: Vec<AssocType> = Vec::new();
        for m in members {
            let MemberKind::TypeAlias { is_view, name, bounds, ty } = &m.kind else { continue };
            if out.iter().any(|a| a.name == name.name) {
                let n = name.name.clone();
                self.error(
                    codes::DUPLICATE_FIELD,
                    name.span,
                    format!("associated type `{n}` is declared twice"),
                    "duplicate associated type",
                );
            }
            // A bound is on whatever the implementer chooses, so `Self` in it means that
            // implementer: `type Item : Format`.
            let bounds = bounds.iter().filter_map(|b| self.trait_bound(b, &Ty::SelfTy)).collect();
            out.push(AssocType {
                name: name.name.clone(),
                ty: ty.as_ref().map(|t| self.lower_type(t)),
                bounds,
                span: name.span,
                is_view: *is_view,
            });
        }
        out
    }

    /// The bounds a parameter is declared with, applied to `on`. `ref A` is bound by
    /// `Reference` without saying so, which gives it `A::Target` and makes every use check
    /// that it was given a reference (spec §22.8).
    pub(crate) fn param_bounds(&mut self, p: &dz_ast::GenericParam, on: &Ty) -> Vec<TraitRef> {
        let mut bounds: Vec<TraitRef> =
            p.bounds.iter().filter_map(|b| self.trait_bound(b, on)).collect();
        if let (true, Some(trait_sym)) = (p.is_ref, self.table.reference_trait) {
            bounds.insert(0, TraitRef { trait_sym, args: Vec::new(), span: p.name.span });
        }
        bounds
    }

    /// Fill in the bounds and defaults of parameters pass 0 allocated.
    fn resolve_param_bounds(&mut self, sym: SymbolId, g: &Generics) {
        let mut defs = self.table.type_params.get(&sym).cloned().unwrap_or_default();
        for (def, p) in defs.iter_mut().zip(&g.params) {
            // A bound on `T` is applied to `T` itself, so `T: Mul` means `T: Mul<T>`.
            let self_ty = Ty::Param(def.param.clone());
            def.bounds = self.param_bounds(p, &self_ty);
            def.default = p.default.as_ref().map(|t| self.lower_type(t));
            self.table.param_bounds.insert(def.param.id, def.bounds.clone());
        }
        self.table.type_params.insert(sym, defs);
    }

    /// The struct a bare union variant carries. A bare variant always names one; a variant
    /// with no payload is written `Point {}`, so a misspelt or missing struct is an error
    /// rather than a silently empty variant (spec §7.5, 18.45).
    fn carried_struct(&mut self, v: &dz_ast::Variant) -> Option<SymbolId> {
        let name = v.name.name.as_str();
        let found = if self.param_in_scope(name).is_some() || builtin_type(name).is_some() {
            None
        } else {
            self.res.lookup_in_file(self.module, self.file, name)
        };
        let help = format!(
            "a variant with no payload is written `{name} {{}}`; a bare `{name}` carries the \
             struct of that name (spec §7.5)"
        );
        let Some(sym) = found else {
            self.error_help(
                codes::BAD_VARIANT,
                v.name.span,
                format!("no struct named `{name}` for this variant to carry"),
                "not a struct in scope",
                help,
            );
            return None;
        };
        let symbol = self.res.symbol(sym);
        if symbol.kind != SymbolKind::Struct {
            let what = symbol.kind.describe();
            self.error_help(
                codes::BAD_VARIANT,
                v.name.span,
                format!("`{name}` is a {what}, so a variant cannot carry it"),
                format!("names a {what}"),
                help,
            );
            return None;
        }
        // A bare name has nowhere to write type arguments.
        if !self.table.type_params(sym).is_empty() {
            self.error_help(
                codes::BAD_VARIANT,
                v.name.span,
                format!("`{name}` is generic, so a bare variant cannot carry it"),
                "needs type arguments",
                format!(
                    "declare the payload as fields — `{name} {{ value: {name}<…> }}` (spec §7.5)"
                ),
            );
            return None;
        }
        Some(sym)
    }

    fn collect_item(&mut self, item: &Item) {
        if matches!(&item.kind, ItemKind::Impl(i) if i.inherent) {
            return;
        }
        if let ItemKind::Impl(i) = &item.kind {
            self.impl_methods(item, i);
            return;
        }
        let Some(sym) = self.symbol_of(item) else {
            return;
        };
        match &item.kind {
            // Removed by the driver before this phase (spec §12.10).
            ItemKind::CfgIf(_) => {}
            ItemKind::Struct(s) => {
                // A type's parameters are in scope for every one of its members (§8.1).
                self.push_declared_params(sym);
                let sig = self.collect_struct(sym, &s.members);
                self.table.sigs.insert(sym, ItemSig::Struct(sig));
                self.pop_params();
            }
            ItemKind::Trait(t) => {
                if item.attrs.iter().any(|a| a.name.name == "not_inherited") {
                    self.table.not_inherited.insert(sym);
                }
                self.push_declared_params(sym);
                let sig = self.collect_struct(sym, &t.items);
                self.table.sigs.insert(sym, ItemSig::Trait(sig));
                self.pop_params();
            }
            ItemKind::Union(u) => {
                self.push_declared_params(sym);
                let variants: Vec<VariantSig> = u
                    .variants
                    .iter()
                    .map(|v| VariantSig {
                        name: v.name.name.clone(),
                        fields: v.fields.iter().map(|f| self.field_sig(sym, f)).collect(),
                        span: v.name.span,
                        carries: if v.has_payload { None } else { self.carried_struct(v) },
                    })
                    .collect();
                // A union is stored like any value, so its payload holds no view (§6.7).
                for (v, sig) in u.variants.iter().zip(&variants) {
                    for (f, field) in v.fields.iter().zip(&sig.fields) {
                        self.check_view_storage(&field.ty, f.ty.span, "a union's payload");
                    }
                    if let Some(carried) = sig.carries {
                        let ty = Ty::Named { sym: carried, args: Vec::new() };
                        self.check_view_storage(&ty, v.name.span, "a union's payload");
                    }
                    for (i, f) in v.fields.iter().enumerate() {
                        if v.fields[..i].iter().any(|x| x.name.name == f.name.name) {
                            self.error(
                                codes::DUPLICATE_FIELD,
                                f.name.span,
                                format!(
                                    "field `{}` of `{}` is declared twice",
                                    f.name.name, v.name.name
                                ),
                                "duplicate field",
                            );
                        }
                    }
                }
                self.variants_named_once(sym, &variants);
                let methods = self.collect_struct(sym, &u.methods);
                for v in &variants {
                    if let Some(m) = methods.methods.get(&v.name) {
                        self.member_named_twice(sym, &v.name, m.span, "a variant");
                    }
                }
                self.reserved_union_method(&methods);
                self.table.sigs.insert(sym, ItemSig::Union { variants, methods });
                self.pop_params();
            }
            ItemKind::Enum(e) => {
                let backing = match &e.backing {
                    Some(t) => match self.lower_type(t) {
                        Ty::Int(i) => i,
                        other => {
                            if !other.is_error() {
                                let shown = self.name_of(&other);
                                self.error_help(
                                    codes::TYPE_MISMATCH,
                                    t.span,
                                    format!("`{shown}` is not a valid enum backing type"),
                                    "must be an integer type",
                                    "enums are named integers (spec §7.4)",
                                );
                            }
                            IntTy::I32
                        }
                    },
                    None => IntTy::I32,
                };
                let variants: Vec<VariantSig> = e
                    .variants
                    .iter()
                    .map(|v| VariantSig {
                        name: v.name.name.clone(),
                        fields: Vec::new(),
                        span: v.name.span,
                        carries: None,
                    })
                    .collect();
                self.variants_named_once(sym, &variants);
                let values: Vec<Option<i128>> = e
                    .variants
                    .iter()
                    .map(|v| v.value.as_ref().and_then(const_int_literal))
                    .collect();
                let flags = item.attrs.iter().any(|a| a.name.name == "flags");
                if flags {
                    self.flags_variants_are_bits(e, &values);
                }
                self.table.sigs.insert(
                    sym,
                    ItemSig::Enum { backing, variants, values, foreign: false, flags },
                );
            }
            ItemKind::Fn(f) => {
                let sig = self.fn_sig(f, &item.attrs, item.vis, Some(sym));
                self.check_test_attribute(item, f, &sig, sym);
                self.check_main(f, &sig);
                self.table.sigs.insert(sym, ItemSig::Fn(sig));
            }
            ItemKind::Const(c) => {
                let ty = match &c.ty {
                    Some(t) => self.lower_type(t),
                    // Without an annotation the value decides, by what its literals and
                    // the constants it names make it — defaulted as a literal is (§2.5).
                    None => {
                        let (m, f) = (self.module, self.file);
                        self.const_value_type(&c.value, m, f, 0).defaulted()
                    }
                };
                self.table.sigs.insert(sym, ItemSig::Const(ty));
            }
            ItemKind::Static(s) => {
                let ty = self.lower_type(&s.ty);
                // A static lives for the whole program, which no view's tie does (§6.7).
                self.check_view_storage(&ty, s.ty.span, "a static");
                if item.attrs.iter().any(|a| a.name.name == "thread_local") {
                    self.table.thread_locals.insert(sym);
                }
                self.table.sigs.insert(sym, ItemSig::Static(ty));
            }
            ItemKind::Impl(_)
            | ItemKind::Macro(_)
            | ItemKind::MacroInvocation(_)
            | ItemKind::Error => {}
        }
    }

    /// `#[test] fn it_adds() { … }` and `#[bench] fn adding() { … }` (spec §19 M14, M15).
    ///
    /// Both are functions a runner calls with nothing and reads nothing back from: a test
    /// either returns or panics, and a benchmark is timed. Taking an argument would leave
    /// the runner deciding what to pass, returning a value would leave it deciding what
    /// the value meant, and a generic one has no single instance to call — so all three
    /// are refused here, where the declaration is, rather than at some later point.
    fn check_test_attribute(&mut self, item: &Item, f: &FnDecl, sig: &FnSig, sym: SymbolId) {
        let which =
            ["test", "bench"].into_iter().find(|w| item.attrs.iter().any(|a| a.name.name == *w));
        let Some(which) = which else { return };
        if item.attrs.iter().any(|a| a.name.name == "test")
            && item.attrs.iter().any(|a| a.name.name == "bench")
        {
            let name = f.name.name.clone();
            self.error_help(
                codes::BAD_TEST,
                f.name.span,
                format!("`{name}` is both a test and a benchmark"),
                "one or the other",
                "a test is run once and asked whether it passed; a benchmark is run many \
                 times and asked how long it took (spec §19 M14, M15)",
            );
            return;
        }

        // Fallibility is checked before the return type, so `!-> i32` is reported as the
        // fallible signature it is rather than as a non-void return.
        let bad = if !sig.params.is_empty() {
            Some((format!("a {which} takes no arguments"), "the runner has nothing to pass"))
        } else if sig.fallible {
            Some((
                format!("a {which} is not fallible"),
                "report the failure with `panic`, which is what a failing one does",
            ))
        } else if !matches!(sig.ret, Ty::Void) {
            Some((
                format!("a {which} returns nothing"),
                "the runner has nothing to do with a value",
            ))
        } else if !sig.generics.is_empty() {
            Some((format!("a {which} has no type parameters"), "there is no instance to run"))
        } else if f.body.is_none() {
            Some((format!("a {which} needs a body"), "there is nothing to run"))
        } else {
            None
        };

        if let Some((message, label)) = bad {
            let name = f.name.name.clone();
            let how = if which == "test" {
                "a test is `#[test] fn name() { … }`; it passes by returning and fails by \
                 panicking (spec §19 M14)"
            } else {
                "a benchmark is `#[bench] fn name() { … }`; the runner times its body over \
                 many iterations (spec §19 M15)"
            };
            self.error_help(
                codes::BAD_TEST,
                f.name.span,
                format!("`{name}` cannot be a {which}: {message}"),
                label,
                how,
            );
            return;
        }
        if which == "test" {
            self.table.tests.push(sym);
        } else {
            self.table.benches.push(sym);
        }
    }

    /// The root module's `main` is called with nothing, and has nobody to give a value to
    /// (spec §3.1, T-1000). It may fail: its error is written and the program ends with 1. A
    /// library's is called by C, which has nowhere to put an error. A `main` of any other
    /// module is a function like the rest.
    fn check_main(&mut self, f: &FnDecl, sig: &FnSig) {
        if f.name.name != "main" || self.module != self.ws.root {
            return;
        }
        let bad = if !sig.params.is_empty() {
            Some((
                "`main` takes no arguments",
                "nothing calls it with one",
                "the program's arguments are `Process::args()` (spec §14.4)",
            ))
        } else if !sig.generics.is_empty() {
            Some((
                "`main` has no type parameters",
                "there is no instance to run",
                "a program starts at `fn main()` (spec §3.1)",
            ))
        } else if sig.fallible && self.ws.module(self.ws.root).is_library() {
            Some((
                "a library's `main` cannot fail",
                "C calls it, and has nowhere to put an error",
                "handle the failure in it, or export a function C can ask whether the library \
                 is ready (spec §15.5)",
            ))
        } else if !matches!(sig.ret, Ty::Void | Ty::Error) {
            Some((
                "`main` returns nothing",
                "nothing reads what it returns",
                "write `fn main()`, or `fn main() !-> void` for one that can fail; \
                 `Process::exit(code)` ends the program with a code (spec §3.1)",
            ))
        } else {
            None
        };
        if let Some((message, label, help)) = bad {
            self.error_help(codes::BAD_TEST, f.name.span, message, label, help);
        }
    }

    /// `kind` is every union's own: `s.kind()` names the active variant (spec §7.5).
    fn reserved_union_method(&mut self, methods: &StructSig) {
        // Nothing inherits from a union, so there is nothing to dispatch to (spec §7.5).
        for m in methods.methods.values().filter(|m| m.dispatch != Dispatch::Static) {
            self.error_help(
                codes::RESERVED_UNION_METHOD,
                m.span,
                "a union's method cannot be `virtual` or `override`",
                "nothing inherits from a union",
                "remove `virtual` / `override` (spec §7.3, §7.5)",
            );
        }
        if let Some(m) = methods.methods.get("kind") {
            self.error_help(
                codes::RESERVED_UNION_METHOD,
                m.span,
                "a union cannot declare a method named `kind`",
                "every union already has `kind()`",
                "`s.kind()` names the active variant (spec §7.5); choose another name",
            );
        }
    }

    fn collect_struct(&mut self, sym: SymbolId, members: &[Member]) -> StructSig {
        let mut sig = StructSig {
            // Resolved in pass 1, because a method may return one and be written above it.
            assoc_types: self.table.assoc_decls.get(&sym).cloned().unwrap_or_default(),
            ..StructSig::default()
        };
        for m in members {
            // A method from an `impl World { … }` block is read in the file it is written in,
            // through that file's imports (spec §7.3, D-0139).
            let saved_file = m.file.map(|f| std::mem::replace(&mut self.file, f));
            if let (Some(f), MemberKind::Fn(decl)) = (m.file, &m.kind) {
                let taken = sig.overloads.get(&decl.name.name).map_or(0, Vec::len);
                let key = if taken == 0 {
                    decl.name.name.clone()
                } else {
                    format!("{}#{taken}", decl.name.name)
                };
                sig.method_files.insert(key, f);
            }
            self.collect_struct_member(sym, m, &mut sig);
            if let Some(f) = saved_file {
                self.file = f;
            }
        }
        self.finish_struct_sig(sym, sig)
    }

    fn collect_struct_member(&mut self, sym: SymbolId, m: &Member, sig: &mut StructSig) {
        {
            match &m.kind {
                // Removed by the driver before this phase (spec §12.10).
                MemberKind::CfgIf(_) => {}
                MemberKind::Const(c) => {
                    let ty = match &c.ty {
                        Some(t) => self.lower_type(t),
                        None => {
                            self.error_help(
                                codes::NO_CONTEXT_FOR_LITERAL,
                                c.name.span,
                                format!("`{}` needs its type written", c.name.name),
                                "no type",
                                "a constant declared in a type writes its type: \
                                 `const Global: ^mut Allocator = …` (spec §7.3)",
                            );
                            Ty::Error
                        }
                    };
                    if sig.consts.iter().any(|x| x.name == c.name.name) {
                        self.member_named_twice(sym, &c.name.name, c.name.span, "a constant");
                    } else if sig.overloads.contains_key(&c.name.name) {
                        self.member_named_twice(sym, &c.name.name, c.name.span, "a function");
                    }
                    sig.consts.push(AssocConst {
                        name: c.name.name.clone(),
                        ty,
                        vis: m.vis,
                        span: c.name.span,
                        foreign: None,
                    });
                }
                MemberKind::Field(f) => {
                    let mut field = self.field_sig(sym, f);
                    // Visibility lives on the member, not the field node.
                    field.vis = m.vis;
                    // A view lives only where a reference does, so only a `view struct`,
                    // placed as a reference is, may hold one (spec §6.7, D-0093). A struct
                    // with a `view` parameter has been told so at the parameter already.
                    let told = self.table.type_params(sym).iter().any(|p| p.param.view);
                    if !self.table.is_view_struct(sym)
                        && !told
                        && !matches!(field.ty, Ty::Ref { .. })   // a bare `&T` has its own message below
                        && self.table.stored_as_view(&field.ty)
                    {
                        let shown = self.name_of(&field.ty);
                        let owner = self.res.symbol(sym).name.clone();
                        let mut d = Diagnostic::error(
                            codes::REF_IN_FIELD,
                            format!(
                                "a struct field cannot hold `{shown}`, which {}",
                                self.table.stored_view_word(&field.ty)
                            ),
                        )
                        .at(
                            self.file,
                            f.ty.span,
                            "a view lives only where a reference does",
                        );
                        // Text a literal gives is usually what a `&str` field was for, and
                        // the type that holds it is there (T-0412). A suggestion, not certain:
                        // a value that is not static text would then be refused elsewhere.
                        if field.ty == Ty::Str {
                            d = d
                                .with_help(
                                    "text that never dies, a literal's or a constant's, is \
                                     `const &str`, which a field may hold (spec §5.3)",
                                )
                                .with_help(format!(
                                    "otherwise store a `String`, declare `{owner}` a `view \
                                     struct`, which is itself placed as a reference is, or keep \
                                     the text in a local (spec §6.7)"
                                ))
                                .with_suggestion(
                                    "write `const &str`",
                                    vec![Edit {
                                        file: self.file,
                                        span: f.ty.span,
                                        text: "const &str".to_owned(),
                                    }],
                                );
                        } else {
                            d = d.with_help(format!(
                                "declare `{owner}` a `view struct`, which is itself placed as a \
                                 reference is, or keep the view in a local (spec §6.7)"
                            ));
                        }
                        self.diags.push(d);
                    }
                    // A reference cannot be stored in a field (spec §5.2, §18.3). This one
                    // rule is what lets Dazzle skip lifetime analysis entirely. A `view
                    // struct` may hold one (D-0093), since it is placed as a reference is.
                    let in_view = self.table.is_view_struct(sym);
                    if let (Ty::Ref { .. }, true, Some(d)) = (&field.ty, in_view, &f.default) {
                        // Bound by the constructor or the literal, never by a default: the
                        // constructor's opening statements are where it is bound (§6.7).
                        self.error_help(
                            codes::REF_FIELD_UNBOUND,
                            d.span,
                            format!("reference field `{}` cannot have a default", field.name),
                            "a default here",
                            "a reference field is given its referent by each literal, or by \
                             the constructor's opening statements (spec §6.7)",
                        );
                    }
                    if let (Ty::Ref { .. }, false) = (&field.ty, in_view) {
                        let shown = self.name_of(&field.ty);
                        self.error_help(
                            codes::REF_IN_FIELD,
                            f.ty.span,
                            format!("a struct field cannot hold `{shown}`"),
                            "references live only on the stack",
                            "use `^T` for a stored pointer — a reference in a field could \
                             outlive what it points at, and Dazzle has no lifetimes to \
                             catch that (spec §5.2)",
                        );
                    }
                    if sig.fields.iter().any(|x| x.name == field.name) {
                        let name = field.name.clone();
                        self.error(
                            codes::DUPLICATE_FIELD,
                            f.name.span,
                            format!("field `{name}` is declared twice"),
                            "duplicate field",
                        );
                    }
                    if sig.overloads.contains_key(&field.name) {
                        self.field_method_clash(
                            &field.name,
                            f.name.span,
                            "field",
                            "a method of the same type",
                        );
                    }
                    sig.fields.push(field);
                }
                MemberKind::Fn(f) => {
                    let s = self.fn_sig(f, &m.attrs, m.vis, None);
                    // One `virtual` anywhere in the chain makes the whole type
                    // polymorphic, which decides its destructor and whether it can be
                    // memcpy'd (spec §7.3, 18.32). `flatten_bases` carries it downward.
                    if f.dispatch != Dispatch::Static {
                        sig.polymorphic = true;
                    }
                    let name = f.name.name.clone();
                    let taken = sig.overloads.get(&name).map_or(0, Vec::len);
                    if taken == 0 && sig.fields.iter().any(|x| x.name == name) {
                        self.field_method_clash(
                            &name,
                            f.name.span,
                            "method",
                            "a field of the same type",
                        );
                    }
                    if taken == 0 && sig.consts.iter().any(|x| x.name == name) {
                        self.member_named_twice(sym, &name, f.name.span, "a constant");
                    }
                    let key = if taken == 0 { name.clone() } else { format!("{name}#{taken}") };
                    sig.overloads.entry(name).or_default().push(key.clone());
                    sig.method_keys.push(key.clone());
                    sig.methods.insert(key, s);
                }
                MemberKind::Ctor(f) => {
                    let s = self.fn_sig(f, &m.attrs, m.vis, None);
                    sig.ctors.push(s);
                }
                MemberKind::Tie(t) => {
                    // `tie @[T]`: `T` is in scope while the paths' keys are lowered, as a
                    // parameter of the tie alone (spec §22.8).
                    let key = match &t.name {
                        dz_ast::TieName::Keyed(k) => {
                            let id = self.next_param;
                            self.next_param += 1;
                            Some(ParamDef {
                                param: ty::Param {
                                    id,
                                    name: Rc::from(k.name.as_str()),
                                    view: false,
                                    pack: false,
                                    reference: false,
                                    bounds: None,
                                },
                                bounds: Vec::new(),
                                default: None,
                                span: k.span,
                            })
                        }
                        _ => None,
                    };
                    if let Some(def) = &key {
                        self.push_params(std::slice::from_ref(def));
                    }
                    let keys = self.tie_keys(t.paths.iter());
                    if key.is_some() {
                        self.pop_params();
                    }
                    let tie = TieSig {
                        name: match &t.name {
                            dz_ast::TieName::Named(n) => Some(n.name.clone()),
                            dz_ast::TieName::Elements(_) | dz_ast::TieName::Keyed(_) => None,
                        },
                        paths: t.paths.clone(),
                        key: key.map(|d| d.param),
                        keys,
                        span: match &t.name {
                            dz_ast::TieName::Named(n) | dz_ast::TieName::Keyed(n) => n.span,
                            dz_ast::TieName::Elements(s) => *s,
                        },
                    };
                    if tie.key.is_some() {
                        if sig.keyed_tie.is_some() {
                            self.error_help(
                                codes::TIE_DECLARED_TWICE,
                                tie.span,
                                "a type declares `@[…]` twice".to_owned(),
                                "declared again here",
                                "a type keeps one part per type, named by one `tie @[T] = …`; \
                                 list everything it stands for there (spec §22.8)",
                            );
                        } else {
                            sig.keyed_tie = Some(tie);
                        }
                    } else {
                        sig.ties.push(tie);
                    }
                }
                // Already collected, in pass 1.
                MemberKind::TypeAlias { .. } | MemberKind::Error => {}
            }
        }
    }

    fn finish_struct_sig(&mut self, sym: SymbolId, mut sig: StructSig) -> StructSig {
        // In a struct or a union `Self` is that type, and is put in place here once for all that
        // reads the signature: a call, the generated C (T-0913). In a trait it is whatever
        // implements it, and stays.
        if self.res.symbol(sym).kind != SymbolKind::Trait {
            let own = self.self_type_of(sym);
            let special = sig.ctors.iter_mut().chain(&mut sig.copy).chain(&mut sig.drop);
            for f in sig.methods.values_mut().chain(special) {
                *f = check::instantiate_self(f, &own);
            }
            for c in &mut sig.consts {
                c.ty = ty::substitute_with(&c.ty, &HashMap::new(), Some(&own));
            }
        }
        // A tie standing for a whole field is the field's own, as fields tied together are
        // one span of validity; everything that reads a field reads this (spec §6.7).
        for t in &sig.ties {
            let Some(name) = &t.name else { continue };
            for p in t.paths.iter().filter(|p| p.steps.is_empty()) {
                if let Some(f) = sig.fields.iter_mut().find(|f| f.name == p.root.name) {
                    f.tie.get_or_insert_with(|| name.clone());
                }
            }
        }
        sig
    }

    fn duplicate_special(&mut self, span: Span, what: &str) {
        self.error_help(
            codes::DUPLICATE_SPECIAL_MEMBER,
            span,
            format!("`{what}` is declared twice"),
            format!("a struct may declare at most one `{what}`"),
            "the three special members are a constructor, `clone` and `drop`, and there is \
             one of each (spec §6.1)",
        );
    }

    fn field_sig(&mut self, of: SymbolId, f: &Field) -> FieldSig {
        // `Self` is the type the field is in, and nothing after this puts it in place (T-0925).
        let own = self.self_type_of(of);
        let mut ty = ty::substitute_with(&self.lower_type(&f.ty), &HashMap::new(), Some(&own));
        if f.is_own {
            // `own ^T` is written as a pointer; the parser records `own` separately when
            // it appears as a field modifier.
            if let Ty::Ptr { mutable, inner } = ty {
                ty = Ty::OwnPtr { mutable, inner };
            }
        }
        FieldSig {
            name: f.name.name.clone(),
            ty,
            vis: Vis::Private,
            has_default: f.default.is_some(),
            span: f.name.span,
            decl: f.span,
            foreign: false,
            // Dazzle has no bit-fields of its own; only an imported C struct brings them.
            bitfield: false,
            bit_width: 0,
            read_only: false,
            declared_in: None,
            // Filled in from the struct's `tie` declarations, once they are all read.
            tie: None,
            c_cast: None,
            c_name: None,
        }
    }

    /// A function's own parameters are in scope for its signature and its body; any
    /// enclosing type's are already on the stack (spec §8.1).
    ///
    /// `sym` is `Some` for a free function, whose parameters pass 0 already allocated;
    /// `None` for a method, which allocates its own here.
    fn fn_sig(
        &mut self,
        f: &FnDecl,
        attrs: &[dz_ast::Attr],
        vis: Vis,
        sym: Option<SymbolId>,
    ) -> FnSig {
        let mut sig = self.fn_sig_unmarked(f, vis, sym);
        let marked = attrs.iter().find(|a| a.name.name == "main_thread");
        sig.main_thread = marked.is_some();
        sig.main_thread_span = marked.map(|a| a.span);
        sig.no_heap = attrs.iter().find(|a| a.name.name == "no_heap").map(|a| a.span);
        // Only a function at module level can be one; its caller passes its symbol.
        sig.entry_point = sym.is_some()
            && (f.name.name == "main"
                || attrs.iter().any(|a| matches!(a.name.name.as_str(), "test" | "bench")));
        sig
    }

    fn fn_sig_unmarked(&mut self, f: &FnDecl, vis: Vis, sym: Option<SymbolId>) -> FnSig {
        let generics = match sym {
            Some(sym) => self.table.type_params.get(&sym).cloned().unwrap_or_default(),
            None => {
                // A method's parameters have no symbol of their own for pass 1 to fill in,
                // so their bounds are resolved here — every trait exists by the time member
                // signatures are read. Without this `fn twice<T: Copy>` lost its bound.
                let mut defs = self.declare_params(&f.generics);
                self.push_params(&defs);
                for (def, p) in defs.iter_mut().zip(&f.generics.params) {
                    let self_ty = Ty::Param(def.param.clone());
                    def.bounds = self.param_bounds(p, &self_ty);
                    def.default = p.default.as_ref().map(|t| self.lower_type(t));
                    self.table.param_bounds.insert(def.param.id, def.bounds.clone());
                }
                self.pop_params();
                defs
            }
        };
        self.push_params(&generics);
        let sig = self.fn_sig_inner(f, vis, generics);
        self.pop_params();
        sig
    }

    /// The statics `paths` start at, as written and resolved from this file: every root that
    /// is not `self` or one of `params` and names a static (spec §6.7, D-0094 point 7). A
    /// root that names nothing is left for `ties::check` to report.
    fn tie_statics<'p>(
        &self,
        paths: impl Iterator<Item = &'p dz_ast::TiePath>,
        params: &[String],
    ) -> Vec<(Vec<String>, SymbolId)> {
        let mut out: Vec<(Vec<String>, SymbolId)> = Vec::new();
        for p in paths {
            if p.module.is_empty() && (p.root.name == "self" || params.contains(&p.root.name)) {
                continue;
            }
            let written: Vec<String> =
                p.module.iter().map(|m| m.name.clone()).chain([p.root.name.clone()]).collect();
            if out.iter().any(|(w, _)| *w == written) {
                continue;
            }
            let segments: Vec<&str> = written.iter().map(String::as_str).collect();
            if let Some((sym, used)) = self.res.path_item(self.module, self.file, &segments) {
                if used == segments.len() && self.res.symbol(sym).kind == SymbolKind::Static {
                    out.push((written, sym));
                }
            }
        }
        out
    }

    /// The type each keyed step of `paths` names, `@[A::Target]`, by its span, lowered with
    /// whatever parameters are in scope (spec §22.8).
    pub(crate) fn tie_keys<'p>(
        &mut self,
        paths: impl Iterator<Item = &'p dz_ast::TiePath>,
    ) -> Vec<(Span, Ty)> {
        let mut keys = Vec::new();
        for path in paths {
            for step in &path.steps {
                if let dz_ast::TieStep::Keyed(ty, span, _) = step {
                    // `[..List<A::Component>]`: one part for each of the pack's types (§8.7).
                    let lowered = match &ty.kind {
                        dz_ast::TypeKind::Expand(inner, per) => {
                            self.lower_expansion(inner, per.as_deref(), ty.span)
                        }
                        _ => self.lower_type(ty),
                    };
                    keys.push((*span, lowered));
                }
            }
        }
        keys
    }

    fn fn_sig_inner(&mut self, f: &FnDecl, vis: Vis, generics: Vec<ParamDef>) -> FnSig {
        let (params, variadic) = self.param_sigs(&f.params);
        let ret = f.ret.as_ref().map(|r| self.lower_type(r)).unwrap_or(Ty::Void);
        let names: Vec<String> = f.params.iter().map(|p| p.name.name.clone()).collect();
        // An `in` whose path ends at `@home` says where an owned result lives, not where a view
        // points (D-0097); the two are kept apart, and `ties::check` says which is which.
        let (ret_home, mut ret_ties): (Vec<_>, Vec<_>) =
            f.ret_ties.iter().cloned().partition(ties::ends_at_home);
        // A function that builds a view struct says which arguments fill its ties, `fn
        // merge(a: &str into @a, …) -> Merge`, and its result is in those and nothing else:
        // the `in` it would write over them, which holds its body to them as any `in` does
        // (D-0155 point 5). A constructor has no result; its body is held field by field.
        if f.ret.is_some() && f.ret_ties.is_empty() {
            ret_ties.extend(f.params.iter().filter(|p| p.into.is_some()).map(|p| {
                dz_ast::TiePath {
                    span: p.name.span,
                    module: Vec::new(),
                    root: p.name.clone(),
                    steps: Vec::new(),
                }
            }));
        }
        let sends = f.sends.iter().flat_map(|s| [&s.what, &s.to]);
        let tie_paths = f
            .kills
            .iter()
            .chain(&f.ret_ties)
            .chain(f.params.iter().flat_map(|p| &p.tie))
            .chain(sends);
        let statics = self.tie_statics(tie_paths, &names);
        let sends = f.sends.iter().flat_map(|s| [&s.what, &s.to]);
        let keyed = f
            .kills
            .iter()
            .chain(&f.ret_ties)
            .chain(&f.lends)
            .chain(f.params.iter().flat_map(|p| &p.tie))
            .chain(sends);
        let tie_keys = self.tie_keys(keyed);
        FnSig {
            tie_keys,
            // Only an imported function needs a cast at the boundary (spec §15.2).
            ret_cast: false,
            dispatch: f.dispatch,
            params,
            ret,
            fallible: f.fallible,
            takes_self: f.self_param.map(|s| s.is_mut),
            // The receiver is the only place a method says it mutates (spec §7.3, §18.34).
            is_mut: f.self_param.is_some_and(|s| s.is_mut),
            is_unsafe: f.is_unsafe,
            foreign_unsafe: None,
            text_unsafe: None,
            owns_result: false,
            statics,
            vis,
            span: f.name.span,
            generics,
            has_body: f.body.is_some(),
            variadic,
            ret_ties,
            kills: f.kills.clone(),
            kills_span: f.kills_span,
            kills_unknown: false,
            main_thread: false,
            main_thread_span: None,
            no_heap: None,
            entry_point: false,
            sends: f.sends.clone(),
            sends_span: f.sends_span,
            lends: f.lends.clone(),
            lends_span: f.lends_span,
            ret_span: f.ret.as_ref().map(|r| r.span),
            ret_home,
            ret_in_span: f.ret_in_span,
        }
    }

    /// A declaration's parameters as a signature sees them, and which one is variadic.
    /// `xs: ..T` becomes a `[]T` — read-only, a view of the caller's arguments — and has no
    /// default; there is at most one, and the parameters after it are passed by name
    /// (spec §7.2). A misplaced one is reported and then treated as the slice it would be,
    /// so the body still checks.
    pub(crate) fn param_sigs(
        &mut self,
        params: &[dz_ast::Param],
    ) -> (Vec<ParamSig>, Option<usize>) {
        let mut variadic = None;
        let mut out = Vec::with_capacity(params.len());
        // Defaults are trailing (spec §7.2, T-0584): a positional parameter with none after
        // one with a default could never be passed without the earlier one. The parameters
        // after a variadic one are passed by name, in any order, so they are not held to it.
        let mut first_default: Option<&dz_ast::Param> = None;
        for p in params {
            if p.variadic {
                break;
            }
            match (&p.default, first_default) {
                (Some(_), None) => first_default = Some(p),
                (None, Some(before)) => self.error_help(
                    codes::DEFAULT_NOT_TRAILING,
                    p.name.span,
                    format!(
                        "`{}` has no default, but `{}` before it has",
                        p.name.name, before.name.name
                    ),
                    "a parameter with no default after one with a default",
                    format!(
                        "defaults are trailing, so a call can leave them out from the end: give \
                         `{}` a default, or move it before `{}` (spec §7.2)",
                        p.name.name, before.name.name
                    ),
                ),
                _ => {}
            }
        }
        for (i, p) in params.iter().enumerate() {
            // `args: ..T` where `T` is a pack takes the rest of the arguments, each of its
            // own type, and the body sees the tuple of them (spec §8.7).
            let pack = if p.variadic {
                self.pack_named(&p.ty).or_else(|| {
                    // `xs: ..T?`: one `T?` for each type of `T`, as `(..T?)` is (T-0520).
                    let mut names = Vec::new();
                    names_in_type(&p.ty, &mut names);
                    let names_pack = names
                        .iter()
                        .any(|n| matches!(self.param_in_scope(n), Some(Ty::Param(q)) if q.pack));
                    names_pack.then(|| self.lower_expansion(&p.ty, None, p.ty.span))
                })
            } else {
                None
            };
            let mut ty = match &pack {
                Some(pack) => Ty::Tuple(vec![pack.clone()]),
                None => self.lower_type(&p.ty),
            };
            let mut is_variadic = false;
            if p.variadic {
                if pack.is_none() {
                    ty = Ty::Slice { mutable: false, elem: Rc::new(ty) };
                }
                if variadic.is_some() {
                    self.error_help(
                        codes::BAD_VARIADIC,
                        p.span,
                        format!("`{}` is a second variadic parameter", p.name.name),
                        "one variadic parameter already takes the rest",
                        "a function has at most one: the arguments after the fixed ones are its \
                         (spec §7.2)",
                    );
                } else if let Some(d) = &p.default {
                    self.error_help(
                        codes::BAD_VARIADIC,
                        d.span,
                        format!("`{}` cannot have a default", p.name.name),
                        "a default on a variadic parameter",
                        "leaving its arguments out already gives it none (spec §7.2)",
                    );
                } else {
                    variadic = Some(i);
                    is_variadic = true;
                }
            }
            out.push(ParamSig {
                name: p.name.name.clone(),
                ty,
                has_default: p.default.is_some() || is_variadic,
                caller_default: caller_default(p.default.as_ref()),
                c_cast: None,
                tie: p.tie.clone(),
                into: p.into.clone(),
                ty_span: Some(p.ty.span),
                nonnull: false,
                frees: false,
                span_len: None,
            });
        }
        (out, variadic)
    }

    pub(crate) fn symbol_of(&self, item: &Item) -> Option<SymbolId> {
        let name = match &item.kind {
            // Removed by the driver before this phase (spec §12.10).
            ItemKind::CfgIf(_) => return None,
            ItemKind::Fn(f) => &f.name.name,
            ItemKind::Struct(s) => &s.name.name,
            ItemKind::Union(u) => &u.name.name,
            ItemKind::Enum(e) => &e.name.name,
            ItemKind::Trait(t) => &t.name.name,
            ItemKind::Const(c) => &c.name.name,
            ItemKind::Static(s) => &s.name.name,
            ItemKind::Macro(m) => &m.name.name,
            ItemKind::Impl(_) | ItemKind::MacroInvocation(_) | ItemKind::Error => return None,
        };
        self.res.lookup(self.module, name)
    }
}

/// Every name a written type uses alone, one segment and no arguments of its own: what a
/// pattern `..Option<A>` may name a pack by (spec §8.7).
pub(crate) fn names_in_type(t: &Type, out: &mut Vec<String>) {
    match &t.kind {
        TypeKind::Path(p) => {
            // The first segment of `A::Pool` names the pack as `A` alone does (spec §8.7);
            // a module's name there names no parameter and is dropped by the caller.
            if let Some(seg) = p.segments.first() {
                out.push(seg.name.name.clone());
            }
            for seg in &p.segments {
                for g in &seg.generics {
                    names_in_type(g, out);
                }
            }
        }
        TypeKind::Ptr { inner, .. }
        | TypeKind::OwnPtr { inner, .. }
        | TypeKind::Ref { inner, .. }
        | TypeKind::Optional(inner)
        | TypeKind::Const(inner)
        | TypeKind::Group(inner)
        | TypeKind::Expand(inner, None) => names_in_type(inner, out),
        TypeKind::Expand(inner, Some(per)) => {
            names_in_type(inner, out);
            names_in_type(per, out);
        }
        TypeKind::Array { elem, .. } | TypeKind::Slice { elem, .. } => names_in_type(elem, out),
        TypeKind::Tuple(parts) => parts.iter().for_each(|p| names_in_type(p, out)),
        TypeKind::Fn { params, ret, .. } => {
            params.iter().for_each(|p| names_in_type(p, out));
            if let Some(r) = ret {
                names_in_type(r, out);
            }
        }
        TypeKind::SelfType | TypeKind::Error => {}
    }
}

/// `str` written alone, which names the text type only behind a reference (spec §5.3).
fn is_bare_str(p: &Path) -> bool {
    is_bare_named(p, "str")
}

fn is_bare_named(p: &Path, name: &str) -> bool {
    matches!(&p.segments[..], [seg] if seg.name.name == name && seg.generics.is_empty())
}

fn is_bare_cstr_type(t: &Type) -> bool {
    matches!(&t.kind, TypeKind::Path(p) if is_bare_named(p, "cstr"))
}

fn is_bare_str_type(t: &Type) -> bool {
    matches!(&t.kind, TypeKind::Path(p) if is_bare_str(p))
}

/// `&str`.
fn is_str_ref(t: &Type) -> bool {
    matches!(&t.kind, TypeKind::Ref { inner, .. } if is_bare_str_type(inner))
}

/// Field visibility comes from the member, not the field node, so it is patched in after
/// signature collection walks the members.
pub(crate) fn builtin_type(name: &str) -> Option<Ty> {
    if let Some(i) = IntTy::from_name(name) {
        return Some(Ty::Int(i));
    }
    Some(match name {
        "f32" => Ty::Float(FloatTy::F32),
        "f64" => Ty::Float(FloatTy::F64),
        "bool" => Ty::Bool,
        "char" => Ty::Char,
        "str" => Ty::Str,
        "cstr" => Ty::CStr,
        "void" => Ty::Void,
        "Self" => Ty::SelfTy,
        // `SourceLocation` is provided by the language, not the stdlib (spec §12.7), so it is
        // spellable without an import. `Error` is `std`'s (`error_ty`).
        other => Ty::Builtin(ty::BuiltinTy::from_name(other)?),
    })
}

/// Whether the built-in type `type_name` (`f32`, `u8`) implements the prelude trait
/// `trait_name` with no `impl` written, as `Float` and `Ord` are (spec §11.2, §14.4). For
/// `dz api`, which lists what such a type can be called with (T-0414).
pub fn language_implements(type_name: &str, trait_name: &str) -> bool {
    builtin_type(type_name).is_some_and(|t| impls::primitive_implements(&t, trait_name, &[]))
}

/// An integer written as a literal, with an optional leading `-` (spec §7.4).
///
/// A signed enum needs `Less = -1`, and unary minus is an *operator* rather than part of
/// the literal (§2.5), so a bare `ExprKind::Int` match would never see it.
impl Ctx<'_> {
    /// Each variant of a `#[flags]` enum is zero or a single bit (spec §7.4, D-0175). One
    /// without `= n` is one more than the one before, as in any enum, so `Up, Down, Left` is
    /// 0, 1, 2, and the third is two flags at once.
    fn flags_variants_are_bits(&mut self, e: &dz_ast::EnumDecl, values: &[Option<i128>]) {
        let mut next: i128 = 0;
        for (v, value) in e.variants.iter().zip(values) {
            let n = match (value, &v.value) {
                (Some(n), _) => *n,
                // A value written as more than a literal is not known here: C checks its type.
                (None, Some(_)) => {
                    next = 0;
                    continue;
                }
                (None, None) => next,
            };
            next = n + 1;
            if n != 0 && (n < 0 || n & (n - 1) != 0) {
                let at = v.value.as_ref().map_or(v.name.span, |x| x.span);
                self.error_help(
                    codes::FLAGS_VARIANT_NOT_A_BIT,
                    at,
                    format!("`{}` is {n}, which is not a single bit", v.name.name),
                    "a flag is one bit, or zero",
                    "a `#[flags]` enum's value is any combination of its variants, so each is \
                     one bit, `= 0x40`, or zero for none of them; a variant without `= n` is one \
                     more than the one before (spec §7.4)",
                );
            }
        }
    }
}

pub(crate) fn const_int_literal(e: &Expr) -> Option<i128> {
    match &e.kind {
        ExprKind::Int(text) => parse_int_literal(text),
        ExprKind::Unary { op: UnaryOp::Neg, operand } => const_int_literal(operand).map(|n| -n),
        _ => None,
    }
}

/// The type a number literal's suffix fixes — `5u8` is a `u8`, `1.5f` and `2f32` are `f32`
/// — or `None` for a literal without one, which stays untyped until its context types it
/// (spec §2.5). The lexer accepted only these suffixes, and only integer ones after a radix
/// prefix, so a hex digit `f` is never mistaken for one.
pub(crate) fn literal_suffix_type(text: &str) -> Option<Ty> {
    let prefixed = text.len() > 1
        && text.starts_with('0')
        && matches!(text.as_bytes()[1], b'x' | b'X' | b'o' | b'O' | b'b' | b'B');
    const INTS: &[(&str, IntTy)] = &[
        ("usize", IntTy::Usize),
        ("isize", IntTy::Isize),
        ("i16", IntTy::I16),
        ("i32", IntTy::I32),
        ("i64", IntTy::I64),
        ("u16", IntTy::U16),
        ("u32", IntTy::U32),
        ("u64", IntTy::U64),
        ("i8", IntTy::I8),
        ("u8", IntTy::U8),
    ];
    if let Some((_, i)) = INTS.iter().find(|(s, _)| text.ends_with(s)) {
        return Some(Ty::Int(*i));
    }
    if prefixed {
        return None;
    }
    if text.ends_with("f64") {
        Some(Ty::Float(FloatTy::F64))
    } else if text.ends_with("f32") || text.ends_with('f') {
        Some(Ty::Float(FloatTy::F32))
    } else {
        None
    }
}

/// An integer literal's digits and their radix, without separators, prefix or type suffix.
fn int_literal_digits(text: &str) -> (String, u32) {
    let cleaned: String = text.chars().filter(|c| *c != '_').collect();
    let (digits, radix) =
        if let Some(rest) = cleaned.strip_prefix("0x").or(cleaned.strip_prefix("0X")) {
            (rest, 16)
        } else if let Some(rest) = cleaned.strip_prefix("0o").or(cleaned.strip_prefix("0O")) {
            (rest, 8)
        } else if let Some(rest) = cleaned.strip_prefix("0b").or(cleaned.strip_prefix("0B")) {
            (rest, 2)
        } else {
            (cleaned.as_str(), 10)
        };
    (digits.chars().take_while(|c| c.is_digit(radix)).collect(), radix)
}

/// An integer literal's value, or `None` where it is past an `i128`, or has no digits, which
/// the lexer reported.
pub(crate) fn parse_int_literal(text: &str) -> Option<i128> {
    let (digits, radix) = int_literal_digits(text);
    i128::from_str_radix(&digits, radix).ok()
}

pub(crate) fn int_literal_has_digits(text: &str) -> bool {
    !int_literal_digits(text).0.is_empty()
}

/// The value of an integer literal past an `i128` where a float is wanted, as near as an `f64`
/// is to it.
pub(crate) fn int_literal_as_float(text: &str) -> f64 {
    let (digits, radix) = int_literal_digits(text);
    if radix == 10 {
        return digits.parse().unwrap_or(0.0);
    }
    let digit = |c: char| c.to_digit(radix).map_or(0.0, f64::from);
    digits.chars().fold(0.0, |n, c| n * f64::from(radix) + digit(c))
}

/// Decode a string or character literal into the bytes it denotes: strip the quotes and
/// apply the escapes of spec §2.4.
///
/// The AST keeps literals as the exact source text, because the formatter has to reproduce
/// what was written. The HIR keeps the value, because everything downstream wants the
/// bytes. The lexer has already rejected malformed escapes, so anything unrecognised here
/// is passed through rather than reported a second time.
pub fn decode_string_literal(text: &str) -> String {
    // A string's quotes or a character's — not both, or `"'a'"` lost its own.
    let body = text
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .or_else(|| text.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')))
        .unwrap_or(text);
    decode_escapes(body)
}

/// The escape sequences of a literal's text, between its delimiters, decoded.
pub(crate) fn decode_escapes(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('0') => out.push('\0'),
            Some('\\') => out.push('\\'),
            Some('"') => out.push('"'),
            Some('\'') => out.push('\''),
            Some('x') => {
                let hex: String = chars.by_ref().take(2).collect();
                match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    Some(c) => out.push(c),
                    None => out.push('\u{FFFD}'),
                }
            }
            Some('u') => {
                let mut hex = String::new();
                for h in chars.by_ref() {
                    match h {
                        '{' => {}
                        '}' => break,
                        _ => hex.push(h),
                    }
                }
                match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    Some(c) => out.push(c),
                    None => out.push('\u{FFFD}'),
                }
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// Strip the backticks of a raw string literal, which has no escapes (spec §2.5): its value
/// is exactly the text between them, line breaks included. An unterminated one, already
/// reported by the lexer, has no closing backtick and runs to the end of the file.
pub fn decode_raw_string_literal(text: &str) -> String {
    dz_lex::raw_string_body(text).to_owned()
}

/// Parse a float literal's value, ignoring separators and any type suffix.
pub(crate) fn parse_float_literal(text: &str) -> f64 {
    let cleaned: String = text.chars().filter(|c| *c != '_').collect();
    let end = cleaned
        .char_indices()
        .find(|(_, c)| !c.is_ascii_digit() && !matches!(c, '.' | 'e' | 'E' | '+' | '-'))
        .map(|(i, _)| i)
        .unwrap_or(cleaned.len());
    cleaned[..end].parse().unwrap_or(0.0)
}

/// `Mul<f32>` — a trait reference as it would be written, for a diagnostic.
pub fn trait_ref_name(res: &Resolution, table: &TypeTable, r: &TraitRef) -> String {
    let name = res.symbol(r.trait_sym).name.clone();
    // A default argument is not shown: `Mul<Vec3>` on a `Vec3` is spelled `Mul`.
    let args: Vec<String> = r
        .args
        .iter()
        .zip(table.type_params(r.trait_sym))
        .filter(|(_, p)| p.default.is_none())
        .map(|(a, _)| type_name(res, a))
        .collect();
    if args.is_empty() {
        name
    } else {
        format!("{name}<{}>", args.join(", "))
    }
}
