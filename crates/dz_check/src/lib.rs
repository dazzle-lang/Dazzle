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

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use dz_ast::*;
use dz_diag::{codes, Diagnostic, Diagnostics, Edit};
use dz_hir::Hir;
use dz_project::{ModuleId, Workspace};
use dz_resolve::{ParsedFile, Resolution, SymbolId, SymbolKind};
use dz_span::{FileId, SourceMap, Span};

mod bodies;
mod bounds;
mod build;
mod check;
mod contain;
mod cycles;
mod export;
mod impls;
use impls::ImplKey;
mod collect;
mod constants;
mod instances;
pub mod lift;
mod lower_type;
mod shared;
mod signatures;

mod moves;
mod reload;
pub mod reuse;
mod sigs;
pub mod storage;
pub mod test_values;
mod threads;
pub mod ties;
pub mod walk;

/// The type model lives in `dz_hir`, since the HIR stores a `Ty` on every node and
/// `dz_hir` sits below this crate. Re-exported so `dz_check::ty::Ty` keeps working.
pub use dz_hir::ty;
pub use dz_hir::ty::TraitRef;
pub use export::crossing;
pub use threads::{describe_blocker, Blocker, Crossing, SharedCounts};

use check::plural;
use ty::{FloatTy, FnKills, IntTy, Ty};
use walk::{Step, Walk};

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
    /// A member of an anonymous `union` inside an imported C struct: it shares its bytes with
    /// the others, as a member of a C union does (spec §15.2, D-0237).
    pub in_union: bool,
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
    /// `#[no_return]`: it never comes back to its caller, so a call to it stands where a value is
    /// needed, as `panic!` does (spec §12.8). Its body is held to it.
    pub no_return: bool,
    /// This build leaves out a part of its body, so what its clauses say too much here may be what
    /// the part does (`FnDecl::part_left_out`).
    pub part_left_out: bool,
    /// `main`, a `#[test]` or a `#[bench]`: called by no Dazzle code, on the main thread
    /// already, so `#[main_thread]` is never needed on one (spec §22.5).
    pub entry_point: bool,
    /// An event of a library, or its handler, that is lent the state to read: an `entry_point` that
    /// any thread may run (spec §3.1).
    pub any_thread: bool,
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
    /// An imported C++ class with a pointer in it, which may be to memory of its own: a method or a
    /// function that is given one may free that memory, whether or not it has a destructor (spec
    /// §15.1, T-1453).
    pub points_out: bool,
    /// An imported C++ class that declares constructors, none of which can be called with no
    /// arguments: nothing can build one at its default, so an element of one is never made
    /// that way (`List::resize`, T-0230). Every Dazzle type has a default.
    pub no_default: bool,
    /// An imported C++ class only a constructor makes: one with a virtual function, a
    /// `virtual` base, or a constructor it or a base declares, which is no C++ aggregate. A
    /// literal of it is refused, since it would leave out its vtable or step around its
    /// constructor (spec §15.2, T-0367).
    pub ctor_only: bool,
    /// An imported struct or class that its header packs, to one byte or to more: a member of
    /// it may sit where its type's alignment does not allow, so, as a bit-field, it has no
    /// address to take, and is read by value (spec §15.2, T-0383, T-1183). An array in it is not
    /// copied through a pointer to one (D-0230).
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
        /// The methods of its `impl` blocks (spec §7.4), kept as a union's are.
        methods: Box<StructSig>,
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
    /// Every `#[test] fn` with parameters, which `dz test` calls with many values of each, from a
    /// test it writes itself (spec §17.3, T-1636; [`test_values`]).
    pub value_tests: Vec<SymbolId>,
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
    /// The C and C++ libraries' global variables (T-0364), which their own code writes.
    pub foreign_statics: Vec<SymbolId>,
    /// The C++ classes whose destructor is code of their own.
    pub foreign_objects: Vec<SymbolId>,
    /// The imported types a recipe's `send` names, which may be given to another thread (spec
    /// §15.1, §22.2, D-0236).
    pub foreign_send: HashSet<SymbolId>,
    /// The C globals that hold a function pointer, which the library may call on any thread: all
    /// but those a recipe's `same_thread` names (spec §22.5, D-0260).
    pub foreign_hooks: HashSet<SymbolId>,
    /// The imported types a recipe's `tags` names, which a `switch` reads by their tag (spec
    /// §15.2, D-0237).
    pub foreign_tags: HashMap<SymbolId, dz_project::Tagged>,
    /// The structs and unions of a C header with a `const` member of their own, which C assigns
    /// no whole value of (spec §15.2, T-1190).
    pub foreign_consts: HashSet<SymbolId>,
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
    /// `std`'s `Unextended`, worked out as `Reference` is (spec §14.5, D-0232).
    pub(crate) unextended_trait: Option<SymbolId>,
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
    /// What runs after new code came in, in a build that takes it (`reload.rs`).
    reloads: Option<reload::Reloads>,
    reshapes: Option<reload::Reshapes>,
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
    static COPY_STACK: std::cell::RefCell<Walk> = std::cell::RefCell::default();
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
                        || f.in_union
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
                    Ty::Assoc(Arc::new(ty::Proj {
                        on: self_ty.clone(),
                        trait_sym: r.trait_sym,
                        trait_args: r.args.clone(),
                        name: Arc::from(name.as_str()),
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
        let Some(known) = self.may_keep(p).then(|| self.kept::<sigs::Projected>()).flatten() else {
            return Some(self.chosen(p));
        };
        let found =
            known.0.borrow().get(&p.trait_sym).and_then(|l| {
                l.iter().find(|(asked, _)| asked == p).map(|(_, chosen)| chosen.clone())
            });
        if let Some(found) = found {
            return Some(found);
        }
        // Not borrowed while finding.
        let found = self.chosen(p);
        known.0.borrow_mut().entry(p.trait_sym).or_default().push((p.clone(), found.clone()));
        Some(found)
    }

    /// Whether what `p` stands for may be kept for the next that asks: not where two types that compare
    /// equal are not the same (`ty::is_told_apart`), nor inside a question whether a type can be
    /// copied, which takes what it is still finding out to be so.
    fn may_keep(&self, p: &ty::Proj) -> bool {
        ty::is_told_apart(&p.on)
            && p.trait_args.iter().all(ty::is_told_apart)
            && COPY_STACK.with(|s| s.borrow().is_empty())
    }

    /// The type that the implementation for `p`'s base chose. An iterator over another asks for
    /// `I::Item` in its fields and in what it chooses, and the type below does too: each level asked twice,
    /// and a type nested thirty deep never had its answer (T-1621).
    fn chosen(&self, p: &ty::Proj) -> Ty {
        let r =
            TraitRef { trait_sym: p.trait_sym, args: p.trait_args.clone(), span: Span::new(0, 0) };
        // No implementation means a bound went unchecked somewhere, which has been
        // reported where it was; the error type keeps this from saying it again.
        let Some((idx, imap)) = self.impl_of(&r, &p.on) else { return Ty::Error };
        let chosen = self.impls[idx].assoc_types.iter().find(|a| *a.name == *p.name);
        let Some(chosen) = chosen.and_then(|a| a.ty.as_ref()) else { return Ty::Error };
        self.normalize(&ty::substitute_with(chosen, &imap, Some(&p.on)))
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
                self.project(&p).unwrap_or_else(|| Ty::Assoc(Arc::new(p)))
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
        let me = Ty::Assoc(Arc::new(p.clone()));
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
        let args = &args[..args.len() - usize::from(t.is_own_self())];
        matches!(self.get(*sym), Some(ItemSig::Trait(_)))
            .then(|| vec![TraitRef { trait_sym: *sym, args: args.to_vec(), span: Span::new(0, 0) }])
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

    /// What `find` says of `ty`, worked out once for each named type: a check of the bodies asks the
    /// same of the same few types at nearly every expression. `ASKED` is which question it is, one of
    /// [`sigs::asked`]'s.
    ///
    /// Not of a type with a parameter in it: those of two bodies' `#for` fields compare equal and
    /// are not the same (`Param::field`).
    pub(crate) fn once_of<const ASKED: u8>(&self, ty: &Ty, find: impl FnOnce() -> bool) -> bool {
        let Ty::Named { sym, args } = ty else { return find() };
        if args.iter().any(Ty::has_params) {
            return find();
        }
        let Some(known) = self.kept::<sigs::Answers<ASKED>>() else { return find() };
        let same = |l: &Vec<sigs::Answer>| l.iter().find(|(a, _)| a == args).map(|(_, f)| *f);
        if let Some(found) = known.0.borrow().get(sym).and_then(same) {
            return found;
        }
        // Not borrowed while finding.
        let found = find();
        known.0.borrow_mut().entry(*sym).or_default().push((args.clone(), found));
        found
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

    /// Where a type's methods are: a struct's or trait's signature, or a union's or an enum's methods
    /// (spec §7.4, §7.5). For method lookup only — neither has fields or constructors, and
    /// asking [`TypeTable::struct_sig`] about one rightly says so.
    pub fn methods_sig(&self, id: SymbolId) -> Option<&StructSig> {
        match self.sigs.get(&id)? {
            ItemSig::Struct(s) | ItemSig::Trait(s) => Some(s),
            ItemSig::Union { methods, .. } => Some(methods),
            ItemSig::Enum { methods, .. } => Some(methods),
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
        let inside = !stack.is_empty();
        let answer = self.copyable_guarded(ty, &mut stack);
        if inside {
            COPY_STACK.with(|s| *s.borrow_mut() = stack);
        }
        answer
    }

    /// Is this plain data, which copies by itself (spec §6.3, D-0106)? A type that is
    /// [`TypeTable::copyable`] with no `impl Clone` anywhere in it: no `drop`, no `own`
    /// field, no `clone` of its own, every field plain. A copy and a move of it are the
    /// same bytes, so a program cannot tell them apart; anything else moves, and is copied
    /// only by `a.clone()`. A type parameter is never plain, whatever its bounds: a generic
    /// body moves a `T`, so it means one thing for every instance (D-0033).
    pub fn plain(&self, ty: &Ty) -> bool {
        // The second alone walks a type to its end, and the first most often settles it.
        !self.clones_itself(ty, &mut Walk::default()) && self.copyable(ty)
    }

    /// Whether some bit pattern of `ty`'s size is no value of it: a `bool`, a `char`, an
    /// enum, any pointer or reference, a function, or a struct, array or tuple holding one.
    /// A number never is, nor is a C union, whose members are each checked where they are
    /// read (spec §15.2, T-0380).
    pub fn has_invalid_values(&self, ty: &Ty) -> bool {
        self.invalid_values(ty, &mut Walk::default())
    }

    fn invalid_values(&self, ty: &Ty, stack: &mut Walk) -> bool {
        match ty {
            Ty::Int(_) | Ty::Float(_) | Ty::IntLit | Ty::FloatLit | Ty::Void | Ty::Error => false,
            Ty::Array { elem, .. } => self.invalid_values(elem, stack),
            Ty::Tuple(parts) => parts.iter().any(|t| self.invalid_values(t, stack)),
            Ty::Named { sym, args } => {
                match stack.enter(ty) {
                    Step::Inside => {}
                    Step::Met => return false,
                    Step::Endless => return true,
                }
                let answer = match self.get(*sym) {
                    // Any bits are a C union, but for one a `switch` believes the tag of; and so
                    // for a struct whose tag is beside a union with a name (T-1181).
                    Some(ItemSig::Struct(s)) => {
                        self.tag_members(*sym, stack)
                            || !s.is_union
                                && self
                                    .field_types(*sym, args, &s.fields)
                                    .iter()
                                    .any(|t| self.invalid_values(t, stack))
                    }
                    _ => true,
                };
                stack.leave(ty, !answer);
                answer
            }
            _ => true,
        }
    }

    /// Whether a `switch` on the C type `sym` reads a member some bits are no value of, which
    /// is what its tag vouches for (spec §15.2, D-0237).
    fn tag_members(&self, sym: SymbolId, stack: &mut Walk) -> bool {
        let Some(tagged) = self.foreign_tags.get(&sym) else { return false };
        tagged
            .members
            .iter()
            .any(|m| self.member_type(sym, &m.path).is_some_and(|t| self.invalid_values(&t, stack)))
    }

    /// Whether `sym` is a C type a `switch` reads by its tag, some member of which some bits are
    /// no value of: writing over one ends the views of its members, as a union's variant may
    /// change (spec §6.7, D-0237).
    pub fn tag_guards(&self, sym: SymbolId) -> bool {
        self.tag_members(sym, &mut Walk::default())
    }

    /// Whether a `ty` is, or holds, a C type with a tag.
    pub fn holds_tag(&self, ty: &Ty) -> bool {
        self.holds_tag_within(ty, 0)
    }

    fn holds_tag_within(&self, ty: &Ty, depth: usize) -> bool {
        if self.foreign_tags.is_empty() || depth > 16 {
            return !self.foreign_tags.is_empty();
        }
        match ty {
            Ty::Array { elem, .. } => self.holds_tag_within(elem, depth + 1),
            Ty::Named { sym, args } => {
                self.foreign_tags.contains_key(sym)
                    || self.struct_sig(*sym).is_some_and(|s| {
                        self.field_types(*sym, args, &s.fields)
                            .iter()
                            .any(|t| self.holds_tag_within(t, depth + 1))
                    })
            }
            _ => false,
        }
    }

    /// Whether a value of `ty` has a `const` member of a C header's in it, at any depth: C
    /// assigns no such value whole.
    pub fn holds_const(&self, ty: &Ty) -> bool {
        !self.foreign_consts.is_empty() && self.holds_const_within(ty, 0)
    }

    fn holds_const_within(&self, ty: &Ty, depth: usize) -> bool {
        let all = |tys: &[Ty]| tys.iter().any(|t| self.holds_const_within(t, depth + 1));
        if depth > 32 {
            return true;
        }
        match ty {
            Ty::Array { elem, .. } => self.holds_const_within(elem, depth + 1),
            Ty::Optional(inner) | Ty::Fallible(inner) => self.holds_const_within(inner, depth + 1),
            Ty::Tuple(parts) => all(parts),
            Ty::Named { sym, args } => {
                self.foreign_consts.contains(sym)
                    || match self.get(*sym) {
                        Some(ItemSig::Struct(s)) => all(&self.field_types(*sym, args, &s.fields)),
                        Some(ItemSig::Union { variants, .. }) => {
                            variants.iter().any(|v| all(&self.payload_types(*sym, args, v)))
                        }
                        _ => false,
                    }
            }
            _ => false,
        }
    }

    /// The type of what `path` leads to from an imported struct or union, by its fields.
    pub fn member_type(&self, sym: SymbolId, path: &[String]) -> Option<Ty> {
        let (first, rest) = path.split_first()?;
        let field = self.struct_sig(sym)?.fields.iter().find(|f| f.name == *first)?;
        match rest {
            [] => Some(field.ty.clone()),
            _ => self.member_type(field.ty.named()?, rest),
        }
    }

    /// Whether writing the field `name` of the imported type `sym` may leave its tag saying a
    /// member is there that is not: the tag, or a member that shares its bytes. Not where every
    /// member the recipe names is a number, or made of them, since any bits are one (spec §15.2,
    /// D-0237).
    pub fn tag_vouches_for(&self, sym: SymbolId, name: &str) -> bool {
        let (Some(tagged), Some(sig)) = (self.foreign_tags.get(&sym), self.struct_sig(sym)) else {
            return false;
        };
        let part = sig.is_union
            || sig.fields.iter().any(|f| f.name == name && f.in_union)
            || tagged.tag.first().is_some_and(|t| t == name)
            || tagged.members.iter().any(|m| m.path.first().is_some_and(|p| p == name));
        part && self.tag_members(sym, &mut Walk::default())
    }

    /// Whether the tag of the imported type `sym` is among the bytes of its members, as SDL's
    /// is, so that writing a member may change it.
    pub fn tag_inside(&self, sym: SymbolId) -> bool {
        let (Some(tagged), Some(sig)) = (self.foreign_tags.get(&sym), self.struct_sig(sym)) else {
            return false;
        };
        let first = tagged.tag.first();
        sig.is_union
            || sig.fields.iter().any(|f| Some(&f.name) == first && f.in_union)
            || tagged.members.iter().any(|m| m.path.first() == first)
    }

    /// Whether some part of `ty` is copied by code, an `impl Clone`'s, or may be: a type
    /// parameter.
    fn clones_itself(&self, ty: &Ty, stack: &mut Walk) -> bool {
        match ty {
            Ty::Param(_) | Ty::Assoc(_) => true,
            Ty::Array { elem: inner, .. } | Ty::Optional(inner) => self.clones_itself(inner, stack),
            Ty::Tuple(parts) => parts.iter().any(|t| self.clones_itself(t, stack)),
            Ty::Named { sym, args } => {
                match stack.enter(ty) {
                    Step::Inside => {}
                    Step::Met => return false,
                    Step::Endless => return true,
                }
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
                stack.leave(ty, !answer);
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

    fn copyable_guarded(&self, ty: &Ty, stack: &mut Walk) -> bool {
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
                // A struct cannot contain itself by value (`contain.rs`), so one met inside itself
                // is behind an `impl Clone`'s bound, or the program is already ill-formed.
                match stack.enter(ty) {
                    Step::Inside => {}
                    Step::Met => return true,
                    Step::Endless => return false,
                }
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
                                    let saved =
                                        COPY_STACK.with(|s| s.replace(std::mem::take(stack)));
                                    let applies = self.impl_applies(&self.impls[i], ty).is_some();
                                    *stack = COPY_STACK.with(|s| s.replace(saved));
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
                stack.leave(ty, answer);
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

    /// [`TypeTable::field_types`], each made only when it is come to, and lent where it is as it
    /// was written: for a question of what a type holds, which is asked more than any other and
    /// is mostly answered by the first few.
    pub(crate) fn fields_seen<'a>(
        &'a self,
        sym: SymbolId,
        args: &'a [Ty],
        fields: &'a [FieldSig],
    ) -> impl Iterator<Item = Cow<'a, Ty>> {
        let map = std::cell::OnceCell::new();
        fields.iter().map(move |f| {
            // What `subst` leaves alone.
            if !ty::has_assoc(&f.ty) && (args.is_empty() || !f.ty.has_params()) {
                return Cow::Borrowed(&f.ty);
            }
            let map: &HashMap<u32, Ty> = map.get_or_init(|| {
                let ids = self.type_params(sym).iter().map(|p| p.param.id);
                ids.zip(args.iter().cloned()).collect()
            });
            Cow::Owned(self.subst(&f.ty, map))
        })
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

    /// Whether a value of `t` seen through a pointer is a `t` and no type derived from it, which
    /// a struct with a `virtual` method, its own or a base's, may not be (spec §7.3, §14.5). No
    /// for a type nobody has chosen yet, and for a trait, where any implementer may stand.
    fn unextended(&self, t: &Ty) -> bool {
        match t {
            Ty::Param(_) | Ty::Assoc(_) | Ty::SelfTy => false,
            Ty::Named { sym, .. } => match self.get(*sym) {
                Some(ItemSig::Struct(s)) => !s.polymorphic,
                Some(ItemSig::Trait(_)) => false,
                _ => true,
            },
            _ => true,
        }
    }

    /// Why a handle to a value that may be of a derived type is not cloned (spec §14.5, D-0232):
    /// the bound of its `impl Clone` that is [`TypeTable::unextended`]'s and does not hold.
    pub(crate) fn may_be_cut(&self, ty: &Ty, name: &dyn Fn(&Ty) -> String) -> Option<String> {
        let Ty::Named { sym, args } = ty else { return None };
        let imp = &self.impls[self.copy_impl(*sym)?];
        let asked = imp.generics.iter().zip(args).find(|(g, arg)| {
            g.bounds.iter().any(|b| Some(b.trait_sym) == self.unextended_trait)
                && !self.unextended(arg)
        });
        let (_, arg) = asked?;
        // Where the value could not be cloned either, that is what to say.
        if !matches!(arg, Ty::Param(_) | Ty::Assoc(_)) && !self.copyable(arg) {
            return None;
        }
        let (handle, held) = (name(ty), name(arg));
        Some(match arg {
            Ty::Param(_) | Ty::Assoc(_) | Ty::SelfTy => format!(
                "`{held}` may be a type with a `virtual` method, whose `{handle}` may hold a type \
                 derived from it: ask for the whole handle to be `Clone`, `fn f<H: Clone>(h: &H)`, \
                 rather than for what it holds (spec §14.5)"
            ),
            _ if arg.named().is_some_and(|s| matches!(self.get(s), Some(ItemSig::Trait(_)))) => {
                format!(
                    "`{held}` is a trait, so a `{handle}` may hold any type that has it, and \
                     nothing says how to copy that one (spec §14.5)"
                )
            }
            _ => format!(
                "`{held}` has a `virtual` method, so a `{handle}` may hold a type derived from it, \
                 and a copy made as a `{held}` would leave the rest out (spec §14.5)"
            ),
        })
    }

    /// Why `ty` is move-only, phrased for the `help:` of a diagnostic. `None` when it is
    /// copyable after all. `name` shows a type as the program writes it.
    pub fn move_only_because(&self, ty: &Ty, name: &dyn Fn(&Ty) -> String) -> Option<String> {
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
                Some(ItemSig::Struct(s)) if s.copy.is_some() => match self.may_be_cut(ty, name) {
                    Some(why) => why,
                    None => "its `impl Clone` does not apply to these type arguments (spec §8.2)"
                        .to_owned(),
                },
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
                            let field = s.fields.iter().find(|f| !self.copyable(&f.ty));
                            let its = field.map(|f| f.name.clone()).unwrap_or_default();
                            // Through as many structs as hold it: what stands in the way is the box.
                            let why = field.and_then(|f| self.may_be_cut(&f.ty, name));
                            let why = why.map(|w| format!(", since {w}")).unwrap_or_default();
                            format!("its field `{its}` is move-only{why}")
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
    const_decls: constants::ConstDecls,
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
fn check_layered<'a>(
    ws: &'a Workspace,
    res: &'a Resolution,
    files: &'a HashMap<ModuleId, Vec<ParsedFile>>,
    map: &'a SourceMap,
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
    cx.refuse_written_types();
    cx.diags.sort_by_position();
    cx.table.elements.freeze();
    cx.table.kept.freeze();
    if ws.hot {
        let of = ["Reload", "ReloadItems"].map(|t| cx.prelude_trait(t));
        cx.table.reloads = reload::Reloads::of(&cx.table, of);
        let of = cx.prelude_trait("ReshapeItems");
        cx.table.reshapes = reload::Reshapes::of(&cx.table, of);
    }
    CheckResult { table: cx.table.into_inner(), hir: cx.hir, diagnostics: cx.diags }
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
            table: shared::Shared::new(TypeTable {
                tests: Vec::new(),
                value_tests: Vec::new(),
                benches: Vec::new(),
                exports: Vec::new(),
                sigs: Default::default(),
                elements: Default::default(),
                kept: Default::default(),
                foreign_ints: HashMap::new(),
                foreign_statics: Vec::new(),
                foreign_objects: Vec::new(),
                foreign_send: HashSet::new(),
                foreign_hooks: HashSet::new(),
                foreign_tags: HashMap::new(),
                foreign_consts: HashSet::new(),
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
                unextended_trait: None,
                synchronises_trait: None,
                handles: Vec::new(),
                std_module: None,
                thread_locals: HashSet::new(),
                not_inherited: HashSet::new(),
                impls: Vec::new(),
                impls_by_head: HashMap::new(),
                drop_impls: HashMap::new(),
                copy_impls: HashMap::new(),
                reloads: None,
                reshapes: None,
                prelude_names: HashMap::new(),
                std_structs: std::collections::HashSet::new(),
                view_structs: std::collections::HashSet::new(),
            }),
            hir: Hir::default(),
            module: ModuleId(0),
            file: FileId(0),
            param_scopes: Vec::new(),
            self_tys: Vec::new(),
            named_generics: Vec::new(),
            bounds_known: false,
            next_param: 0,
            const_decls: Default::default(),
            folded: HashMap::new(),
            folding: Vec::new(),
            circles: Vec::new(),
            const_types: HashMap::new(),
            item_type: None,
            impl_params: HashMap::new(),
            impl_at: HashMap::new(),
            written_optionals: Vec::new(),
            reuse: None,
            waiting: Vec::new(),
        };
        cx.table.copy_trait = cx.prelude_trait("Clone");
        cx.table.drop_trait = cx.prelude_trait("Drop");
        cx.table.send_trait = cx.prelude_trait("Send");
        cx.table.share_trait = cx.prelude_trait("Share");
        cx.table.reference_trait = cx.prelude_trait("Reference");
        cx.table.unextended_trait = cx.prelude_trait("Unextended");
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

    /// What is wrong with a type as it is written, said once it is known what implements what: a
    /// `void` where a value is held ([`Ctx::holds_a_value`]), and
    /// a written `T?` whose `T` is `Nullable` (spec §5.6, D-0127): the type is already the one that
    /// may hold nothing, which is what lets `if let` and `or` use it as it is. A generic's
    /// own `T?` given such a type is not written, and stays an optional like every other
    /// instance's.
    /// Whether the module being checked is for a Dazzle older than 0.7, where what 0.7 refuses and
    /// did no harm is still taken (spec §3.1, T-0938).
    pub(crate) fn is_before_0_7(&self) -> bool {
        self.ws.module(self.module).is_before(0, 7)
    }

    fn is_file_before_0_7(&self, file: FileId) -> bool {
        let of = self.res.file_module.get(&file);
        of.is_some_and(|m| self.ws.module(*m).is_before(0, 7))
    }

    fn refuse_written_types(&mut self) {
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
            if matches!(inner, Ty::Void) {
                self.diags.push(
                    Diagnostic::error(codes::TYPE_MISMATCH, "`void` is not the type of a value")
                        .at(file, span, "nothing can be held here")
                        .with_help(
                            "`void` is what a function that returns nothing returns, and what a \
                             `^void` points at (spec §5.1)",
                        ),
                );
                continue;
            }
            // `(^T)?`: a pointer may already be null, so it is not a type (spec §5.6, D-0138
            // point 5), the same rule as a `Nullable` type's, for C's empty case (T-0574).
            if matches!(inner, Ty::RawCStr) && self.is_file_before_0_7(file) {
                continue;
            }
            if matches!(inner, Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::RawCStr) {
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
                         (spec §5.6)",
                    ),
                );
                continue;
            }
            if inner.mentions_error()
                || !bound.as_ref().is_some_and(|b| self.table.implements(&inner, b))
            {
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
                     and test it with `== null`, `if let` or `or` (spec §5.6)",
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
            table: TypeTable::clone(&self.table),
            hir: self.hir.clone(),
            diags: self.diags.clone(),
            next_param: self.next_param,
            const_decls: constants::ConstDecls::clone(&self.const_decls),
            impl_params: self.impl_params.clone(),
            impl_at: self.impl_at.clone(),
            written_optionals: self.written_optionals.clone(),
            end,
            symbols: symbols_below(self.res, end),
        }
    }

    /// Start from `layer`, as if its modules had just been checked here.
    fn restore(&mut self, layer: Layer) {
        self.table = shared::Shared::new(layer.table);
        self.hir = layer.hir;
        self.diags = layer.diags;
        self.next_param = layer.next_param;
        self.const_decls = shared::Shared::new(layer.const_decls);
        self.impl_params = layer.impl_params;
        self.impl_at = layer.impl_at;
        self.written_optionals = layer.written_optionals;
    }

    /// Check the modules numbered in `layer`, every pass over all of them before the next.
    fn check_layer(
        &mut self,
        files: &'a HashMap<ModuleId, Vec<ParsedFile>>,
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
        let run = |cx: &mut Ctx<'a>, f: &dyn Fn(&mut Ctx<'a>, &'a Item)| {
            for module in ws.modules().filter(|m| in_layer(m.id)) {
                cx.module = module.id;
                if let Some(module_files) = files.get(&module.id) {
                    for pf in module_files {
                        cx.file = pf.file;
                        for item in &pf.ast.items {
                            cx.item_type = match item.kind {
                                ItemKind::Struct(_) | ItemKind::Union(_) | ItemKind::Enum(_) => {
                                    cx.symbol_of(item)
                                }
                                _ => None,
                            };
                            f(cx, item);
                        }
                    }
                }
            }
        };
        let impls_before = self.table.impls.len();
        self.bounds_known = false;
        run(self, &|cx, it| cx.collect_type_params(it));
        run(self, &|cx, it| cx.collect_trait_refs(it));
        run(self, &|cx, it| cx.collect_item(it));
        // `: Base` needs every struct's signature to exist before any base can be resolved,
        // and then the bases flattened parent-first — so it is its own pass, after 2 and
        // before any body is checked (spec §7.3, 18.32).
        run(self, &|cx, it| cx.collect_base(it));
        self.flatten_bases(&in_layer);
        run(self, &|cx, it| cx.check_base_view(it));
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
        // And every bound can be asked: the ones on what the signatures named.
        self.check_named_generics(impls_before);
        // What an exported struct holds is in its header (spec §15.5), so every field is
        // known by now.
        run(self, &|cx, it| cx.check_export(it));
        run(self, &|cx, it| cx.check_test_values(it));
        let made = self.hir.len();
        run(self, &check::item);
        self.check_waiting();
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
            for name in &f.trust.send {
                let cpp = f.header.type_named(name);
                self.table.foreign_send.extend(cpp.and_then(|c| self.res.foreign(module.id, c)));
            }
            for tagged in &f.trust.tags {
                if let Some(sym) = self.res.foreign(module.id, &tagged.cpp) {
                    self.table.foreign_tags.entry(sym).or_insert_with(|| tagged.clone());
                }
            }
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
                        no_return: false,
                        part_left_out: false,
                        entry_point: false,
                        any_thread: false,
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
                                            name: Arc::from(format!("T{i}").as_str()),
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
                        if !f.header.cpp && fields.iter().any(|x| x.read_only) {
                            self.table.foreign_consts.insert(sym);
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
                                    in_union: x.in_union,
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
                            packed: f.header.layouts.get(&d.cpp).is_some_and(|l| l.packed),
                            points_out: f.header.cpp
                                && f.header.layouts.get(&d.cpp).is_some_and(|l| l.points_out),
                            ..StructSig::default()
                        };
                        if sig.cpp_owned {
                            self.table.foreign_objects.push(sym);
                        }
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
                        methods: Box::default(),
                    },
                    // A variable keeps the type it is declared with, as a Dazzle `const`
                    // does (T-0359).
                    DeclKind::Const { ty: Some(t), value, .. } => {
                        let ty = loader_fn(self.foreign_ty(module.id, t));
                        if let (Ty::Int(i), ConstValue::Int(v)) = (&ty, value) {
                            let value = constants::Const::Int(*v, Some(*i));
                            self.const_decls.foreign.insert(sym, value);
                        }
                        ItemSig::Const(ty)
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
                        self.table.foreign_statics.push(sym);
                        let mut ty = self.foreign_ty(module.id, ty);
                        if f.trust.same_thread.contains(&d.qualified()) {
                            ty = same_thread_fn(ty);
                        } else if matches!(&ty, Ty::Optional(i) if matches!(**i, Ty::Fn { .. })) {
                            self.table.foreign_hooks.insert(sym);
                        }
                        ItemSig::Static(loader_fn(ty))
                    }
                    // A struct's or an enum's second name already leads to its symbol.
                    DeclKind::Alias { .. } => continue,
                    DeclKind::TypeName { ty } => ItemSig::TypeAlias(self.foreign_ty(module.id, ty)),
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
                no_return: false,
                part_left_out: false,
                entry_point: false,
                any_thread: false,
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
                Ty::Ptr { mutable: *mutable, inner: Arc::new(self.foreign_ty(module, pointee)) }
            }
            CType::Ref { mutable, referent } => {
                Ty::Ref { mutable: *mutable, inner: Arc::new(self.foreign_ty(module, referent)) }
            }
            CType::Array { len, elem } => {
                Ty::Array { len: *len, elem: Arc::new(self.foreign_ty(module, elem)) }
            }
            // A C function pointer may be null, as a literal or a `let` with no value leaves
            // it, and as C may hand one back: `fn(…)?`, called through `or` or `if let`
            // (spec §15.2, T-0381). It is the C pointer itself, null for `none`.
            CType::Fn { params, ret } => Ty::Optional(Arc::new(Ty::Fn {
                params: params.iter().map(|p| self.foreign_ty(module, p)).collect(),
                ret: Arc::new(self.foreign_ty(module, ret)),
                // A C function pointer says nothing of what it kills (spec §6.7), nor where
                // the library calls it: a plain `fn`, so a `#[main_thread]` function is not
                // one, unless the recipe's `same_thread` names it ([`same_thread_fn`],
                // spec §22.5, D-0151).
                kills: FnKills::Unknown,
                main_thread: ty::MainThread(false),
                // Nor that it is of this type: a loader's `void (*)(void)` is whatever the
                // name it was asked for has. So whoever calls it says so (D-0235).
                is_unsafe: ty::Unsafe(true),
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
                Ty::Slice { mutable: *mutable, elem: Arc::new(self.foreign_ty(module, elem)) }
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
        Ty::Fn { params, ret, kills, is_unsafe, view, .. } => Some(Ty::Fn {
            params: params.clone(),
            ret: ret.clone(),
            kills: kills.clone(),
            main_thread: ty::MainThread(true),
            is_unsafe: *is_unsafe,
            view: *view,
        }),
        _ => None,
    };
    match &ty {
        Ty::Optional(inner) => on_main(inner).map(|f| Ty::Optional(Arc::new(f))).unwrap_or(ty),
        // A global table of them, `extern Hook hooks[4];`.
        Ty::Array { len, elem } => {
            Ty::Array { len: *len, elem: Arc::new(same_thread_fn((**elem).clone())) }
        }
        other => on_main(other).unwrap_or(ty),
    }
}

/// A function pointer a global variable holds, or a macro names, as a loader's are: glad's
/// `glClear` is `#define glClear glad_glClear` over a global the loader fills. It stays a
/// plain `fn`, called as a function is, rather than `fn(…)?` at every OpenGL call: the user
/// is to decide whether it is (T-0381).
fn loader_fn(ty: Ty) -> Ty {
    // Read, it is Dazzle's to call, on the main thread, as it was before a C function pointer
    // became a plain `fn` (D-0151). What is stored in one is C's to call, wherever that is
    // (`TypeTable::foreign_hooks`).
    let ty = if matches!(ty, Ty::Array { .. }) { ty } else { same_thread_fn(ty) };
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
    pub(crate) table: shared::Shared<TypeTable>,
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
    /// What `Self` is in each scope [`Ctx::push_params`] pushed, where that scope says.
    pub(crate) self_tys: Vec<Option<Ty>>,
    /// The generics a layer's signatures named, held to their bounds once every `impl` and
    /// field of the layer is known ([`Ctx::check_named_generics`]), and whether they are.
    pub(crate) named_generics: Vec<bounds::NamedGeneric>,
    pub(crate) bounds_known: bool,
    next_param: u32,
    /// Every constant declared: kept so array lengths, enum values and un-annotated constants
    /// can be folded before any body is checked, across modules and in any declaration order
    /// (spec §5.3, §7.4, §8.3).
    const_decls: shared::Shared<constants::ConstDecls>,
    /// The values of those already asked for, and the types their values gave them.
    folded: HashMap<constants::ConstKey, constants::Folded>,
    /// The constants being worked out, each needed by the one before.
    folding: Vec<constants::ConstKey>,
    /// Those found to need each other (T-1283).
    circles: Vec<constants::Circle>,
    const_types: HashMap<SymbolId, Ty>,
    /// The struct, union or enum whose declaration is being read, which its `Self` names.
    pub(crate) item_type: Option<SymbolId>,
    /// An `impl`'s parameters from pass 0, until pass 1 builds its [`ImplSig`]. An
    /// implementation has no symbol, so it is keyed by where it is written, and what it is.
    pub(crate) impl_params: HashMap<ImplKey, Vec<ParamDef>>,
    /// Where each `impl` landed in [`TypeTable::impls`], by the same key.
    pub(crate) impl_at: HashMap<ImplKey, usize>,
    /// Each `T?` written over a named type or a parameter, checked once every `impl` is
    /// known ([`Ctx::refuse_written_types`]).
    pub(crate) written_optionals: Vec<(FileId, Span, Ty)>,
    /// The bodies an earlier check of this program kept, while the program's own layer is
    /// checked for the editor ([`check_from_reusing`]).
    pub(crate) reuse: Option<reuse::Session>,
    /// The function bodies the last pass has come to, checked once it is over ([`bodies`]).
    waiting: Vec<bodies::Waiting<'a>>,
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
    res.spelling_in_file(file, sym).join("::")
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
        // reference to an optional (T-0323), and `const &str?` as much (T-0611); so would
        // `[2]i32?` as an array of them (T-1530).
        Ty::Optional(i)
            if matches!(
                **i,
                Ty::Ref { .. }
                    | Ty::Fn { .. }
                    | Ty::ConstStr
                    | Ty::CStr
                    | Ty::ConstCStr
                    | Ty::ConstSlice(_)
                    | Ty::Array { .. }
                    | Ty::Ptr { .. }
                    | Ty::OwnPtr { .. }
                    | Ty::RawCStr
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
        Ty::Fn { params, ret, kills, main_thread, is_unsafe, view } => {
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
                "{}{}{}fn({}) {ret}{clauses}",
                if main_thread.0 { "#[main_thread] " } else { "" },
                if is_unsafe.0 { "unsafe " } else { "" },
                if *view { "view " } else { "" },
                params.join(", "),
            )
        }
        Ty::Builtin(b) => b.name().to_owned(),
        _ if t.is_own_self() => "Self".to_owned(),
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
                    name: Arc::from(name.as_str()),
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

    /// `t` as written in `file` of `module`, which need not be the one being read.
    fn lower_type_in(&mut self, t: &Type, module: ModuleId, file: FileId) -> Ty {
        let saved = (self.module, self.file);
        (self.module, self.file) = (module, file);
        let ty = self.lower_type(t);
        (self.module, self.file) = saved;
        ty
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
        for e in errors.into_iter().filter(|e| !e.message.is_empty()) {
            self.error_help(e.code, e.span, e.message, e.label, e.help);
        }
    }

    /// Bring the parameters pass 0 allocated for `sym` into scope. Always pushes a scope,
    /// even an empty one, so every `push` has exactly one `pop`.
    pub(crate) fn push_declared_params(&mut self, sym: SymbolId) {
        let defs = self.table.type_params.get(&sym).cloned().unwrap_or_default();
        self.push_params(&defs);
        if self.res.symbol(sym).kind != SymbolKind::Fn {
            self.set_self_ty(self.self_type_of(sym));
        }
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
        self.self_tys.push(None);
    }

    /// Say what `Self` is in the scope pushed last.
    pub(crate) fn set_self_ty(&mut self, ty: Ty) {
        if let Some(last) = self.self_tys.last_mut() {
            *last = Some(ty);
        }
    }

    pub(crate) fn pop_params(&mut self) {
        self.param_scopes.pop();
        self.self_tys.pop();
    }

    pub(crate) fn param_in_scope(&self, name: &str) -> Option<Ty> {
        self.param_scopes.iter().rev().find_map(|s| s.get(name).cloned())
    }

    // --- resolving syntax types into `Ty` ---------------------------------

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
                let what = match other {
                    SymbolKind::Namespace => format!("a {}", self.res.describe(sym)),
                    _ => other.describe_a(),
                };
                self.error(
                    codes::TYPE_MISMATCH,
                    span,
                    format!("`{name}` is {what} and cannot be used as a type"),
                    "not a type",
                );
                Ty::Error
            }
        }
    }

    // --- signature collection ---------------------------------------------

    /// The symbol `item` declares. `None` for the second of two with one name, whose signature
    /// would replace the first's, and the first's body be held to it (T-1102).
    pub(crate) fn symbol_of(&self, item: &Item) -> Option<SymbolId> {
        let name = match &item.kind {
            // Removed by the driver before this phase (spec §12.10).
            ItemKind::CfgIf(_) => return None,
            ItemKind::Fn(f) => &f.name,
            ItemKind::Struct(s) => &s.name,
            ItemKind::Union(u) => &u.name,
            ItemKind::Enum(e) => &e.name,
            ItemKind::Trait(t) => &t.name,
            ItemKind::Const(c) => &c.name,
            ItemKind::Static(s) => &s.name,
            ItemKind::Macro(m) => &m.name,
            ItemKind::Impl(_)
            | ItemKind::Events(_)
            | ItemKind::MacroInvocation(_)
            | ItemKind::Error => return None,
        };
        let sym = self.res.lookup_own(self.module, self.file, &name.name)?;
        if self.res.redefined.contains(&sym) {
            let first = self.res.symbol(sym);
            return (first.file == self.file && first.span == name.span).then_some(sym);
        }
        Some(sym)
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

impl Ctx<'_> {
    /// Each variant of a `#[flags]` enum is zero or a single bit (spec §7.4, D-0175). One
    /// without `= n` is one more than the one before, as in any enum, so `Up, Down, Left` is
    /// 0, 1, 2, and the third is two flags at once.
    fn flags_variants_are_bits(&mut self, e: &dz_ast::EnumDecl, values: &[Option<i128>]) {
        let mut next: i128 = 0;
        for (v, value) in e.variants.iter().zip(values) {
            let n = match (value, &v.value) {
                (Some(n), _) => *n,
                // Its value is an error, which `check_enum` says.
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
