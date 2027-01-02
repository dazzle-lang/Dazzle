//! Constants whose value the compiler needs: an array's length, an enum's value, a `case`
//! label, a divisor. One folder for all of them, which carries each number's type, so a constant
//! has one value wherever it is read (T-1200). A sum that does not fit its type has none (spec §5.1,
//! T-1639), but in a module for Dazzle 0.6, whose constants wrap as they did.

use super::*;

/// What `i32::MAX` and `i32::MIN` are, the largest and the smallest value of an integer type
/// (spec §5.1, D-0230): `isize`'s and `usize`'s are the target's. `None` for another name.
pub(crate) fn int_limit(i: IntTy, name: &str, pointer_bits: u32) -> Option<i128> {
    let (min, max) = i.range(pointer_bits);
    match name {
        "MIN" => Some(min),
        "MAX" => Some(max),
        _ => None,
    }
}

/// The constants a program declares, by what names them, each with where it was written. Kept
/// from the first pass, since a type in any signature may need one's value.
#[derive(Clone, Default)]
pub(crate) struct ConstDecls {
    /// Every module-level `const`.
    pub(crate) consts: HashMap<SymbolId, (ConstDecl, ModuleId, FileId)>,
    /// Every `const` declared in a type, by the type and its name.
    pub(crate) assoc: HashMap<(SymbolId, String), (ConstDecl, ModuleId, FileId)>,
    pub(crate) enums: HashMap<SymbolId, (EnumDecl, ModuleId, FileId)>,
    /// The integer constants an imported header gives a type of their own (spec §15.2).
    pub(crate) foreign: HashMap<SymbolId, Const>,
}

/// A constant's value, with its type. A number that nothing typed yet has none, as a literal
/// has none (spec §2.5), and is worked out as an `i32` or an `f64`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Const {
    Int(i128, Option<IntTy>),
    Float(f64, Option<FloatTy>),
    Bool(bool),
    Char(char),
    /// A variant of an enum, by its number.
    Variant(SymbolId, i128),
}

/// The type a number is wanted as.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Want {
    Int(IntTy),
    Float(FloatTy),
}

impl Want {
    fn of(t: &Ty) -> Option<Want> {
        match t.peeled_refs() {
            Ty::Int(i) => Some(Want::Int(*i)),
            Ty::Float(f) => Some(Want::Float(*f)),
            _ => None,
        }
    }
}

impl Const {
    fn typed(self) -> Option<Want> {
        match self {
            Const::Int(_, i) => i.map(Want::Int),
            Const::Float(_, f) => f.map(Want::Float),
            _ => None,
        }
    }

    fn untyped(self) -> bool {
        matches!(self, Const::Int(_, None) | Const::Float(_, None))
    }
}

/// Why an expression has no value known while compiling.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Stop {
    /// Nothing the folder reads, or a name whose own value it could not find.
    Unknown(Span),
    /// A literal its type does not hold.
    OutOfRange(Span, i128, IntTy),
    /// A literal that no integer type holds.
    TooLarge(Span),
    /// Operands of two types.
    Mixed(Span, &'static str, Const, Const),
    /// An operand of a type the operator does not take.
    Operand(Span, &'static str, Const),
    ZeroDivisor(Span),
    /// A sum its type does not hold, with its operands. A unary `-` has the second alone.
    Overflow(Span, &'static str, Option<i128>, i128, IntTy),
    /// A value that needs itself.
    Itself(Span),
    /// Already an error.
    Reported,
}

/// Why a declared constant has no value to fold.
#[derive(Clone, Copy)]
pub(crate) enum NoValue {
    Unknown,
    /// It overflows, which its declaration says.
    Said,
    Itself,
}

impl NoValue {
    fn at(self, span: Span) -> Stop {
        match self {
            NoValue::Unknown => Stop::Unknown(span),
            NoValue::Said => Stop::Reported,
            NoValue::Itself => Stop::Itself(span),
        }
    }
}

impl From<Stop> for NoValue {
    fn from(stop: Stop) -> NoValue {
        match stop {
            Stop::Itself(_) => NoValue::Itself,
            Stop::Overflow(..) | Stop::Reported => NoValue::Said,
            _ => NoValue::Unknown,
        }
    }
}

/// The methods of an integer that a constant may be made with: a sum that is meant to wrap.
pub(crate) const WRAPPING: [&str; 4] =
    ["wrapping_add", "wrapping_sub", "wrapping_mul", "wrapping_neg"];

/// The receiver and the name of `x.wrapping_add`, of `x.wrapping_add(1)`, and of its like.
pub(crate) fn wrapping_method(callee: &Expr) -> Option<(&Expr, &str)> {
    let ExprKind::Field { base, name, .. } = &callee.kind else { return None };
    let name = name.name.as_str();
    WRAPPING.contains(&name).then_some((&**base, name))
}

/// What a value is kept by, so that each is worked out once and one that needs itself ends.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum ConstKey {
    Const(SymbolId),
    Assoc(SymbolId, String),
    Variant(SymbolId, usize),
    /// How long a constant array is.
    Len(Box<ConstKey>),
}

/// A value worked out, or on the way.
#[derive(Clone, Copy)]
pub(crate) enum Folded {
    OnTheWay,
    Done(Const),
    None(NoValue),
}

/// Values that need each other, in the order they do, and whether that has been said.
pub(crate) struct Circle {
    values: Vec<ConstKey>,
    said: bool,
}

/// Where the expression being folded was written, and whether what is wrong in it is for the
/// folder to say. A constant's value and a `case` label are checked as expressions too, so an
/// error there is said once, by that check; a length and an enum's value are only folded.
#[derive(Clone, Copy)]
struct Site {
    module: ModuleId,
    file: FileId,
    strict: bool,
}

impl<'a> Ctx<'a> {
    /// The value of `e` where it is written in a body, wanted as `want`, which the body's own
    /// check holds to the rules: `None` where it is not known while compiling.
    pub(crate) fn const_of(&mut self, e: &Expr, want: Option<&Ty>) -> Option<Const> {
        let site = Site { module: self.module, file: self.file, strict: false };
        self.fold(e, want.and_then(Want::of), &site).ok()
    }

    /// The value of the integer constant `sym`.
    pub(crate) fn const_value(&mut self, sym: SymbolId) -> Option<i128> {
        match self.named_const(ConstKey::Const(sym)).ok()? {
            Const::Int(v, _) => Some(v),
            _ => None,
        }
    }

    /// The length an array's type gives it, or `None` where it has none, having said why
    /// (spec §5.3). Numbers nothing types are worked out as `isize`, which holds every length
    /// and what is on the way to one: `~2 + 7` is 4 and `2 - 3` is negative.
    pub(crate) fn array_length(&mut self, size: &Expr) -> Option<u64> {
        const HELP: &str = "a length is worked out while compiling, from literals, `const`s, an \
                            enum's variants with `as`, a constant array's `.len`, operators, \
                            `as` and `if` (spec §5.3)";
        let bad = |cx: &mut Self, label: String| {
            let what = "array length must be a constant";
            cx.error_help(codes::TYPE_MISMATCH, size.span, what, label, HELP);
        };
        let longest = IntTy::Isize.range(self.ws.target.pointer_bits()).1;
        match self.fold_here(size, IntTy::Isize) {
            Ok(Const::Int(v, _)) if (0..=longest).contains(&v) => return u64::try_from(v).ok(),
            Ok(Const::Int(v, _)) if v < 0 => bad(self, format!("{v} is negative")),
            Ok(Const::Int(v, _)) => {
                bad(self, format!("{v} is more elements than an array can have"))
            }
            Ok(_) => bad(self, "not an integer".to_owned()),
            Err(Stop::Unknown(_) | Stop::Itself(_)) => {
                bad(self, "not known while compiling".to_owned())
            }
            Err(stop) => self.report_stop(stop),
        }
        None
    }

    /// The value `= n` gives a variant of an enum over `backing` (spec §7.4), a number with no
    /// type of its own being one of those. `None`, having said why, where it gives none.
    pub(crate) fn variant_number(
        &mut self,
        (sym, index): (SymbolId, usize),
        value: &Expr,
        backing: IntTy,
    ) -> Option<i128> {
        const HELP: &str = "an enum's value is worked out while compiling, from literals, \
                            `const`s, another enum's variants with `as`, operators, `as` and \
                            `if` (spec §7.4)";
        let what = "enum values must be integer constants";
        match self.fold_here(value, backing) {
            Ok(Const::Int(v, _)) => return Some(v),
            Ok(_) => {
                self.error_help(codes::TYPE_MISMATCH, value.span, what, "not an integer", HELP)
            }
            Err(Stop::Unknown(at)) => {
                self.error_help(codes::TYPE_MISMATCH, at, what, "not known while compiling", HELP)
            }
            Err(Stop::Itself(at)) => self.report_value_circle(&ConstKey::Variant(sym, index), at),
            Err(stop) => self.report_stop(stop),
        }
        None
    }

    /// Says that the value `key` needs itself, once for all the values of its circle: each of
    /// them would say it again. One that only needs a value of a circle, which is no part of it,
    /// has nothing wrong of its own (T-1283).
    fn report_value_circle(&mut self, key: &ConstKey, at: Span) {
        let found = |c: &&mut Circle| c.values.contains(key);
        let Some(circle) = self.circles.iter_mut().find(found) else { return };
        if std::mem::replace(&mut circle.said, true) {
            return;
        }
        let mut values = circle.values.clone();
        let first = values.iter().position(|k| k == key).unwrap_or(0);
        values.rotate_left(first);
        let shown: Vec<String> = values.iter().map(|k| self.const_shown(k)).collect();
        let help = match &shown[1..] {
            [] => "working it out never ends: give it a value of its own (spec §7.1)".to_owned(),
            others => format!(
                "{0} needs {1}, which needs {0}: working one out never ends, so give one of them \
                 a value of its own (spec §7.1)",
                shown[0],
                others.join(", which needs ")
            ),
        };
        self.error_help(
            codes::VALUE_NEEDS_ITSELF,
            at,
            "this value needs itself",
            "never has a value",
            help,
        );
    }

    /// What a message calls the constant `key`.
    fn const_shown(&self, key: &ConstKey) -> String {
        let name = |s: &SymbolId| self.res.symbol(*s).name.clone();
        match key {
            ConstKey::Const(sym) => format!("`{}`", name(sym)),
            ConstKey::Assoc(owner, n) => format!("`{}::{n}`", name(owner)),
            ConstKey::Variant(sym, at) => {
                let variant = match self.const_decls.enums.get(sym) {
                    Some((decl, ..)) => decl.variants.get(*at).map(|v| v.name.name.as_str()),
                    None => None,
                };
                format!("`{}::{}`", name(sym), variant.unwrap_or_default())
            }
            ConstKey::Len(of) => format!("the length of {}", self.const_shown(of)),
        }
    }

    /// `e`, which nothing else checks, with an untyped number in it wanted as `default` where
    /// nothing in `e` types it: `N + 1` is an `i32` where `N` is, `1 << 40` an `isize`.
    fn fold_here(&mut self, e: &Expr, default: IntTy) -> Result<Const, Stop> {
        let site = Site { module: self.module, file: self.file, strict: true };
        // Untyped arithmetic is an `i32`'s only where nothing types it, so what goes past one
        // here is no error yet.
        let quiet = Site { strict: false, ..site };
        let said = self.diags.len();
        let first = self.fold(e, None, &quiet);
        self.diags.truncate(said);
        match first {
            Ok(Const::Int(_, None)) => self.fold(e, Some(Want::Int(default)), &site),
            // `10000000000 / 4294967296` divides by zero as an `i32` only, and `2147483647 + 1`
            // is past one only.
            Err(Stop::ZeroDivisor(_) | Stop::Overflow(..)) => {
                let typed = self.fold(e, Some(Want::Int(default)), &site);
                if typed.is_ok() {
                    return typed;
                }
                self.diags.truncate(said);
                self.fold(e, None, &site)
            }
            _ => self.fold(e, None, &site),
        }
    }

    fn report_stop(&mut self, stop: Stop) {
        match stop {
            Stop::Reported => {}
            Stop::OutOfRange(at, v, i) => {
                let (lo, hi) = i.range(self.ws.target.pointer_bits());
                let name = i.name();
                self.error_help(
                    codes::LITERAL_OUT_OF_RANGE,
                    at,
                    format!("`{v}` does not fit in `{name}`"),
                    format!("outside the range of `{name}`"),
                    format!("valid values are {lo} to {hi}"),
                );
            }
            Stop::TooLarge(at) => self.error_help(
                codes::LITERAL_OUT_OF_RANGE,
                at,
                "this number does not fit in any integer type",
                "too large",
                "the largest value an integer holds is a `u64`'s, 18446744073709551615 (spec §5.1)",
            ),
            Stop::Mixed(at, op, a, b) => {
                let (x, y) = (self.const_type_name(a), self.const_type_name(b));
                self.error_help(
                    codes::INVALID_OPERANDS,
                    at,
                    format!("`{op}` cannot mix `{x}` and `{y}`"),
                    "operands have different types",
                    "Dazzle has no implicit numeric conversions, not even widening (spec §5.1): \
                     cast one side with `as`",
                );
            }
            Stop::Operand(at, op, a) => {
                let x = self.const_type_name(a);
                let what = format!("`{op}` cannot be applied to `{x}`");
                self.error(codes::INVALID_OPERANDS, at, what, format!("this is `{x}`"));
            }
            Stop::ZeroDivisor(at) => self.error_help(
                codes::DIVISION_BY_ZERO,
                at,
                "a division by a constant zero",
                "this divisor is always zero",
                "an integer division by zero has no value (spec §5.1); divide by something else",
            ),
            Stop::Overflow(at, op, a, b, i) => self.report_overflow(self.file, at, (op, a, b, i)),
            Stop::Itself(at) => self.error_help(
                codes::VALUE_NEEDS_ITSELF,
                at,
                "this value needs itself",
                "never has a value",
                "working it out never ends: give it a value of its own (spec §7.1)",
            ),
            Stop::Unknown(at) => self.error(
                codes::TYPE_MISMATCH,
                at,
                "this must be a constant",
                "not known while compiling",
            ),
        }
    }

    /// The value of a declared constant or variant, worked out the first time it is asked for.
    fn named_const(&mut self, key: ConstKey) -> Result<Const, NoValue> {
        match self.folded.get(&key) {
            Some(Folded::Done(v)) => return Ok(*v),
            Some(Folded::None(why)) => return Err(*why),
            Some(Folded::OnTheWay) => {
                if let Some(at) = self.folding.iter().position(|k| *k == key) {
                    let values = self.folding[at..].to_vec();
                    self.circles.push(Circle { values, said: false });
                }
                return Err(NoValue::Itself);
            }
            None => {}
        }
        self.folded.insert(key.clone(), Folded::OnTheWay);
        self.folding.push(key.clone());
        // The declaration's scope has none of the names in scope where it is used, and what is
        // wrong in it is said where it is checked.
        let scopes = std::mem::take(&mut self.param_scopes);
        let selves = std::mem::take(&mut self.self_tys);
        let (item, said) = (self.item_type, self.diags.len());
        let value = self.declared_value(&key);
        self.diags.truncate(said);
        self.folding.pop();
        self.item_type = item;
        self.param_scopes = scopes;
        self.self_tys = selves;
        let kept = match value {
            Ok(v) => Folded::Done(v),
            Err(why) => Folded::None(why),
        };
        self.folded.insert(key, kept);
        value
    }

    fn declared_value(&mut self, key: &ConstKey) -> Result<Const, NoValue> {
        let unknown = NoValue::Unknown;
        let of = match key {
            ConstKey::Len(of) => of,
            key => key,
        };
        let (decl, module, file) = match of {
            ConstKey::Const(sym) => match self.const_decls.foreign.get(sym) {
                Some(v) => return Ok(*v),
                None => self.const_decls.consts.get(sym).ok_or(unknown)?.clone(),
            },
            ConstKey::Assoc(owner, name) => {
                self.item_type = Some(*owner);
                self.const_decls.assoc.get(&(*owner, name.clone())).ok_or(unknown)?.clone()
            }
            ConstKey::Variant(sym, index) => return self.variant_value(*sym, *index),
            ConstKey::Len(_) => return Err(unknown),
        };
        let ty = match &decl.ty {
            Some(t) => self.lower_type_in(t, module, file),
            None => self.const_value_type(&decl.value, module, file, 0).defaulted(),
        };
        if matches!(key, ConstKey::Len(_)) {
            let Ty::Array { len, .. } = ty else { return Err(unknown) };
            return Ok(Const::Int(len.into(), Some(IntTy::Usize)));
        }
        let site = Site { module, file, strict: false };
        let value = self.fold(&decl.value, Want::of(&ty), &site)?;
        match (ty, value) {
            (Ty::Int(i), Const::Int(v, _)) => Ok(Const::Int(self.wrap(v, i), Some(i))),
            (Ty::Float(f), Const::Float(v, _)) => Ok(Const::Float(rounded(v, f), Some(f))),
            (Ty::Bool, Const::Bool(_)) | (Ty::Char, Const::Char(_)) => Ok(value),
            (Ty::Named { sym, .. }, Const::Variant(e, _)) if sym == e => Ok(value),
            _ => Err(unknown),
        }
    }

    /// The number of the enum `sym`'s variant `index`: what `= n` gives it, or one more than
    /// the one before (spec §7.4). An imported enum's are the header's.
    fn variant_value(&mut self, sym: SymbolId, index: usize) -> Result<Const, NoValue> {
        let unknown = NoValue::Unknown;
        let Some((decl, module, file)) = self.const_decls.enums.get(&sym) else {
            let v = self.table.enum_value(sym, index).ok_or(unknown)?;
            return Ok(Const::Variant(sym, v));
        };
        let (module, file) = (*module, *file);
        let written = (0..=index).rev().find(|i| decl.variants[*i].value.is_some());
        let Some(at) = written else { return Ok(Const::Variant(sym, index as i128)) };
        if at < index {
            let Const::Variant(_, v) = self.named_const(ConstKey::Variant(sym, at))? else {
                return Err(unknown);
            };
            return Ok(Const::Variant(sym, v + (index - at) as i128));
        }
        let value = decl.variants[index].value.clone().ok_or(unknown)?;
        let backing = match decl.backing.clone().map(|t| self.lower_type_in(&t, module, file)) {
            Some(Ty::Int(i)) => i,
            _ => IntTy::I32,
        };
        let here = (self.module, self.file);
        (self.module, self.file) = (module, file);
        let v = self.fold_here(&value, backing);
        (self.module, self.file) = here;
        match v? {
            Const::Int(v, _) => Ok(Const::Variant(sym, v)),
            _ => Err(unknown),
        }
    }

    /// What each variant of the enum `sym` is given, by position: `None` for one with no
    /// `= n`, and for one whose value is an error, which [`Self::variant_number`] says.
    pub(crate) fn variant_values(&mut self, sym: SymbolId, e: &EnumDecl) -> Vec<Option<i128>> {
        let given = |cx: &mut Self, i: usize| match cx.named_const(ConstKey::Variant(sym, i)) {
            Ok(Const::Variant(_, v)) => Some(v),
            _ => None,
        };
        let written = |v: &dz_ast::EnumVariant| v.value.is_some();
        (0..e.variants.len())
            .map(|i| written(&e.variants[i]).then(|| given(self, i)).flatten())
            .collect()
    }

    /// Says that the constant sum `e`, which its body gives the type `i`, does not fit it. One with
    /// such a sum in it is not said: that sum is.
    pub(crate) fn refuse_overflow(&mut self, e: &Expr, i: IntTy) {
        let site = Site { module: self.module, file: self.file, strict: false };
        if let Err(Stop::Overflow(at, op, a, b, i)) = self.fold(e, Some(Want::Int(i)), &site) {
            if at == e.span {
                self.report_overflow(self.file, at, (op, a, b, i));
            }
        }
    }

    /// Once for each place: a body may be checked more than once, and a type is read again.
    fn report_overflow(
        &mut self,
        file: FileId,
        at: Span,
        (op, a, b, i): (&'static str, Option<i128>, i128, IntTy),
    ) {
        let said = |d: &Diagnostic| {
            d.code == Some(codes::CONSTANT_OVERFLOWS) && d.primary_span() == Some((file, at))
        };
        if self.diags.iter().any(said) {
            return;
        }
        let (lo, hi) = i.range(self.ws.target.pointer_bits());
        let name = i.name();
        let (what, wraps) = match (a, op) {
            (None, _) => (format!("`-` of {b}"), "wrapping_neg()"),
            (Some(a), "+") => (format!("{a} + {b}"), "wrapping_add(…)"),
            (Some(a), "-") => (format!("{a} - {b}"), "wrapping_sub(…)"),
            (Some(a), "*") => (format!("{a} * {b}"), "wrapping_mul(…)"),
            (Some(a), _) => (format!("{a} {op} {b}"), "wrapping_neg()"),
        };
        let d = Diagnostic::error(
            codes::CONSTANT_OVERFLOWS,
            format!("{what} does not fit in `{name}`"),
        )
        .at(file, at, format!("`{name}` holds {lo} to {hi}"))
        .with_help(format!(
            "give the numbers a wider type, or write `.{wraps}` where a wrap is meant (spec §5.1)"
        ));
        self.diags.push(d);
    }

    /// `v`, what `op` makes of `a` and `b`, in the type they have. One that does not fit it has no
    /// value.
    fn sum(
        &self,
        v: Option<i128>,
        (op, a, b): (&'static str, Option<i128>, i128),
        i: Option<IntTy>,
        at: Span,
    ) -> Result<Const, Stop> {
        let of = i.unwrap_or(IntTy::I32);
        let (lo, hi) = of.range(self.ws.target.pointer_bits());
        match v {
            Some(v) if lo <= v && v <= hi => Ok(Const::Int(v, i)),
            _ => Err(Stop::Overflow(at, op, a, b, of)),
        }
    }

    fn wrap(&self, v: i128, i: IntTy) -> i128 {
        let (lo, hi) = i.range(self.ws.target.pointer_bits());
        lo + (v.wrapping_sub(lo)).rem_euclid(hi - lo + 1)
    }

    /// An integer written as a literal: of its suffix's type, else of the one wanted.
    fn literal(
        &self,
        v: i128,
        suffix: Option<IntTy>,
        want: Option<Want>,
        at: Span,
        site: &Site,
    ) -> Result<Const, Stop> {
        match suffix.map(Want::Int).or(want) {
            None => Ok(Const::Int(v, None)),
            Some(Want::Float(f)) => Ok(Const::Float(rounded(v as f64, f), Some(f))),
            Some(Want::Int(i)) => match self.wrap(v, i) {
                w if w != v && site.strict => Err(Stop::OutOfRange(at, v, i)),
                w => Ok(Const::Int(w, Some(i))),
            },
        }
    }

    /// `v` as arithmetic takes it: an untyped integer is an `i32` by then (spec §2.5).
    fn settled(&self, v: Const, at: Span, site: &Site) -> Result<Const, Stop> {
        let Const::Int(n, None) = v else { return Ok(v) };
        match self.wrap(n, IntTy::I32) {
            w if w != n && site.strict => Err(Stop::OutOfRange(at, n, IntTy::I32)),
            w => Ok(Const::Int(w, None)),
        }
    }

    fn fold(&mut self, e: &Expr, want: Option<Want>, site: &Site) -> Result<Const, Stop> {
        let unknown = Err(Stop::Unknown(e.span));
        match &e.kind {
            ExprKind::Int(text) => {
                let Some(v) = parse_int_literal(text) else {
                    return Err(match int_literal_has_digits(text) {
                        true => Stop::TooLarge(e.span),
                        // The lexer's error.
                        false => Stop::Reported,
                    });
                };
                self.literal(v, int_suffix(text), want, e.span, site)
            }
            ExprKind::Float(text) => {
                let suffix = match literal_suffix_type(text) {
                    Some(Ty::Float(f)) => Some(f),
                    _ => None,
                };
                let wanted = match want {
                    Some(Want::Float(f)) => Some(f),
                    _ => None,
                };
                let ty = suffix.or(wanted);
                let v = parse_float_literal(text);
                Ok(Const::Float(ty.map_or(v, |f| rounded(v, f)), ty))
            }
            ExprKind::Bool(b) => Ok(Const::Bool(*b)),
            ExprKind::Char(text) => match decode_string_literal(text).chars().next() {
                Some(c) => Ok(Const::Char(c)),
                None => Err(Stop::Reported),
            },
            ExprKind::Unary { op, operand } => {
                // `-128` is one number, which an `i8` holds and `128` is not (spec §2.5).
                if *op == UnaryOp::Neg {
                    let number = match &operand.kind {
                        ExprKind::Int(t) => parse_int_literal(t).map(|v| (v, int_suffix(t))),
                        ExprKind::Path(p) => self.foreign_number(p, site).map(|v| (v, None)),
                        _ => None,
                    };
                    if let Some((v, suffix)) = number {
                        return self.literal(-v, suffix, want, e.span, site);
                    }
                }
                let v = self.fold(operand, want, site)?;
                match (op, self.settled(v, operand.span, site)?) {
                    (UnaryOp::Neg, Const::Int(v, i)) => {
                        self.sum(Some(-v), ("-", None, v), i, e.span)
                    }
                    (UnaryOp::BitNot, Const::Int(v, i)) => Ok(self.int(!v, i)),
                    (UnaryOp::Neg, Const::Float(v, f)) => Ok(Const::Float(-v, f)),
                    (UnaryOp::Not, Const::Bool(b)) => Ok(Const::Bool(!b)),
                    (op, v) => Err(Stop::Operand(e.span, op.as_str(), v)),
                }
            }
            ExprKind::Binary { op, lhs, rhs } => self.fold_binary(*op, lhs, rhs, e, want, site),
            ExprKind::Cast { expr, ty } => {
                let said = self.diags.len();
                let to = self.lower_type_in(ty, site.module, site.file);
                if !site.strict {
                    self.diags.truncate(said);
                }
                // The operand has no type wanted of it, and a literal keeps its whole value,
                // `3000000000 as u32` (T-0391).
                let v = self.fold(expr, None, site)?;
                match (to, v) {
                    (Ty::Error, _) => Err(Stop::Reported),
                    (Ty::Int(i), Const::Int(v, _) | Const::Variant(_, v)) => {
                        Ok(self.int(v, Some(i)))
                    }
                    (Ty::Int(i), Const::Bool(b)) => Ok(Const::Int(b.into(), Some(i))),
                    (Ty::Int(i), Const::Char(c)) => Ok(self.int(u32::from(c).into(), Some(i))),
                    (Ty::Int(i), Const::Float(v, _)) => {
                        // Toward zero, and to the nearest it holds; NaN is 0 (spec §10.6).
                        let (lo, hi) = i.range(self.ws.target.pointer_bits());
                        Ok(Const::Int((v as i128).clamp(lo, hi), Some(i)))
                    }
                    (Ty::Float(FloatTy::F32), Const::Int(v, _)) => {
                        Ok(Const::Float(f64::from(v as f32), Some(FloatTy::F32)))
                    }
                    (Ty::Float(f), Const::Int(v, _)) => Ok(Const::Float(v as f64, Some(f))),
                    (Ty::Float(f), Const::Float(v, _)) => Ok(Const::Float(rounded(v, f), Some(f))),
                    (Ty::Char, Const::Int(v, _)) => {
                        let c = u32::try_from(v).ok().and_then(char::from_u32);
                        c.map(Const::Char).ok_or(Stop::Unknown(e.span))
                    }
                    (Ty::Char, Const::Char(_)) | (Ty::Bool, Const::Bool(_)) => Ok(v),
                    _ => unknown,
                }
            }
            ExprKind::If(i) => self.fold_if(i, e, want, site),
            ExprKind::Block(b) => self.fold_block(b, e.span, want, site),
            ExprKind::Path(p) => self.fold_path(p, e.span, want, site),
            ExprKind::Call { callee, args } => self.fold_wrapping(callee, args, e, want, site),
            // A constant array's length, which its type says.
            ExprKind::Field { base, name, .. } if name.name == "len" => {
                let ExprKind::Path(p) = &base.kind else { return unknown };
                let Some(key) = self.const_named(p, site) else { return unknown };
                let len = self.named_const(ConstKey::Len(Box::new(key)));
                len.map_err(|why| why.at(e.span))
            }
            _ => unknown,
        }
    }

    /// `SEED.wrapping_mul(31)`, the sum of a constant that is meant to wrap.
    fn fold_wrapping(
        &mut self,
        callee: &Expr,
        args: &[Expr],
        e: &Expr,
        want: Option<Want>,
        site: &Site,
    ) -> Result<Const, Stop> {
        let unknown = Err(Stop::Unknown(e.span));
        let Some((base, name)) = wrapping_method(callee) else { return unknown };
        let a = self.fold(base, want, site)?;
        let Const::Int(x, i) = self.settled(a, base.span, site)? else { return unknown };
        let (v, i) = match args {
            [] if name == "wrapping_neg" => (-x, i),
            [by] if name != "wrapping_neg" => {
                let b = self.fold(by, a.typed().or(want), site)?;
                let Const::Int(y, j) = self.settled(b, by.span, site)? else { return unknown };
                let v = match name {
                    "wrapping_add" => x + y,
                    "wrapping_sub" => x - y,
                    _ => x.wrapping_mul(y),
                };
                (v, i.or(j))
            }
            _ => return unknown,
        };
        Ok(self.int(v, i))
    }

    /// `v` of the type `i`, wrapped to it: an `i32`'s where nothing typed it.
    fn int(&self, v: i128, i: Option<IntTy>) -> Const {
        Const::Int(self.wrap(v, i.unwrap_or(IntTy::I32)), i)
    }

    fn fold_binary(
        &mut self,
        op: BinaryOp,
        lhs: &Expr,
        rhs: &Expr,
        e: &Expr,
        want: Option<Want>,
        site: &Site,
    ) -> Result<Const, Stop> {
        use BinaryOp::*;
        let compares = matches!(op, Eq | Ne | Lt | Gt | Le | Ge);
        let want = want.filter(|_| !compares && !matches!(op, And | Or));
        let shifts = matches!(op, Shl | Shr);
        let mut a = self.fold(lhs, want, site)?;
        // Nor does a count take the type of what it shifts, unless it is of literals alone.
        let of = a.typed().or(want).filter(|_| !shifts || self.literal_shaped(rhs, site));
        let mut b = self.fold(rhs, of, site)?;
        // `1 + N`: a number with no type takes the other side's (spec §2.5). A shift's count is
        // apart from what it shifts, and types a literal alone, as the check of one does.
        if a.untyped() && b.typed().is_some() && (!shifts || self.literal_shaped(lhs, site)) {
            a = self.fold(lhs, b.typed(), site)?;
        }
        match (a, b) {
            (Const::Float(_, None), Const::Int(v, None)) => b = Const::Float(v as f64, None),
            (Const::Int(v, None), Const::Float(_, None)) => a = Const::Float(v as f64, None),
            _ => {}
        }
        let a = self.settled(a, lhs.span, site)?;
        // A count past an `i32` is taken modulo the width as any other is.
        let b = if shifts { b } else { self.settled(b, rhs.span, site)? };
        let mixed = Err(match (a, b) {
            (Const::Int(..), Const::Int(..)) | (Const::Float(..), Const::Float(..)) => {
                Stop::Mixed(e.span, op.as_str(), a, b)
            }
            _ if self.const_type_name(a) == self.const_type_name(b) => {
                Stop::Operand(e.span, op.as_str(), a)
            }
            _ => Stop::Mixed(e.span, op.as_str(), a, b),
        });
        if compares {
            let order = match (a, b) {
                (Const::Int(x, i), Const::Int(y, j)) if i == j || !site.strict => Some(x.cmp(&y)),
                (Const::Float(x, i), Const::Float(y, j)) if i == j || !site.strict => {
                    x.partial_cmp(&y)
                }
                (Const::Char(x), Const::Char(y)) => Some(x.cmp(&y)),
                (Const::Variant(s, x), Const::Variant(t, y)) if s == t => Some(x.cmp(&y)),
                (Const::Bool(x), Const::Bool(y)) if matches!(op, Eq | Ne) => Some(x.cmp(&y)),
                _ => return mixed,
            };
            return Ok(Const::Bool(match op {
                Eq => order.is_some_and(|o| o.is_eq()),
                Ne => !order.is_some_and(|o| o.is_eq()),
                Lt => order.is_some_and(|o| o.is_lt()),
                Gt => order.is_some_and(|o| o.is_gt()),
                Le => order.is_some_and(|o| o.is_le()),
                _ => order.is_some_and(|o| o.is_ge()),
            }));
        }
        let v = match (a, b) {
            (Const::Bool(x), Const::Bool(y)) if op == And => return Ok(Const::Bool(x && y)),
            (Const::Bool(x), Const::Bool(y)) if op == Or => return Ok(Const::Bool(x || y)),
            (Const::Int(x, i), Const::Int(y, j)) if i == j || shifts || !site.strict => {
                let of = i.unwrap_or(IntTy::I32);
                let (lo, hi) = of.range(self.ws.target.pointer_bits());
                let width = 128 - (hi - lo).leading_zeros();
                let sum = |v| self.sum(v, (op.as_str(), Some(x), y), i, e.span);
                let v = match op {
                    Add => return sum(Some(x + y)),
                    Sub => return sum(Some(x - y)),
                    Mul => return sum(x.checked_mul(y)),
                    Div | Rem if y == 0 => return Err(Stop::ZeroDivisor(rhs.span)),
                    Div => return sum(Some(x / y)),
                    Rem => x % y,
                    BitAnd => x & y,
                    BitOr => x | y,
                    BitXor => x ^ y,
                    Shl | Shr => {
                        if site.strict && !(0..width as i128).contains(&y) {
                            self.warn_shift(site.file, rhs.span, y, width, of.name());
                        }
                        // Modulo the width, whatever the count's sign (spec §5.1).
                        let by = y.rem_euclid(width as i128) as u32;
                        if op == Shl {
                            ((x as u128) << by) as i128
                        } else {
                            x >> by
                        }
                    }
                    _ => return mixed,
                };
                self.int(v, i)
            }
            (Const::Float(x, i), Const::Float(y, j)) if i == j || !site.strict => {
                let v = match op {
                    Add => x + y,
                    Sub => x - y,
                    Mul => x * y,
                    Div => x / y,
                    Rem => x % y,
                    _ => return mixed,
                };
                Const::Float(i.map_or(v, |f| rounded(v, f)), i)
            }
            _ => return mixed,
        };
        Ok(v)
    }

    /// `if a { x } else { y }` of constants. The arm not taken is held to the same rules, as an
    /// `if`'s both are.
    fn fold_if(
        &mut self,
        i: &dz_ast::IfExpr,
        e: &Expr,
        want: Option<Want>,
        site: &Site,
    ) -> Result<Const, Stop> {
        let (None, Some(otherwise)) = (&i.binding, &i.else_branch) else {
            return Err(Stop::Unknown(e.span));
        };
        let taken = match self.fold(&i.cond, None, site)? {
            Const::Bool(b) => b,
            v => return Err(Stop::Operand(i.cond.span, "if", v)),
        };
        let mut a = self.fold_block(&i.then, i.then.span, want, site)?;
        let mut b = self.fold(otherwise, a.typed().or(want), site)?;
        if a.untyped() && b.typed().is_some() {
            a = self.fold_block(&i.then, i.then.span, b.typed(), site)?;
        }
        match (a, b) {
            (Const::Float(_, None), Const::Int(v, None)) => b = Const::Float(v as f64, None),
            (Const::Int(v, None), Const::Float(_, None)) => a = Const::Float(v as f64, None),
            _ => {}
        }
        let alike = match (a, b) {
            (Const::Int(_, i), Const::Int(_, j)) => i == j,
            (Const::Float(_, i), Const::Float(_, j)) => i == j,
            (Const::Variant(s, _), Const::Variant(t, _)) => s == t,
            (Const::Bool(_), Const::Bool(_)) | (Const::Char(_), Const::Char(_)) => true,
            _ => false,
        };
        if !alike && site.strict {
            return Err(Stop::Mixed(e.span, "if", a, b));
        }
        let a = self.settled(a, i.then.span, site)?;
        let b = self.settled(b, otherwise.span, site)?;
        Ok(if taken { a } else { b })
    }

    /// A block that is one value, `{ 4 }`: an `if`'s arm, or an `expr` macro's expansion.
    fn fold_block(
        &mut self,
        b: &dz_ast::Block,
        at: Span,
        want: Option<Want>,
        site: &Site,
    ) -> Result<Const, Stop> {
        match &b.stmts[..] {
            [dz_ast::Stmt { kind: dz_ast::StmtKind::Expr(x), .. }] => self.fold(x, want, site),
            _ => Err(Stop::Unknown(at)),
        }
    }

    fn fold_path(
        &mut self,
        p: &Path,
        at: Span,
        want: Option<Want>,
        site: &Site,
    ) -> Result<Const, Stop> {
        if let Some((i, v)) = self.limit_named(p, site.module, site.file) {
            return Ok(Const::Int(v, Some(i)));
        }
        if let Some(v) = self.foreign_number(p, site) {
            return self.literal(v, None, want, at, site);
        }
        let Some(key) = self.const_named(p, site) else { return Err(Stop::Unknown(at)) };
        self.named_const(key).map_err(|why| why.at(at))
    }

    /// The constant or the variant a path names, resolved from where the path was written.
    fn const_named(&self, p: &Path, site: &Site) -> Option<ConstKey> {
        let names: Vec<&str> = p.segments.iter().map(|s| s.name.name.as_str()).collect();
        let (sym, used) = match names.first() {
            Some(&"Self") => (self.self_type_named()?, 1),
            _ => self.res.path_item(site.module, site.file, &names)?,
        };
        match &names[used..] {
            [] => {
                let decls = &self.const_decls;
                let known = decls.consts.contains_key(&sym) || decls.foreign.contains_key(&sym);
                known.then_some(ConstKey::Const(sym))
            }
            [name] => {
                if let Some(ItemSig::Enum { variants, .. }) = self.table.get(sym) {
                    let at = variants.iter().position(|v| v.name == *name)?;
                    return Some(ConstKey::Variant(sym, at));
                }
                if let Some((decl, ..)) = self.const_decls.enums.get(&sym) {
                    let at = decl.variants.iter().position(|v| v.name.name == *name)?;
                    return Some(ConstKey::Variant(sym, at));
                }
                let key = (sym, (*name).to_owned());
                let known = self.const_decls.assoc.contains_key(&key);
                known.then_some(ConstKey::Assoc(key.0, key.1))
            }
            _ => None,
        }
    }

    /// The type `Self` names where a type or a body is being read.
    fn self_type_named(&self) -> Option<SymbolId> {
        let said = self.self_tys.iter().rev().flatten().next().and_then(|t| t.named());
        said.or(self.item_type)
    }

    /// The value of the imported integer constant a path names, a macro or an enumerator, which
    /// is a literal of that value wherever one may stand (spec §15.2).
    fn foreign_number(&self, p: &Path, site: &Site) -> Option<i128> {
        let sym = self.foreign_const(p, site.module, site.file)?;
        self.table.foreign_ints.get(&sym).copied()
    }

    /// Whether `e` is made of literals and arithmetic alone, `1` or `(1 + 2)`, as
    /// `Body::literal_shaped` asks of a shift's left side.
    fn literal_shaped(&self, e: &Expr, site: &Site) -> bool {
        use BinaryOp::*;
        match &e.kind {
            ExprKind::Int(_) | ExprKind::Float(_) => true,
            ExprKind::Path(p) => self.foreign_const(p, site.module, site.file).is_some(),
            ExprKind::Unary { op: UnaryOp::Neg | UnaryOp::BitNot, operand } => {
                self.literal_shaped(operand, site)
            }
            ExprKind::Binary {
                op: Add | Sub | Mul | Div | Rem | BitAnd | BitOr | BitXor | Shl | Shr,
                lhs,
                rhs,
            } => self.literal_shaped(lhs, site) && self.literal_shaped(rhs, site),
            _ => false,
        }
    }

    /// The integer type and the value that `i32::MAX` or `u8::MIN` names (spec §5.1, D-0230).
    /// No declaration takes a built-in type's name, so where it is written does not matter; a
    /// header's name for one, `c::GLint::MAX`, is found from the file (D-0239).
    fn limit_named(&self, p: &Path, module: ModuleId, file: FileId) -> Option<(IntTy, i128)> {
        let (limit, ty) = p.segments.split_last()?;
        let named = match ty {
            [ty] => IntTy::from_name(&ty.name.name),
            _ => None,
        };
        let i = named.or_else(|| {
            let names: Vec<&str> = ty.iter().map(|s| s.name.name.as_str()).collect();
            let (sym, used) = self.res.path_item(module, file, &names)?;
            match self.table.get(sym)? {
                ItemSig::TypeAlias(Ty::Int(i)) if used == names.len() => Some(*i),
                _ => None,
            }
        })?;
        Some((i, int_limit(i, &limit.name.name, self.ws.target.pointer_bits())?))
    }

    /// The constant a path names, resolved from the file the path was written in.
    fn const_symbol(&self, p: &Path, module: ModuleId, file: FileId) -> Option<SymbolId> {
        match self.const_named(p, &Site { module, file, strict: false })? {
            ConstKey::Const(sym) if self.const_decls.consts.contains_key(&sym) => Some(sym),
            _ => None,
        }
    }

    /// What a message calls the type of `v`.
    fn const_type_name(&self, v: Const) -> String {
        match v {
            Const::Int(_, i) => i.map_or("{integer}", |i| i.name()).to_owned(),
            Const::Float(_, None) => "{float}".to_owned(),
            Const::Float(_, Some(f)) => self.name_of(&Ty::Float(f)),
            Const::Bool(_) => "bool".to_owned(),
            Const::Char(_) => "char".to_owned(),
            Const::Variant(sym, _) => self.res.symbol(sym).name.clone(),
        }
    }

    /// The warning for a shift by a constant that is not one of the width's places (spec §5.1),
    /// once for each place: a type is read more than once.
    pub(crate) fn warn_shift(&mut self, file: FileId, at: Span, by: i128, width: u32, name: &str) {
        let said = |d: &Diagnostic| {
            d.code == Some(codes::SHIFT_PAST_WIDTH) && d.primary_span() == Some((file, at))
        };
        if self.diags.iter().any(said) {
            return;
        }
        let kept = by.rem_euclid(width as i128);
        let d = Diagnostic::warning(
            codes::SHIFT_PAST_WIDTH,
            format!("this shifts a value of `{name}`, {width} bits wide, by {by}"),
        )
        .at(file, at, format!("shifts by {kept}"))
        .with_help(
            "a shift takes its count modulo the width: make the value wider first, `(x as i64) << n`, \
             or write the count meant (spec §5.1)",
        );
        self.diags.push(d);
    }

    /// The imported constant with no type of its own a path names, as [`Self::const_symbol`]
    /// finds one of Dazzle's: an integer macro or an enumerator, or a float macro (§15.2).
    fn foreign_const(&self, p: &Path, module: ModuleId, file: FileId) -> Option<SymbolId> {
        let names: Vec<&str> = p.segments.iter().map(|s| s.name.name.as_str()).collect();
        let (sym, used) = self.res.path_item(module, file, &names)?;
        let untyped = |t: &Ty| t.is_untyped_literal();
        let named = used == names.len()
            && !self.const_decls.consts.contains_key(&sym)
            && matches!(self.table.get(sym), Some(ItemSig::Const(t)) if untyped(t));
        named.then_some(sym)
    }

    /// The type of an un-annotated constant's value (spec §2.5): what its literals, its casts
    /// and the constants it names make it, or an error where those do not say. An untyped literal stays untyped here so that `4 * N`
    /// with a `u8` `N` is a `u8`, and is defaulted only at the very end.
    pub(super) fn const_value_type(
        &mut self,
        e: &Expr,
        module: ModuleId,
        file: FileId,
        depth: u32,
    ) -> Ty {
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
            // And `BASE.wrapping_add(1)` is what `BASE` is.
            ExprKind::Call { callee, .. } => match wrapping_method(callee) {
                Some((base, _)) => self.const_value_type(base, module, file, depth + 1),
                None => Ty::Error,
            },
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
                if let Some((i, _)) = self.limit_named(p, module, file) {
                    return Ty::Int(i);
                }
                if let Some(sym) = self.foreign_const(p, module, file) {
                    let Some(ItemSig::Const(t)) = self.table.get(sym) else { return Ty::Error };
                    return t.clone();
                }
                let Some(sym) = self.const_symbol(p, module, file) else { return Ty::Error };
                // Kept, or `const C = B + B` over `const B = A + A` doubles at each step.
                if let Some(t) = self.const_types.get(&sym) {
                    return t.clone();
                }
                let Some((decl, m, f)) = self.const_decls.consts.get(&sym).cloned() else {
                    return Ty::Error;
                };
                self.const_types.insert(sym, Ty::Error);
                let ty = match &decl.ty {
                    // An annotated constant is its annotation, lowered where it was written.
                    Some(t) => self.lower_type_in(t, m, f),
                    None => self.const_value_type(&decl.value, m, f, depth + 1),
                };
                self.const_types.insert(sym, ty.clone());
                ty
            }
            _ => Ty::Error,
        }
    }
}

/// The integer type a literal's suffix fixes, `5u8`.
fn int_suffix(text: &str) -> Option<IntTy> {
    match literal_suffix_type(text) {
        Some(Ty::Int(i)) => Some(i),
        _ => None,
    }
}

/// `v` as its type holds it.
fn rounded(v: f64, f: FloatTy) -> f64 {
    match f {
        FloatTy::F32 => f64::from(v as f32),
        FloatTy::F64 => v,
    }
}
