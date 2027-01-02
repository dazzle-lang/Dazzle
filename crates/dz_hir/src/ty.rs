//! Type representation (spec §5).

use std::sync::Arc;

use dz_resolve::SymbolId;
use dz_span::Span;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IntTy {
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    Isize,
    Usize,
}

impl IntTy {
    pub fn name(&self) -> &'static str {
        match self {
            IntTy::I8 => "i8",
            IntTy::I16 => "i16",
            IntTy::I32 => "i32",
            IntTy::I64 => "i64",
            IntTy::U8 => "u8",
            IntTy::U16 => "u16",
            IntTy::U32 => "u32",
            IntTy::U64 => "u64",
            IntTy::Isize => "isize",
            IntTy::Usize => "usize",
        }
    }

    pub fn is_signed(&self) -> bool {
        matches!(self, IntTy::I8 | IntTy::I16 | IntTy::I32 | IntTy::I64 | IntTy::Isize)
    }

    /// Inclusive range of representable values, using `i128` so `u64` fits.
    /// The values the type holds on a target whose pointers are `pointer_bits` wide, which
    /// is the width of `isize` and `usize` (spec §5.1): 32 on the web, so a `usize` literal
    /// past `u32::MAX` is refused there (T-0660).
    pub fn range(&self, pointer_bits: u32) -> (i128, i128) {
        let narrow = pointer_bits <= 32;
        match self {
            IntTy::I8 => (i8::MIN as i128, i8::MAX as i128),
            IntTy::I16 => (i16::MIN as i128, i16::MAX as i128),
            IntTy::I32 => (i32::MIN as i128, i32::MAX as i128),
            IntTy::Isize if narrow => (i32::MIN as i128, i32::MAX as i128),
            IntTy::Usize if narrow => (0, u32::MAX as i128),
            IntTy::I64 | IntTy::Isize => (i64::MIN as i128, i64::MAX as i128),
            IntTy::U8 => (0, u8::MAX as i128),
            IntTy::U16 => (0, u16::MAX as i128),
            IntTy::U32 => (0, u32::MAX as i128),
            IntTy::U64 | IntTy::Usize => (0, u64::MAX as i128),
        }
    }

    pub fn from_name(name: &str) -> Option<IntTy> {
        Some(match name {
            "i8" => IntTy::I8,
            "i16" => IntTy::I16,
            "i32" => IntTy::I32,
            "i64" => IntTy::I64,
            "u8" => IntTy::U8,
            "u16" => IntTy::U16,
            "u32" => IntTy::U32,
            "u64" => IntTy::U64,
            "isize" => IntTy::Isize,
            "usize" => IntTy::Usize,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FloatTy {
    F32,
    F64,
}

impl FloatTy {
    pub fn name(&self) -> &'static str {
        match self {
            FloatTy::F32 => "f32",
            FloatTy::F64 => "f64",
        }
    }
}

/// A struct the language provides rather than the stdlib (spec §12.7).
///
/// It is not `Ty::Named`, because a `Named` is a `SymbolId` and this is declared
/// nowhere: synthesising a fake symbol for it would put two kinds of thing in the symbol
/// table and make every consumer ask which it had. `Error` was one too, until it came to
/// own its message and became `std`'s struct (T-0617).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BuiltinTy {
    /// `SourceLocation` — where an error or a panic came from (spec §12.7).
    SourceLocation,
}

impl BuiltinTy {
    pub fn name(&self) -> &'static str {
        match self {
            BuiltinTy::SourceLocation => "SourceLocation",
        }
    }

    pub fn from_name(name: &str) -> Option<BuiltinTy> {
        match name {
            "SourceLocation" => Some(BuiltinTy::SourceLocation),
            _ => None,
        }
    }

    /// The fields, in declaration order, exactly as spec §12.7 writes them.
    pub fn fields(&self) -> Vec<(&'static str, Ty)> {
        match self {
            BuiltinTy::SourceLocation => vec![
                ("file", Ty::ConstCStr),
                ("function", Ty::ConstCStr),
                ("line", Ty::Int(IntTy::U32)),
                ("column", Ty::Int(IntTy::U32)),
            ],
        }
    }
}

/// A generic parameter, as seen from **inside** the body that declares it (spec §8.1).
///
/// The whole point of definition-site generics is that a generic body is checked once,
/// against its bounds, so `T` has to be a type the checker can reason about — not a hole.
/// `Ty::Error` was standing in for one until M6, and because `Ty::Error` is compatible with
/// everything, generic bodies had to be skipped rather than checked.
///
/// Identity is [`Param::id`] and nothing else: two parameters written `T` in two different
/// declarations are different types. The name rides along only so a type can be rendered
/// for a diagnostic without a side table; a declared parameter's bounds live in `dz_check`'s
/// table, since only the checker needs them.
#[derive(Clone, Debug)]
pub struct Param {
    pub id: u32,
    pub name: Arc<str>,
    /// `view T`, or a trait's `view type Item`: it may be given a view, so a value of it is
    /// placed as a reference is (spec §6.7, D-0093). Not part of the identity.
    pub view: bool,
    /// `..T`: a pack, standing for any number of types (spec §8.7). It appears only as an
    /// element of a list — a tuple's parts, a function type's parameters, a generic's
    /// arguments — where it means "the pack's types, spliced in here", and it is solved to
    /// a [`Ty::Tuple`] of them, which [`substitute`] splices. Not part of the identity.
    pub pack: bool,
    /// `ref A`: given only a `&T` or a `&mut T` (spec §22.8), so a `&mut A::Target` is an
    /// `A` whichever it is. Not part of the identity.
    pub reference: bool,
    /// For a `#for`'s field type, `f::Type` (spec §13.6), what the loop says every field's
    /// type implements. No declaration has it, so it is here rather than in the table, and a
    /// body kept from an earlier analysis brings it along. Not part of the identity.
    pub bounds: Option<Arc<[TraitRef]>>,
}

/// One trait applied to arguments: `Ord`, `Mul<f32>`, `Iterate` (spec §7.6, §11.2).
///
/// The arguments matter. `Mul<f32>` and `Mul<Vec3>` are different obligations, and reading
/// `mul`'s signature off the first has to give `fn mul(&self, rhs: &f32) -> Output` — so a
/// bare `SymbolId` is not enough to say what a bound or an implementation means.
#[derive(Clone, Debug)]
pub struct TraitRef {
    pub trait_sym: SymbolId,
    /// Positional, already filled in from the trait's parameter defaults where the source
    /// left them out, so this is always as long as the trait's parameter list.
    pub args: Vec<Ty>,
    pub span: Span,
}

impl PartialEq for Param {
    fn eq(&self, other: &Param) -> bool {
        self.id == other.id
    }
}

/// The bit that marks a pack's element parameter: the element of the pack whose id is `n`
/// has the id `n | ELEMENT`, so it needs no table to be found or to find its bounds.
pub const ELEMENT: u32 = 1 << 30;

/// The bit that marks the type of a `#for`'s field: the `n`th loop of a body has the id
/// `n | FIELD`, which no other body sees, since a loop's field is named only inside it.
pub const FIELD: u32 = 1 << 29;

/// The id of the marker [`Ty::own_self`] ends its arguments with. No declaration has it.
const OWN_SELF: u32 = 1 << 28;

impl Param {
    /// `f::Type` in the body of `#for f: … in T::fields` (spec §13.6), the `n`th such loop of
    /// its function: every field's type in turn, of which only `bounds` are known.
    pub fn field(n: u32, name: &str, view: bool, bounds: Arc<[TraitRef]>) -> Param {
        Param {
            id: n | FIELD,
            name: Arc::from(format!("{name}::Type")),
            view,
            pack: false,
            reference: false,
            bounds: Some(bounds),
        }
    }

    /// Whether this is the type of a `#for`'s field, [`Param::field`].
    pub fn is_field(&self) -> bool {
        self.id & FIELD != 0
    }

    /// The one type of a pack that a pattern repeated over it is checked with, `A` in
    /// `..Option<A>`: named as the pack, bounded as it is, and no pack itself (spec §8.7).
    pub fn element(&self) -> Param {
        Param {
            id: self.id | ELEMENT,
            name: self.name.clone(),
            view: self.view,
            pack: false,
            reference: self.reference,
            bounds: None,
        }
    }

    /// The id whose declaration says what this parameter may do: its own, or for a pack's
    /// element, the pack's.
    pub fn declared(&self) -> u32 {
        self.id & !ELEMENT
    }

    /// Whether this is a pack's element, [`Param::element`].
    pub fn is_element(&self) -> bool {
        self.id & ELEMENT != 0
    }
}

/// `..R`, where `R` mentions a pack's element: one `R` for each type of the pack, as C++
/// writes `Option<Ts>...` (spec §8.7). It stands only in a list, as a pack does, and it is
/// spliced as one: `(..Option<A>)` with `A` the pack `i32, f64` is `(i32?, f64?)`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Each {
    pub pack: Param,
    pub ty: Ty,
}

impl Eq for Param {}

/// An associated type named off a type: `T::Item`, where `T: Iterate` (spec §8.5).
///
/// While `on` is a generic parameter — or itself a projection of one — nobody has chosen
/// the type yet, and it stays a `Proj`: two projections of the same base through the same
/// trait are the same type, and otherwise all that is known of it is the bounds the trait
/// puts on the associated type. Once `on` is concrete, the implementation for it says what
/// the type is, and the checker's `normalize` replaces the projection with that. So no
/// projection survives monomorphization.
///
/// The trait is part of the identity, arguments included: a `T: Mul<f32> + Mul<Vec2>` has
/// two `Output`s, one per implementation (spec §18.29).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Proj {
    pub on: Ty,
    pub trait_sym: SymbolId,
    pub trait_args: Vec<Ty>,
    pub name: Arc<str>,
}

/// A function type's `in` and `kills` clauses (spec §6.7), as written, with the names of the
/// parameters they are rooted at: a function type's clauses are resolved where they are
/// read, as a signature's are (`dz_check::ties::fn_type_sig`). A function item's value
/// carries its own signature's clauses, which is how storing it checks against the type's.
#[derive(Clone, Debug)]
pub enum FnKills {
    /// No `kills` path is a promise to kill nothing; no `in` path, that the result is in
    /// its one view input, as a declaration's is.
    Known {
        names: Arc<[String]>,
        results: Arc<[dz_ast::TiePath]>,
        paths: Arc<[dz_ast::TiePath]>,
        /// The statics its paths name, as written and as resolved where they were (§6.7).
        statics: Arc<[(Vec<String>, SymbolId)]>,
        /// `sends s to xs`: what a function stored in it may hand from one input to another
        /// (D-0097, T-0202). None is a promise to send nothing.
        sends: Arc<[dz_ast::Send]>,
        /// `-> String in xs@home`: whose home an owned result may be in. None is a promise
        /// that the result is built where its caller keeps it.
        homes: Arc<[dz_ast::TiePath]>,
        /// `lends w`: the parameters a function stored in it may let another thread
        /// change (spec §22.12). None is a promise to lend nothing.
        lends: Arc<[dz_ast::TiePath]>,
        /// The type each keyed step of its paths names, `m@[List<T>]`, by the step's span,
        /// as its signature's `tie_keys` are, for the type arguments the value was named
        /// with: a call through it resolves those steps by them (spec §22.8, T-0284).
        keys: Arc<[(dz_span::Span, Ty)]>,
    },
    /// A pointer to a C or C++ function, whose header says nothing: a call through it kills
    /// everything reachable through its `&mut` and `^mut` arguments.
    Unknown,
}

impl FnKills {
    /// The clauses of a function type that names none: it kills nothing.
    pub fn none() -> Self {
        FnKills::Known {
            names: Arc::from([]),
            results: Arc::from([]),
            paths: Arc::from([]),
            statics: Arc::from([]),
            sends: Arc::from([]),
            homes: Arc::from([]),
            lends: Arc::from([]),
            keys: Arc::from([]),
        }
    }

    /// The clauses with each keyed step's type mapped by `f`, as a function type's
    /// parameters are when it is substituted.
    /// Its clauses as [`covered`] reads them; none for a pointer from C.
    fn side(&self) -> Side<'_> {
        match self {
            FnKills::Known { names, statics, keys, .. } => Side { names, statics, keys },
            FnKills::Unknown => Side { names: &[], statics: &[], keys: &[] },
        }
    }

    /// Whether one of its paths starts at no parameter and no static, which is reported where
    /// the type is written (`DZ0562`). Such a clause covers nothing, not even itself, so the
    /// type fits no other and a mismatch says nothing more (T-1373).
    pub fn unresolved(&self) -> bool {
        let FnKills::Known { names, results, paths, statics, sends, homes, lends, .. } = self
        else {
            return false;
        };
        let handed = sends.iter().flat_map(|s| [&s.what, &s.to]);
        let all = results.iter().chain(&**paths).chain(&**homes).chain(&**lends).chain(handed);
        all.into_iter().any(|p| root_of(names, statics, p).is_none())
    }

    pub fn map_keys(&self, f: impl Fn(&Ty) -> Ty) -> FnKills {
        match self {
            FnKills::Known { keys, .. } if !keys.is_empty() => {
                let mut out = self.clone();
                if let FnKills::Known { keys: k, .. } = &mut out {
                    *k = keys.iter().map(|(span, ty)| (*span, f(ty))).collect();
                }
                out
            }
            _ => self.clone(),
        }
    }

    /// Whether a function promising `self` fits where `wider` is promised, for parameters
    /// `params`: it kills no more ([`FnKills::kills_within`]), its result points into no
    /// more ([`FnKills::results_within`]), it sends no more ([`FnKills::sends_within`]),
    /// its result is in no more homes ([`FnKills::homes_within`]), and it lends no more
    /// ([`FnKills::lends_within`]).
    pub fn within(&self, wider: &FnKills, params: &[Ty]) -> bool {
        self.kills_within(wider, params)
            && self.results_within(wider, params)
            && self.sends_within(wider)
            && self.homes_within(wider)
            && self.lends_within(wider)
    }

    /// Whether every parameter `self` lends is one `wider` lends, by position (spec
    /// §22.12). A caller through `wider` places and keeps apart by its clause alone, and
    /// a pointer to a C function has none, so only what lends nothing fits there.
    pub fn lends_within(&self, wider: &FnKills) -> bool {
        let FnKills::Known { lends: narrow, .. } = self else { return true };
        match wider {
            FnKills::Unknown => narrow.is_empty(),
            FnKills::Known { lends: broad, .. } => {
                covered(self.side().unstatic(), narrow, wider.side().unstatic(), broad)
            }
        }
    }

    /// Whether every pair `self` sends is one `wider` sends, or under one on both sides,
    /// parameter by position (D-0097, T-0202). A pointer from C sends nothing a clause can
    /// name, and fits only where nothing can be killed, which `kills_within` holds it to.
    pub fn sends_within(&self, wider: &FnKills) -> bool {
        let (FnKills::Known { sends: narrow, .. }, FnKills::Known { sends: broad, .. }) =
            (self, wider)
        else {
            return true;
        };
        let one = std::slice::from_ref;
        let (mine, theirs) = (self.side(), wider.side());
        narrow.iter().all(|n| {
            broad.iter().any(|b| {
                covered(mine, one(&n.what), theirs, one(&b.what))
                    && covered(mine, one(&n.to), theirs, one(&b.to))
            })
        })
    }

    /// Whether every home `self`'s result may be in is one `wider`'s may be in, or under one
    /// (D-0097, T-0202): a part's home is never shorter than its owner's, so `xs@home` covers
    /// `xs.items@home`. With none, a result is built where its caller keeps it, which fits
    /// any type.
    pub fn homes_within(&self, wider: &FnKills) -> bool {
        let (FnKills::Known { homes: narrow, .. }, FnKills::Known { homes: broad, .. }) =
            (self, wider)
        else {
            return true;
        };
        let broad: Vec<dz_ast::TiePath> = broad.iter().map(without_home).collect();
        narrow.iter().all(|n| covered(self.side(), &[without_home(n)], wider.side(), &broad))
    }

    /// Whether every path `self` kills is one `wider` names, or under one. Unknown kills
    /// fit only where nothing can be killed, a type with no `&mut` or `^mut` parameter. A
    /// pointer C calls stands for a kill of anything its arguments reach, and for none of a
    /// static, which no call into C says (T-1144).
    pub fn kills_within(&self, wider: &FnKills, params: &[Ty]) -> bool {
        match (self, wider) {
            (_, FnKills::Unknown) => self.kills_no_static(),
            (FnKills::Unknown, FnKills::Known { .. }) => !params.iter().any(|p| {
                matches!(
                    p,
                    Ty::Ref { mutable: true, .. }
                        | Ty::Ptr { mutable: true, .. }
                        | Ty::Slice { mutable: true, .. }
                )
            }),
            (FnKills::Known { paths: narrow, .. }, FnKills::Known { paths: broad, .. }) => {
                covered(self.side(), narrow, wider.side(), broad)
            }
        }
    }

    /// Its `kills` paths under the statics that `keep` names, and no other clause.
    pub fn of_statics(&self, keep: impl Fn(SymbolId) -> bool) -> FnKills {
        let FnKills::Known { names, paths, statics, keys, .. } = self else {
            return FnKills::none();
        };
        let kept = |p: &&dz_ast::TiePath| matches!(root_of(names, statics, p), Some(At::Static(s)) if keep(s));
        let mut out = FnKills::none();
        if let FnKills::Known { names: n, paths: p, statics: s, keys: k, .. } = &mut out {
            *p = paths.iter().filter(kept).cloned().collect();
            (*n, *s, *k) = (names.clone(), statics.clone(), keys.clone());
        }
        out
    }

    /// Whether no path of its `kills` is under a static.
    pub fn kills_no_static(&self) -> bool {
        let FnKills::Known { names, paths, statics, .. } = self else { return true };
        !paths.iter().any(|p| matches!(root_of(names, statics, p), Some(At::Static(_))))
    }

    /// Each place its `in` names, with the parameter it is under, and for each of `wider`'s that it is
    /// within, how many of its steps come to that one's `@*`: `None` for a place they both name.
    pub fn results_under<'a>(
        &'a self,
        wider: &FnKills,
        params: &[Ty],
    ) -> Vec<(&'a dz_ast::TiePath, usize, Vec<Option<usize>>)> {
        let (FnKills::Known { names, results, .. }, FnKills::Known { names: n, results: r, .. }) =
            (self, wider)
        else {
            return Vec::new();
        };
        let (Some(mine), Some(theirs)) =
            (result_places(names, results, params), result_places(n, r, params))
        else {
            return Vec::new();
        };
        let (k1, k2) = (self.side().keys, wider.side().keys);
        let under =
            |place, there| reaches(place, k1, there, k2).then(|| there.2.then_some(there.1.len()));
        // With no `in` written, its one view is named whole.
        let places = results.iter().zip(mine);
        places
            .map(|(p, m)| (p, m.0, theirs.iter().filter_map(|t| under(m, *t)).collect()))
            .collect()
    }

    /// Whether everything `self`'s result may point into, by its `in` or by elision, is
    /// something `wider`'s may point into, or under it. Where either side cannot say (no
    /// `in` and other than one view input, or a pointer from C), it fits: that signature
    /// has its own error, or points into C's memory, which no tie names.
    pub fn results_within(&self, wider: &FnKills, params: &[Ty]) -> bool {
        let (
            FnKills::Known { names: mine, results: narrow, keys: k1, .. },
            FnKills::Known { names: theirs, results: broad, keys: k2, .. },
        ) = (self, wider)
        else {
            return true;
        };
        // A place is its own bytes, so a narrower `in` is the same place; one that may be
        // anywhere under a place, `@*` or no `in`, allows any place under it (T-0460).
        match (result_places(mine, narrow, params), result_places(theirs, broad, params)) {
            (Some(narrow), Some(broad)) => {
                narrow.iter().all(|p| broad.iter().any(|q| reaches(*p, k1, *q, k2)))
            }
            _ => true,
        }
    }
}

/// Where a path is rooted: a parameter's position, or a static (spec §6.7).
#[derive(PartialEq)]
enum At {
    Param(usize),
    Static(SymbolId),
}

/// A path's root among `names`, the parameters, or else among `statics`.
fn root_of(
    names: &[String],
    statics: &[(Vec<String>, SymbolId)],
    p: &dz_ast::TiePath,
) -> Option<At> {
    if p.module.is_empty() {
        if let Some(i) = names.iter().position(|n| *n == p.root.name) {
            return Some(At::Param(i));
        }
    }
    let written: Vec<&str> =
        p.module.iter().map(|m| m.name.as_str()).chain([p.root.name.as_str()]).collect();
    statics
        .iter()
        .find(|(s, _)| s.iter().map(String::as_str).eq(written.iter().copied()))
        .map(|(_, sym)| At::Static(*sym))
}

/// Whether every path in `narrow`, rooted at a parameter in `mine` or a static, is under one
/// in `broad` rooted at the same parameter's position in `theirs`, or the same static.
fn covered(
    mine: Side<'_>,
    narrow: &[dz_ast::TiePath],
    theirs: Side<'_>,
    broad: &[dz_ast::TiePath],
) -> bool {
    narrow.iter().all(|p| {
        let at = root_of(mine.names, mine.statics, p);
        broad.iter().any(|q| {
            at.is_some()
                && root_of(theirs.names, theirs.statics, q) == at
                && q.steps.len() <= p.steps.len()
                && q.steps
                    .iter()
                    .zip(&p.steps)
                    .all(|(a, b)| same_step((a, theirs.keys), (b, mine.keys)))
        })
    })
}

/// One function type's clauses, as [`covered`] reads them: what their paths are rooted at, and
/// the type each keyed step names.
#[derive(Clone, Copy)]
struct Side<'a> {
    names: &'a [String],
    statics: &'a [(Vec<String>, SymbolId)],
    keys: &'a [(dz_span::Span, Ty)],
}

impl Side<'_> {
    /// Paths rooted at parameters only, as a `lends` clause is.
    fn unstatic(self) -> Self {
        Side { statics: &[], ..self }
    }
}

/// A parameter, the steps under it, and whether it is anywhere under those ([`result_places`]).
type ResultPlace<'a> = (usize, &'a [dz_ast::TieStep], bool);

/// Whether `narrow` is a place of `wide`: a place is its own bytes, so it is the same one, or any under
/// one that says anywhere (T-0460). Each comes with the types its keyed steps name.
fn reaches(
    (at, steps, anywhere): ResultPlace<'_>,
    mine: &[(dz_span::Span, Ty)],
    (there, wide, everywhere): ResultPlace<'_>,
    theirs: &[(dz_span::Span, Ty)],
) -> bool {
    let fits =
        if everywhere { wide.len() <= steps.len() } else { !anywhere && wide.len() == steps.len() };
    at == there && fits && wide.iter().zip(steps).all(|(a, b)| same_step((a, theirs), (b, mine)))
}

/// Where a result may point, as parameter positions and the steps below them: each `in`
/// path, or, with none written, the one parameter that is a view, as a whole (spec §6.7).
/// `None` when that cannot be said: a path naming no parameter, or no `in` and other than
/// one view input.
fn result_places<'a>(
    names: &[String],
    written: &'a [dz_ast::TiePath],
    params: &[Ty],
) -> Option<Vec<ResultPlace<'a>>> {
    if !written.is_empty() {
        return written
            .iter()
            .map(|p| {
                let at = names.iter().position(|n| *n == p.root.name)?;
                // `@*` names anywhere under the path before it.
                let anywhere =
                    matches!(p.steps.last(), Some(dz_ast::TieStep::Tie(t)) if t.name == "*");
                let steps = if anywhere { &p.steps[..p.steps.len() - 1] } else { &p.steps[..] };
                Some((at, steps, anywhere))
            })
            .collect();
    }
    let views: Vec<usize> = params
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            matches!(t, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::Slice { .. } | Ty::Str | Ty::CStr)
        })
        .map(|(i, _)| i)
        .collect();
    match views[..] {
        // With no `in`, in its one view input whole: anywhere under it.
        [one] => Some(vec![(one, &[][..], true)]),
        _ => None,
    }
}

/// `path` without a trailing `@home`: the owner whose home it names (D-0097).
pub fn without_home(path: &dz_ast::TiePath) -> dz_ast::TiePath {
    let mut p = path.clone();
    if matches!(p.steps.last(), Some(dz_ast::TieStep::Tie(t)) if t.name == "home") {
        p.steps.pop();
    }
    p
}

/// Whether two steps are the same, each with the keys of the clauses it is in: a keyed step,
/// `@[List<T>]`, by the type it names there, so a generic function's clause read for `T =
/// i32` is the one a function type writes as `@[List<i32>]` (spec §22.8, T-0284).
fn same_step(
    (a, ka): (&dz_ast::TieStep, &[(dz_span::Span, Ty)]),
    (b, kb): (&dz_ast::TieStep, &[(dz_span::Span, Ty)]),
) -> bool {
    use dz_ast::TieStep::*;
    let key = |keys: &[(dz_span::Span, Ty)], at: &dz_span::Span| {
        keys.iter().find(|(s, _)| s == at).map(|(_, t)| t.clone())
    };
    match (a, b) {
        (Field(x), Field(y)) | (Tie(x), Tie(y)) => x.name == y.name,
        (Elements(_), Elements(_)) => true,
        (Keyed(_, x, _), Keyed(_, y, _)) => match (key(ka, x), key(kb, y)) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        },
        _ => false,
    }
}

/// Not part of a type's identity (see [`Ty::Fn`]).
impl PartialEq for FnKills {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for FnKills {}

/// Whether a function type is `#[main_thread] fn(…)`: one that may hold a function that runs
/// on the main thread only (spec §22.5). Not part of a type's identity, as `kills` is not: it
/// changes neither the C++ type nor an instance, and [`assignable`] is where it counts.
#[derive(Clone, Copy, Debug, Default)]
pub struct MainThread(pub bool);

impl PartialEq for MainThread {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for MainThread {}

/// Whether a function type is `unsafe fn(…)`: one that may hold a function whose call is
/// vouched for, an `unsafe fn` or a pointer C gave, which nothing says is of the type its
/// declaration has (spec §5.4, §15.2, D-0235). Not part of a type's identity, as
/// [`MainThread`] is not; [`assignable`] and [`same_clauses`] are where it counts.
#[derive(Clone, Copy, Debug, Default)]
pub struct Unsafe(pub bool);

impl PartialEq for Unsafe {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Unsafe {}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Ty {
    /// A type that could not be determined. Already reported, and compatible with
    /// everything so one mistake does not cascade.
    Error,
    /// The type of an expression that never produces a value (`return`, `break`, `panic`).
    Never,
    Void,
    Bool,
    Char,
    Int(IntTy),
    Float(FloatTy),
    Str,
    /// `const str`: a `str` whose bytes are in static storage — a literal's, a constant's —
    /// so nothing ever kills it (spec §5.3, §6.7). The same C++ type as `str`; a value of it
    /// reads as a `str` wherever a `const str` is not wanted.
    ConstStr,
    /// `const &[]T`: a slice of elements in static storage, such as reflection's tables, so
    /// nothing ever kills it and it is no view (spec §5.3, §6.7). The same C++ type as a
    /// read-only slice, and read as one wherever a `const &[]T` is not wanted.
    ConstSlice(Arc<Ty>),
    /// `&cstr`: a C string borrowed from what owns it, a `String` say, and tied to it like
    /// any reference (spec §5.3, D-0093). The C++ is `const char*`.
    CStr,
    /// `const &cstr`: a C string in static storage, a literal's, which nothing kills. Read as
    /// a `&cstr` wherever a `const &cstr` is not wanted.
    ConstCStr,
    /// `^cstr`: C's own pointer to a C string, which may be null and has no tie: what a C
    /// function returns, and what a C `const char*` parameter takes (spec §15.2).
    RawCStr,
    /// An integer literal that has not met a typing context yet (spec §2.5).
    IntLit,
    /// A float literal that has not met a typing context yet.
    FloatLit,
    /// `^T` and `^mut T`. Writability is in the type, as for a reference and a slice: a
    /// `^T` is only read through, a `^mut T` written through too (spec §5.2, §18.37).
    Ptr {
        mutable: bool,
        inner: Arc<Ty>,
    },
    /// `own ^T` and `own ^mut T`: a pointer its holder must release (spec §6.5).
    OwnPtr {
        mutable: bool,
        inner: Arc<Ty>,
    },
    Ref {
        mutable: bool,
        inner: Arc<Ty>,
    },
    Optional(Arc<Ty>),
    Fallible(Arc<Ty>),
    /// `[n]T` — a fixed-size value type (spec §5.3).
    Array {
        len: u64,
        elem: Arc<Ty>,
    },
    /// `[]T` and `[]mut T`. Writability is part of the type, exactly as it is for a
    /// reference: a `[]T`'s elements cannot be written however the slice is bound, and a
    /// `[]mut T` satisfies a `[]T` while the reverse does not (spec §5.3, §18.22).
    Slice {
        mutable: bool,
        elem: Arc<Ty>,
    },
    Tuple(Vec<Ty>),
    /// The value of `a..b`; iterating one yields the element type (spec §10.4).
    Range(Arc<Ty>),
    Fn {
        params: Vec<Ty>,
        ret: Arc<Ty>,
        /// The most a function stored in it may kill (spec §6.7). Not part of the type's
        /// identity, so it changes neither the C++ type nor an instance; [`assignable`] is
        /// where it counts.
        kills: FnKills,
        /// `#[main_thread] fn(…)` (spec §22.5), likewise not part of its identity.
        main_thread: MainThread,
        /// `unsafe fn(…)`, called only in `unsafe` (spec §5.4, D-0235), likewise not part of
        /// its identity.
        is_unsafe: Unsafe,
        /// `view fn(…)`: a closure or a function, a code pointer and the captures' address
        /// (spec §7.8). Part of the identity, since it is another C type; a plain function
        /// converts to the `view fn` of its signature, never the reverse.
        view: bool,
    },
    /// A struct, union, enum or trait, with its type arguments (spec §8.1).
    ///
    /// `args` is empty for a non-generic declaration. It is part of the type's identity:
    /// `Buffer<f32>` and `Buffer<i32>` are two types, and §8.4 emits two C++ structs for
    /// them. Inside `Buffer<T>`'s own body the argument is `Ty::Param`, which is what
    /// monomorphization later substitutes.
    Named {
        sym: SymbolId,
        args: Vec<Ty>,
    },
    /// A struct the language provides: `Error`, `SourceLocation` (spec §9.2, §12.7).
    Builtin(BuiltinTy),
    /// The payload of one union variant, by the union's symbol and the variant's
    /// position (spec §7.5). It is not a type anyone writes: it exists so that the
    /// binding in `case Circle(c)` has something whose `.radius` resolves. The last part is
    /// the union's type arguments, so `case Some(s)` on a `Maybe<i32>` gives `s.value` the
    /// type `i32` (spec §8.4); empty for a union that is not generic.
    Variant(SymbolId, usize, Vec<Ty>),
    /// `Self` inside a struct or trait body.
    SelfTy,
    /// A generic parameter inside the body that declares it (spec §8.1). Replaced by a
    /// concrete type during monomorphization; never present in emitted code.
    Param(Param),
    /// `T::Item`: an associated type of a type nobody has chosen yet (spec §8.5). Like a
    /// parameter, never present in emitted code.
    Assoc(Arc<Proj>),
    /// `..R`, a pattern repeated over a pack (see [`Each`]).
    Each(Arc<Each>),
}

impl Ty {
    pub fn ptr(mutable: bool, inner: Ty) -> Ty {
        Ty::Ptr { mutable, inner: Arc::new(inner) }
    }

    pub fn reference(mutable: bool, inner: Ty) -> Ty {
        Ty::Ref { mutable, inner: Arc::new(inner) }
    }

    pub fn optional(inner: Ty) -> Ty {
        Ty::Optional(Arc::new(inner))
    }

    pub fn fallible(inner: Ty) -> Ty {
        Ty::Fallible(Arc::new(inner))
    }

    pub fn is_error(&self) -> bool {
        matches!(self, Ty::Error)
    }

    /// `Never` and `Error` slot into any context without a second complaint.
    pub fn is_wildcard(&self) -> bool {
        matches!(self, Ty::Error | Ty::Never)
    }

    pub fn is_numeric(&self) -> bool {
        matches!(self, Ty::Int(_) | Ty::Float(_) | Ty::IntLit | Ty::FloatLit)
    }

    pub fn is_integral(&self) -> bool {
        matches!(self, Ty::Int(_) | Ty::IntLit)
    }

    pub fn is_untyped_literal(&self) -> bool {
        matches!(self, Ty::IntLit | Ty::FloatLit)
    }

    /// The type an untyped literal settles on with no context (spec §2.5).
    pub fn defaulted(&self) -> Ty {
        match self {
            Ty::IntLit => Ty::Int(IntTy::I32),
            Ty::FloatLit => Ty::Float(FloatTy::F64),
            other => other.clone(),
        }
    }

    /// Strip `&`, `&mut` and `^` so `.` can reach through them (spec §5.2).
    pub fn peeled(&self) -> &Ty {
        let mut t = self;
        loop {
            match t {
                Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => {
                    t = inner
                }
                _ => return t,
            }
        }
    }

    /// Strip `&` and `&mut` only, leaving pointers. Indexing reaches through a reference to
    /// what it refers to, but a `^T` is itself the thing being indexed.
    pub fn peeled_refs(&self) -> &Ty {
        let mut t = self;
        while let Ty::Ref { inner, .. } = t {
            t = inner;
        }
        t
    }

    /// `Self` in a default body of trait `sym`: whichever type implements it (spec §7.6). It is
    /// spelled as the trait, whose methods it has, with one argument more than the trait takes,
    /// so it is not the trait object a written `&Shape` names there: a `&Self` is one address,
    /// and a `&Shape` is that and a vtable (T-1217).
    pub fn own_self(sym: SymbolId, mut args: Vec<Ty>) -> Ty {
        args.push(Ty::Param(Param {
            id: OWN_SELF,
            name: Arc::from("Self"),
            view: false,
            pack: false,
            reference: false,
            bounds: None,
        }));
        Ty::Named { sym, args }
    }

    /// Whether this is [`Ty::own_self`]'s.
    pub fn is_own_self(&self) -> bool {
        matches!(self, Ty::Named { args, .. }
            if matches!(args.last(), Some(Ty::Param(p)) if p.id == OWN_SELF))
    }

    /// Element type of something indexable.
    pub fn element(&self) -> Option<&Ty> {
        match self.peeled() {
            Ty::Array { elem, .. } | Ty::Slice { elem, .. } | Ty::ConstSlice(elem) => Some(elem),
            Ty::Range(elem) => Some(elem),
            _ => None,
        }
    }

    /// `[]mut T`, `&mut T` and `^mut T` grant writes to what they point at; `[]T`, `&T` and
    /// `^T` do not (spec §5.2, §5.3).
    pub fn grants_write(&self) -> Option<bool> {
        match self {
            Ty::Slice { mutable, .. }
            | Ty::Ref { mutable, .. }
            | Ty::Ptr { mutable, .. }
            | Ty::OwnPtr { mutable, .. } => Some(*mutable),
            _ => None,
        }
    }

    pub fn named(&self) -> Option<SymbolId> {
        match self {
            Ty::Named { sym, .. } => Some(*sym),
            _ => None,
        }
    }

    /// A declaration with no type arguments — the non-generic case, and the spelling most
    /// call sites want.
    pub fn plain(sym: SymbolId) -> Ty {
        Ty::Named { sym, args: Vec::new() }
    }

    /// Does this type mention a generic parameter anywhere inside it? A type that does not
    /// needs no substitution, which is what lets monomorphization skip most of the tree.
    pub fn has_params(&self) -> bool {
        match self {
            Ty::Param(_) | Ty::Each(_) => true,
            Ty::Assoc(p) => p.on.has_params() || p.trait_args.iter().any(Ty::has_params),
            Ty::Optional(i) | Ty::Fallible(i) | Ty::Range(i) => i.has_params(),
            Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => {
                inner.has_params()
            }
            Ty::Array { elem, .. } | Ty::Slice { elem, .. } | Ty::ConstSlice(elem) => {
                elem.has_params()
            }
            Ty::Tuple(parts) => parts.iter().any(Ty::has_params),
            Ty::Named { args, .. } | Ty::Variant(_, _, args) => args.iter().any(Ty::has_params),
            Ty::Fn { params, ret, .. } => params.iter().any(Ty::has_params) || ret.has_params(),
            _ => false,
        }
    }

    /// Does this type have `Self` anywhere inside it, which in a trait's default body is
    /// whatever type implements it?
    pub fn mentions_self(&self) -> bool {
        match self {
            Ty::SelfTy => true,
            Ty::Assoc(p) => p.on.mentions_self() || p.trait_args.iter().any(Ty::mentions_self),
            Ty::Optional(i) | Ty::Fallible(i) | Ty::Range(i) => i.mentions_self(),
            Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => {
                inner.mentions_self()
            }
            Ty::Array { elem, .. } | Ty::Slice { elem, .. } | Ty::ConstSlice(elem) => {
                elem.mentions_self()
            }
            Ty::Tuple(parts) => parts.iter().any(Ty::mentions_self),
            Ty::Named { args, .. } | Ty::Variant(_, _, args) => args.iter().any(Ty::mentions_self),
            Ty::Fn { params, ret, .. } => {
                params.iter().any(Ty::mentions_self) || ret.mentions_self()
            }
            _ => false,
        }
    }

    /// Does this type have the generic parameter `id` anywhere inside it?
    pub fn mentions_param(&self, id: u32) -> bool {
        let m = |t: &Ty| t.mentions_param(id);
        match self {
            Ty::Param(p) => p.id == id,
            Ty::Assoc(p) => m(&p.on) || p.trait_args.iter().any(m),
            Ty::Optional(i) | Ty::Fallible(i) | Ty::Range(i) => m(i),
            Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => m(inner),
            Ty::Array { elem, .. } | Ty::Slice { elem, .. } | Ty::ConstSlice(elem) => m(elem),
            Ty::Tuple(parts) => parts.iter().any(m),
            Ty::Named { args, .. } | Ty::Variant(_, _, args) => args.iter().any(m),
            Ty::Fn { params, ret, .. } => params.iter().any(m) || m(ret),
            _ => false,
        }
    }

    /// Does this type have the error type anywhere inside it — `Indexed<{unknown}>` from a
    /// type argument that failed its bound? Such a type was reported where it was made, so a
    /// question asked of it later answers quietly (invariant 6).
    pub fn mentions_error(&self) -> bool {
        match self {
            Ty::Error => true,
            Ty::Assoc(p) => p.on.mentions_error() || p.trait_args.iter().any(Ty::mentions_error),
            Ty::Optional(i) | Ty::Fallible(i) | Ty::Range(i) => i.mentions_error(),
            Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => {
                inner.mentions_error()
            }
            Ty::Array { elem, .. } | Ty::Slice { elem, .. } | Ty::ConstSlice(elem) => {
                elem.mentions_error()
            }
            Ty::Tuple(parts) => parts.iter().any(Ty::mentions_error),
            Ty::Named { args, .. } | Ty::Variant(_, _, args) => args.iter().any(Ty::mentions_error),
            Ty::Fn { params, ret, .. } => {
                params.iter().any(Ty::mentions_error) || ret.mentions_error()
            }
            _ => false,
        }
    }
}

/// Replace generic parameters by type, by parameter id (spec §8.4).
///
/// This is the one operation that turns a declaration's types into an instantiation's:
/// `Buffer<T>`'s field `m_data: ^T` becomes `^f32` for `Buffer<f32>`. It is used both by
/// the checker, to type a member access on an instantiation, and by monomorphization, to
/// build the concrete item that is emitted.
///
/// A parameter with no entry in `map` is left alone, which is what makes a *partial*
/// substitution work: inside `Buffer<T>`, a method's own `U` stays `U` while `T` is
/// replaced.
pub fn substitute(t: &Ty, map: &std::collections::HashMap<u32, Ty>) -> Ty {
    if map.is_empty() || !t.has_params() {
        return t.clone();
    }
    substitute_with(t, map, None)
}

/// [`substitute`], and additionally what `Self` stands for.
///
/// Both replacements walk the same tree, so they are one traversal rather than two: a
/// trait method's `fn eq(&self, rhs: &Self) -> bool`, read through a `T: Eq`, needs `Self`
/// to become `T` at the same moment the trait's own parameters become `T`'s arguments.
pub fn substitute_with(
    t: &Ty,
    map: &std::collections::HashMap<u32, Ty>,
    self_ty: Option<&Ty>,
) -> Ty {
    if map.is_empty() && self_ty.is_none() {
        return t.clone();
    }
    let rc = |x: &Arc<Ty>| Arc::new(substitute_with(x, map, self_ty));
    let substitute = |x: &Ty| substitute_with(x, map, self_ty);
    let list = |xs: &[Ty]| substitute_list(xs, map, self_ty);
    match t {
        Ty::SelfTy => self_ty.cloned().unwrap_or(Ty::SelfTy),
        Ty::Param(p) => map.get(&p.id).cloned().unwrap_or_else(|| t.clone()),
        Ty::Each(e) => Ty::Each(Arc::new(Each { pack: e.pack.clone(), ty: substitute(&e.ty) })),
        Ty::Ptr { mutable, inner } => Ty::Ptr { mutable: *mutable, inner: rc(inner) },
        Ty::OwnPtr { mutable, inner } => Ty::OwnPtr { mutable: *mutable, inner: rc(inner) },
        Ty::Ref { mutable, inner } => Ty::Ref { mutable: *mutable, inner: rc(inner) },
        Ty::Optional(i) => Ty::Optional(rc(i)),
        Ty::Fallible(i) => Ty::Fallible(rc(i)),
        Ty::Range(i) => Ty::Range(rc(i)),
        Ty::Array { len, elem } => Ty::Array { len: *len, elem: rc(elem) },
        Ty::Slice { mutable, elem } => Ty::Slice { mutable: *mutable, elem: rc(elem) },
        Ty::ConstSlice(elem) => Ty::ConstSlice(rc(elem)),
        // A list whose pack could not be solved has no length: the whole type is unknown,
        // so the mistake already reported is not reported again as a mismatch.
        Ty::Tuple(xs)
        | Ty::Named { args: xs, .. }
        | Ty::Variant(_, _, xs)
        | Ty::Fn { params: xs, .. }
            if pack_failed(xs, map) =>
        {
            Ty::Error
        }
        Ty::Tuple(parts) => Ty::Tuple(list(parts)),
        Ty::Named { sym, args } => Ty::Named { sym: *sym, args: list(args) },
        Ty::Variant(sym, index, args) => Ty::Variant(*sym, *index, list(args)),
        Ty::Fn { params, ret, kills, main_thread, is_unsafe, view } => Ty::Fn {
            params: list(params),
            ret: rc(ret),
            kills: kills.map_keys(|k| substitute(k)),
            main_thread: *main_thread,
            is_unsafe: *is_unsafe,
            view: *view,
        },
        // The base may become concrete here, and then the projection has an answer — but
        // only the checker's type table knows the implementations, so finding it is
        // `TypeTable::normalize`'s job, run after this.
        Ty::Assoc(p) => Ty::Assoc(Arc::new(Proj {
            on: substitute(&p.on),
            trait_sym: p.trait_sym,
            trait_args: list(&p.trait_args),
            name: p.name.clone(),
        })),
        other => other.clone(),
    }
}

/// A list of types substituted, with each pack in it replaced by the types it was solved to
/// (spec §8.7): `(i32, ..T)` with `T` the pack `f32, bool` is `(i32, f32, bool)`.
fn substitute_list(
    xs: &[Ty],
    map: &std::collections::HashMap<u32, Ty>,
    self_ty: Option<&Ty>,
) -> Vec<Ty> {
    let mut out = Vec::with_capacity(xs.len());
    for x in xs {
        match x {
            Ty::Param(p) if p.pack => match map.get(&p.id) {
                Some(Ty::Tuple(parts)) => out.extend(parts.iter().cloned()),
                Some(other) => out.push(other.clone()),
                None => out.push(x.clone()),
            },
            // One `R` per type the pack was solved to, each with the element as that type.
            Ty::Each(e) => match map.get(&e.pack.id) {
                Some(Ty::Tuple(parts)) => {
                    for part in parts {
                        let mut one = map.clone();
                        one.insert(e.pack.element().id, part.clone());
                        // A part that is itself a pack passed on stays a pattern over it.
                        out.push(match part {
                            Ty::Param(q) if q.pack => {
                                let mut over = map.clone();
                                over.insert(e.pack.element().id, Ty::Param(q.element()));
                                each(q.clone(), substitute_with(&e.ty, &over, self_ty))
                            }
                            _ => substitute_with(&e.ty, &one, self_ty),
                        });
                    }
                }
                Some(other) => out.push(other.clone()),
                None => out.push(substitute_with(x, map, self_ty)),
            },
            _ => out.push(substitute_with(x, map, self_ty)),
        }
    }
    out
}

/// Whether a pack in `xs` was solved to the error type.
fn pack_failed(xs: &[Ty], map: &std::collections::HashMap<u32, Ty>) -> bool {
    xs.iter().any(|x| pack_entry(x).is_some_and(|p| map.get(&p.id) == Some(&Ty::Error)))
}

/// The pack a list's entry stands for, when it is `..A` or `..R` over `A` (spec §8.7).
pub fn pack_entry(x: &Ty) -> Option<&Param> {
    match x {
        Ty::Param(p) if p.pack => Some(p),
        Ty::Each(e) => Some(&e.pack),
        _ => None,
    }
}

/// The pack a list of types holds, `..T` or `..R` over it, and where (spec §8.7).
pub fn pack_in(xs: &[Ty]) -> Option<(usize, &Param)> {
    xs.iter().enumerate().find_map(|(i, x)| pack_entry(x).map(|p| (i, p)))
}

/// `..R` over `pack`, or `..A` itself where `R` is the element alone.
pub fn each(pack: Param, ty: Ty) -> Ty {
    match &ty {
        Ty::Param(p) if *p == pack.element() => Ty::Param(pack),
        _ => Ty::Each(Arc::new(Each { pack, ty })),
    }
}

/// Whether a type that compares equal to `t` is the same to all who ask of it, so that an answer for one
/// is the other's. Function types that say different things of what they end compare equal (`FnKills`), and
/// so do the parameters of two bodies' `#for` fields (`Param::field`).
pub fn is_told_apart(t: &Ty) -> bool {
    match t {
        Ty::Fn { .. } | Ty::Param(_) | Ty::Each(_) | Ty::Assoc(_) | Ty::SelfTy | Ty::Error => false,
        Ty::Optional(i) | Ty::Fallible(i) | Ty::Range(i) => is_told_apart(i),
        Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => {
            is_told_apart(inner)
        }
        Ty::Array { elem, .. } | Ty::Slice { elem, .. } | Ty::ConstSlice(elem) => {
            is_told_apart(elem)
        }
        Ty::Tuple(parts) => parts.iter().all(is_told_apart),
        Ty::Named { args, .. } | Ty::Variant(_, _, args) => args.iter().all(is_told_apart),
        _ => true,
    }
}

/// Does `t` contain a projection anywhere? A type that does not is already normal, which
/// lets the checker skip the walk for almost every type it sees.
pub fn has_assoc(t: &Ty) -> bool {
    match t {
        Ty::Assoc(_) => true,
        Ty::Optional(i) | Ty::Fallible(i) | Ty::Range(i) => has_assoc(i),
        Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => {
            has_assoc(inner)
        }
        Ty::Array { elem, .. } | Ty::Slice { elem, .. } | Ty::ConstSlice(elem) => has_assoc(elem),
        Ty::Tuple(parts) => parts.iter().any(has_assoc),
        Ty::Named { args, .. } | Ty::Variant(_, _, args) => args.iter().any(has_assoc),
        Ty::Fn { params, ret, .. } => params.iter().any(has_assoc) || has_assoc(ret),
        _ => false,
    }
}

/// `t` with `f` applied to each type directly inside it, and its own shape kept. A
/// projection's parts are left alone: what to do with one is the caller's question.
pub fn map_parts(t: &Ty, f: &dyn Fn(&Ty) -> Ty) -> Ty {
    let rc = |x: &Arc<Ty>| Arc::new(f(x));
    match t {
        Ty::Ptr { mutable, inner } => Ty::Ptr { mutable: *mutable, inner: rc(inner) },
        Ty::OwnPtr { mutable, inner } => Ty::OwnPtr { mutable: *mutable, inner: rc(inner) },
        Ty::Ref { mutable, inner } => Ty::Ref { mutable: *mutable, inner: rc(inner) },
        Ty::Optional(i) => Ty::Optional(rc(i)),
        Ty::Fallible(i) => Ty::Fallible(rc(i)),
        Ty::Range(i) => Ty::Range(rc(i)),
        Ty::Array { len, elem } => Ty::Array { len: *len, elem: rc(elem) },
        Ty::Slice { mutable, elem } => Ty::Slice { mutable: *mutable, elem: rc(elem) },
        Ty::ConstSlice(elem) => Ty::ConstSlice(rc(elem)),
        Ty::Tuple(parts) => Ty::Tuple(parts.iter().map(f).collect()),
        Ty::Named { sym, args } => Ty::Named { sym: *sym, args: args.iter().map(f).collect() },
        Ty::Variant(sym, index, args) => Ty::Variant(*sym, *index, args.iter().map(f).collect()),
        Ty::Fn { params, ret, kills, main_thread, is_unsafe, view } => Ty::Fn {
            params: params.iter().map(f).collect(),
            ret: rc(ret),
            kills: kills.map_keys(|k| f(k)),
            main_thread: *main_thread,
            is_unsafe: *is_unsafe,
            view: *view,
        },
        other => other.clone(),
    }
}

/// Is this a type nobody has chosen yet — a generic parameter, or an associated type of
/// one (spec §8.1, §8.5)? What such a type can do is exactly what its bounds say.
pub fn is_abstract(t: &Ty) -> bool {
    match t {
        Ty::Param(_) => true,
        Ty::Assoc(p) => is_abstract(&p.on),
        _ => false,
    }
}

/// Replace every occurrence of the type `from` inside `t` with `to`.
///
/// Used where a type stands in for another by position rather than by parameter: `Self` in a
/// trait's own default body is [`Ty::own_self`], and an implementer's copy has to say itself.
pub fn replace(t: &Ty, from: &Ty, to: &Ty) -> Ty {
    if t == from {
        return to.clone();
    }
    let rc = |x: &Arc<Ty>| Arc::new(replace(x, from, to));
    let r = |x: &Ty| replace(x, from, to);
    match t {
        Ty::Ptr { mutable, inner } => Ty::Ptr { mutable: *mutable, inner: rc(inner) },
        Ty::OwnPtr { mutable, inner } => Ty::OwnPtr { mutable: *mutable, inner: rc(inner) },
        Ty::Ref { mutable, inner } => Ty::Ref { mutable: *mutable, inner: rc(inner) },
        Ty::Optional(i) => Ty::Optional(rc(i)),
        Ty::Fallible(i) => Ty::Fallible(rc(i)),
        Ty::Range(i) => Ty::Range(rc(i)),
        Ty::Array { len, elem } => Ty::Array { len: *len, elem: rc(elem) },
        Ty::Slice { mutable, elem } => Ty::Slice { mutable: *mutable, elem: rc(elem) },
        Ty::ConstSlice(elem) => Ty::ConstSlice(rc(elem)),
        Ty::Tuple(parts) => Ty::Tuple(parts.iter().map(r).collect()),
        Ty::Named { sym, args } => Ty::Named { sym: *sym, args: args.iter().map(r).collect() },
        Ty::Variant(sym, index, args) => Ty::Variant(*sym, *index, args.iter().map(r).collect()),
        Ty::Fn { params, ret, kills, main_thread, is_unsafe, view } => Ty::Fn {
            params: params.iter().map(r).collect(),
            ret: rc(ret),
            kills: kills.map_keys(r),
            main_thread: *main_thread,
            is_unsafe: *is_unsafe,
            view: *view,
        },
        Ty::Assoc(p) => Ty::Assoc(Arc::new(Proj {
            on: replace(&p.on, from, to),
            trait_sym: p.trait_sym,
            trait_args: p.trait_args.iter().map(r).collect(),
            name: p.name.clone(),
        })),
        other => other.clone(),
    }
}

/// The pointee half of a pointer conversion. Writing needs a writable source. Through a
/// read-only pointer the pointee may itself widen — `^^mut T` satisfies `^^T` — but through
/// a writable one it must match both ways: a `^mut ^T` made from a `^mut ^mut T` could store
/// a read-only pointer where a writable one is expected. C++ rejects `T**` → `const T**` for
/// the same reason, and the output has to compile.
fn pointee_assignable(want_mut: bool, have_mut: bool, want: &Ty, have: &Ty) -> bool {
    if want_mut {
        have_mut && reads_as(want, have) && reads_as(have, want)
    } else {
        reads_as(want, have)
    }
}

/// Whether what is there as a `have` can be read as a `want` through a reference or a pointer to it.
///
/// [`assignable`] says what a value may be turned into, and turning an `i32` into an `i32?` makes
/// another value, of another size: what a reference refers to is not made again, so it is a `want`
/// already or it cannot be read as one (T-1509).
fn reads_as(want: &Ty, have: &Ty) -> bool {
    match (want, have) {
        // Not by `assignable`, which makes a slice of an array a reference refers to.
        (Ty::Ref { mutable: false, inner: a }, Ty::Ref { inner: b, .. }) => reads_as(a, b),
        (Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. }, Ty::Ref { .. })
        | (Ty::Ptr { .. } | Ty::OwnPtr { .. }, Ty::Ptr { .. } | Ty::OwnPtr { .. }) => {
            assignable(want, have)
        }
        _ => is_a(want, have),
    }
}

/// Whether a `have` is a `want` as it is, in C too, where a part of a value has one type: two
/// references that differ in what may be written are two types there.
pub fn is_a(want: &Ty, have: &Ty) -> bool {
    if want.is_wildcard() || have.is_wildcard() {
        return true;
    }
    match (want, have) {
        (Ty::Optional(a), Ty::Optional(b))
        | (Ty::Fallible(a), Ty::Fallible(b))
        | (Ty::Range(a), Ty::Range(b))
        | (Ty::Slice { mutable: false, elem: a }, Ty::Slice { elem: b, .. })
        | (Ty::Slice { mutable: false, elem: a }, Ty::ConstSlice(b))
        | (Ty::ConstSlice(a), Ty::ConstSlice(b)) => is_a(a, b),
        (Ty::Slice { mutable: true, elem: a }, Ty::Slice { mutable: true, elem: b }) => {
            written_as(a, b)
        }
        (Ty::Slice { .. } | Ty::Optional(_), _) => false,
        (Ty::Array { len: m, elem: a }, Ty::Array { len: n, elem: b }) => m == n && is_a(a, b),
        (Ty::Tuple(a), Ty::Tuple(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| is_a(x, y))
        }
        (Ty::Ref { mutable: want, inner: a }, Ty::Ref { mutable: have, inner: b })
        | (
            Ty::Ptr { mutable: want, inner: a } | Ty::OwnPtr { mutable: want, inner: a },
            Ty::Ptr { mutable: have, inner: b } | Ty::OwnPtr { mutable: have, inner: b },
        ) => want == have && if *want { written_as(a, b) } else { is_a(a, b) },
        (Ty::Ptr { .. } | Ty::OwnPtr { .. }, Ty::Ref { .. }) => false,
        // A `view fn` has what its closure captures beside the function.
        (Ty::Fn { ret: a, view: v, .. }, Ty::Fn { ret: b, view: w, .. }) => {
            v == w && is_a(a, b) && assignable(want, have)
        }
        _ => assignable(want, have),
    }
}

/// Whether elements that are `have`s may be written as `want`s: each is the other, so what one side
/// writes is what the other says is there. A number with no type yet is what it is written as.
fn written_as(want: &Ty, have: &Ty) -> bool {
    is_a(want, have) && (have.is_untyped_literal() || is_a(have, want)) && same_clauses(want, have)
}

/// Whether what a value holds as a `have` can become a `want` with it. A slice is made of an array
/// that is somewhere, and one inside another value is not made into one that refers to it (T-1530),
/// nor into an optional of one (T-1601).
fn held_as(want: &Ty, have: &Ty) -> bool {
    let mut made = want;
    while let (Ty::Optional(inner), false) = (made, matches!(have, Ty::Optional(_))) {
        made = inner;
    }
    !matches!((made, have), (Ty::Slice { .. }, Ty::Array { .. })) && assignable(want, have)
}

/// Can a value of type `actual` be used where `expected` is required?
///
/// This is deliberately strict: there are **no implicit numeric conversions in either
/// direction, not even widening** (spec §5.1). The single exception is an untyped literal,
/// which takes on whatever numeric type the context asks for.
pub fn assignable(expected: &Ty, actual: &Ty) -> bool {
    if expected.is_wildcard() || actual.is_wildcard() {
        return true;
    }
    match (expected, actual) {
        // Untyped literals adopt the expected type.
        (Ty::Int(_), Ty::IntLit) | (Ty::IntLit, Ty::Int(_)) => true,
        (Ty::Float(_), Ty::FloatLit) | (Ty::FloatLit, Ty::Float(_)) => true,
        // An integer literal is a valid float literal: `let x: f32 = 1`.
        (Ty::Float(_), Ty::IntLit) | (Ty::FloatLit, Ty::IntLit) => true,
        (Ty::IntLit, Ty::IntLit) | (Ty::FloatLit, Ty::FloatLit) => true,

        // A `&mut A::Target` is an `A` of a `ref A`, whether `A` is `&T` or `&mut T`: the body
        // hands out the writable one and each instance gets what it asked for (spec §22.8).
        (Ty::Param(p), Ty::Ref { mutable: true, inner })
            if p.reference
                && matches!(&**inner, Ty::Assoc(proj)
                    if &*proj.name == "Target" && matches!(&proj.on, Ty::Param(q) if q == p)) =>
        {
            true
        }
        // A `&mut T` may be passed where `&T` is wanted, but never the reverse.
        // One to an array is one to a slice of it, which is made and referred to. A pointer to an
        // array is none to a slice: nothing would keep the slice for it (T-1524).
        (Ty::Ref { mutable: false, inner: a }, Ty::Ref { mutable: _, inner: b }) => {
            reads_as(a, b)
                || matches!((&**a, &**b), (Ty::Slice { mutable: false, .. }, Ty::Array { .. }))
                    && assignable(a, b)
        }
        // Through a writable one what is written is read back as what is there, so the two are
        // the same both ways: a `&mut &str` made of a `const &str`'s place would put text that
        // dies where text that never does is promised (T-1519).
        (Ty::Ref { mutable: true, inner: a }, Ty::Ref { mutable: true, inner: b }) => {
            reads_as(a, b) && reads_as(b, a) && same_clauses(a, b)
        }

        // Pointers follow references (spec §5.2, §18.37): a writable one satisfies a
        // read-only one, never the reverse. `own` is release duty rather than a different
        // pointer, so an `own ^T` satisfies a `^T` — and a `^T` satisfies an `own ^T`, which
        // is how ownership is *acquired*: `alloc` returns a `^mut u8` (spec §9.8), and
        // storing it in an `own ^mut u8` field is what makes the struct responsible for it.
        (
            Ty::Ptr { mutable: want, inner: a } | Ty::OwnPtr { mutable: want, inner: a },
            Ty::Ptr { mutable: have, inner: b } | Ty::OwnPtr { mutable: have, inner: b },
        ) => pointee_assignable(*want, *have, a, b),
        // A reference satisfies a pointer of no more writability: giving up the non-null
        // guarantee is safe, and §5.2 writes exactly this (`let p: ^mut Player = &mut
        // world.players[0]`). The reverse is not allowed — a pointer may be null — and goes
        // through `or` instead.
        (Ty::Ptr { mutable: want, inner: a }, Ty::Ref { mutable: have, inner: b }) => {
            pointee_assignable(*want, *have, a, b)
        }

        (Ty::Optional(a), Ty::Optional(b)) => held_as(a, b),
        // A `T` is the success case of a `T?` wherever one is wanted, as at `return` (spec
        // §9.1, 18.53). Never the reverse: a `T?` becomes a `T` only through `or`.
        (Ty::Optional(a), b) => assignable(a, b),
        (Ty::Fallible(a), Ty::Fallible(b)) => held_as(a, b),

        (Ty::Array { len: m, elem: a }, Ty::Array { len: n, elem: b }) => m == n && held_as(a, b),
        // A `[]mut T` satisfies a `[]T`, exactly as `&mut T` satisfies `&T`; the reverse
        // would silently gain the right to write (spec §5.3, §18.22).
        (Ty::Slice { mutable: false, elem: a }, Ty::Slice { elem: b, .. }) => is_a(a, b),
        // What is written through it is read back by the other side, so it covers no less
        // and no more: the same function types, clauses and all (T-0300), and the same text
        // that never dies (T-1519).
        (Ty::Slice { mutable: true, elem: a }, Ty::Slice { mutable: true, elem: b }) => {
            written_as(a, b)
        }
        // A fixed array converts to a view of its elements. Producing a `[]mut T` this way
        // additionally needs the array's *place* to be writable, which is not a question a
        // type can answer — the caller checks it (see `coerce_to_slice` in `dz_check`).
        (Ty::Slice { mutable, elem: a }, Ty::Array { elem: b, .. }) => {
            if *mutable {
                written_as(a, b)
            } else {
                is_a(a, b)
            }
        }
        // And a reference to one is a view of its elements already, `&[N]T` a `&[]T` (spec
        // §5.3): it lends the array, which a read of the array behind it would move when its
        // elements are not plain data (T-0581). `&mut` for a `[]mut T`, as `&mut T` for `&T`.
        (Ty::Slice { mutable, elem: a }, Ty::Ref { mutable: have, inner })
            if matches!(&**inner, Ty::Array { .. }) && (*have || !*mutable) =>
        {
            let Ty::Array { elem: b, .. } = &**inner else { unreachable!() };
            if *mutable {
                written_as(a, b)
            } else {
                is_a(a, b)
            }
        }

        (Ty::Range(a), Ty::Range(b)) => assignable(a, b),
        // Static text is text; text is not static (spec §5.3).
        (Ty::Str, Ty::ConstStr) => true,
        // Static C text is C text, and any C text may be handed to C, untied (§15.2).
        (Ty::CStr, Ty::ConstCStr) => true,
        (Ty::RawCStr, Ty::CStr | Ty::ConstCStr) => true,
        // So is a static table a read-only slice (§5.3).
        (Ty::Slice { mutable: false, elem: a }, Ty::ConstSlice(b)) => is_a(a, b),
        (Ty::Tuple(a), Ty::Tuple(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| assignable(x, y))
        }
        // A function fits a function type that promises at least what it kills (§6.7), and
        // one that runs on the main thread only fits only a type that says so (§22.5), as one
        // unsafe to call does (§5.4). A plain function fits a `view fn` of its signature, which may hold a closure too,
        // but a `view fn` is no plain function (§7.8).
        (
            Ty::Fn { params: p1, ret: r1, kills: k1, main_thread: m1, is_unsafe: u1, view: v1 },
            Ty::Fn { params: p2, ret: r2, kills: k2, main_thread: m2, is_unsafe: u2, view: v2 },
        ) => {
            // Each parameter is the same type both ways. A caller through the value passes
            // what the type's parameter says, so a function wanting more, `&mut Counter` where
            // the type says `&Counter`, would write through a shared reference; and a C++
            // function pointer's parameters match exactly, so neither direction converts
            // (T-0261).
            p1.len() == p2.len()
                && p1.iter().zip(p2).all(|(x, y)| assignable(x, y) && assignable(y, x))
                && is_a(r1, r2)
                && k2.within(k1, p1)
                && (m1.0 || !m2.0)
                && (u1.0 || !u2.0)
                && (*v1 || !*v2)
        }
        // Anything else is invariant: `List<fn() kills x>` is not a `List<fn()>`, whose
        // reader would call what it holds as killing nothing (T-0300).
        _ => expected == actual && same_clauses(expected, actual),
    }
}

/// Whether two types that compare equal also promise the same about every function type
/// inside them. `==` leaves a function type's clauses out, since they change neither the C++
/// type nor an instance, so wherever two types must be the same one, and not merely one
/// assignable to the other, this is asked too (spec §6.7, T-0300).
pub fn same_clauses(a: &Ty, b: &Ty) -> bool {
    let all = |x: &[Ty], y: &[Ty]| x.iter().zip(y).all(|(x, y)| same_clauses(x, y));
    match (a, b) {
        (
            Ty::Fn { params: p1, ret: r1, kills: k1, main_thread: m1, is_unsafe: u1, .. },
            Ty::Fn { params: p2, ret: r2, kills: k2, main_thread: m2, is_unsafe: u2, .. },
        ) => {
            m1.0 == m2.0
                && u1.0 == u2.0
                && k1.within(k2, p1)
                && k2.within(k1, p2)
                && all(p1, p2)
                && same_clauses(r1, r2)
        }
        (
            Ty::Ptr { inner: a, .. } | Ty::OwnPtr { inner: a, .. },
            Ty::Ptr { inner: b, .. } | Ty::OwnPtr { inner: b, .. },
        )
        | (Ty::Ref { inner: a, .. }, Ty::Ref { inner: b, .. }) => same_clauses(a, b),
        (Ty::Optional(a), Ty::Optional(b))
        | (Ty::Fallible(a), Ty::Fallible(b))
        | (Ty::Range(a), Ty::Range(b))
        | (Ty::ConstSlice(a), Ty::ConstSlice(b))
        | (Ty::Array { elem: a, .. }, Ty::Array { elem: b, .. })
        | (Ty::Slice { elem: a, .. }, Ty::Slice { elem: b, .. }) => same_clauses(a, b),
        (Ty::Tuple(a), Ty::Tuple(b))
        | (Ty::Named { args: a, .. }, Ty::Named { args: b, .. })
        | (Ty::Variant(_, _, a), Ty::Variant(_, _, b)) => all(a, b),
        _ => true,
    }
}

/// The placeholder type of a `none` arm whose `T?` is not known until its `if` or
/// `switch` joins the arms: an optional of nothing (spec §9.1, 18.53). The checker replaces
/// it before the body is finished, or reports that the `none` has no type.
pub fn pending_none() -> Ty {
    Ty::Optional(Arc::new(Ty::Never))
}

pub fn is_pending_none(t: &Ty) -> bool {
    matches!(t, Ty::Optional(inner) if matches!(**inner, Ty::Never))
}

/// The type two branches of the same expression settle on, if they agree.
pub fn join(a: &Ty, b: &Ty) -> Option<Ty> {
    if matches!(a, Ty::Never) {
        return Some(b.clone());
    }
    if matches!(b, Ty::Never) {
        return Some(a.clone());
    }
    if a.is_error() || b.is_error() {
        return Some(Ty::Error);
    }
    if a == b {
        // Equal but for their function types' clauses: the side that takes the other is the
        // result, and with neither, the arms disagree (T-0300).
        return if same_clauses(a, b) || assignable(a, b) {
            Some(a.clone())
        } else {
            assignable(b, a).then(|| b.clone())
        };
    }
    // Static text beside any other text is text (spec §5.3).
    let text = [a, b].map(|t| replace(t, &Ty::ConstStr, &Ty::Str));
    if text[0] == text[1] && text.iter().all(|t| assignable(t, a) && assignable(t, b)) {
        return Some(text[0].clone());
    }
    // A `none` arm still waiting for its type takes the other arm's (spec §9.1, 18.53).
    for (pending, other) in [(a, b), (b, a)] {
        if is_pending_none(pending) {
            return match other {
                Ty::Void => None,
                Ty::Optional(_) => Some(other.clone()),
                _ => Some(Ty::Optional(Arc::new(other.defaulted()))),
            };
        }
    }
    // One side still untyped: take the concrete one.
    if a.is_untyped_literal() && assignable(b, a) {
        return Some(b.clone());
    }
    if b.is_untyped_literal() && assignable(a, b) {
        return Some(a.clone());
    }
    // `if alive { 100 } else { none }`: an arm that is a `T` joins one that is a `T?`, and
    // the whole is a `T?` (spec §9.1, 18.53).
    if let Ty::Optional(inner) = a {
        if !matches!(b, Ty::Optional(_)) && assignable(inner, b) {
            return Some(a.clone());
        }
    }
    if let Ty::Optional(inner) = b {
        if !matches!(a, Ty::Optional(_)) && assignable(inner, a) {
            return Some(b.clone());
        }
    }
    None
}
