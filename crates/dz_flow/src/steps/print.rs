//! [`Steps`] as text, for a person and for the tests.
//!
//! ```text
//! fn `pick`(cs: &[]Squad, i: usize) -> …
//! b0:
//!     %0 = &cs*[i].name
//!     %1 = call `len`(%0)
//!     if %1 then b1 else b2
//! ```
//!
//! A name is the source's, with `'2` after it for a second local of that name; `%3` is a
//! temporary; a number is a literal, and `lit` any other. What an instruction does:
//!
//! - `a = &p`, `a = &mut p`: a borrow. `a = p`: a copy. `a = move p`: a move.
//! - `p := a`: a write, where nothing was; `p <- a` where a value was, which ends; `p <-? a`
//!   where one may have been.
//! - `a = call f(b, c)`: a call; after it, in `[ ]`, why it is there, when nobody wrote it so.
//! - `a = make struct { .x: b }`: a value put together.
//! - `drop p`, `drop? p`: its value ends, or ends if it is there. `gone p`: only its storage
//!   does. `drop rest p`: what a loop did not take of it.
//! - `use a`: it is read, and nothing keeps it.
//!
//! A path is a name and its steps: `.x` a field, `.0` a tuple's part, `[2]`, `[i]` and `[i+1]` an
//! element, `[_]` any one, `[..]` a run of them, `*` through a reference or a slice, `^` into
//! what an `own ^T` owns, `^?` through a `^T`, `<Circle>` what a variant holds, `<some>`, `<ok>`
//! and `<error>` what an optional or a call's result does, `?` what cannot be named.

use std::collections::HashMap;
use std::fmt::Write as _;

use dz_check::{ItemSig, TypeTable};
use dz_hir::ty::Ty;
use dz_hir::{Body, BodyOwner, Callee as HirCallee, ExprKind};
use dz_resolve::Resolution;

use super::{
    Block, Callee, Case, Element, End, Ending, Given, Made, NameId, NameKind, Old, Op, Part, Path,
    Step, Steps, Terminator, Why,
};

/// What names the items a [`Steps`] is about.
pub struct Printer<'a> {
    pub body: &'a Body,
    pub table: &'a TypeTable,
    pub res: &'a Resolution,
}

/// The name of a body, as `dz steps --fn` takes it: `add`, `World::step`.
pub fn owner_name(owner: &BodyOwner, table: &TypeTable, res: &Resolution) -> String {
    let of = |s: &dz_resolve::SymbolId| res.symbol(*s).name.clone();
    match owner {
        BodyOwner::Fn(s) | BodyOwner::Const(s) | BodyOwner::Static(s) => of(s),
        BodyOwner::Method { owner, name }
        | BodyOwner::AssocConst { owner, name }
        | BodyOwner::TraitDefaults { owner, name } => format!("{}::{name}", of(owner)),
        BodyOwner::Ctor { owner, index } => match index {
            0 => format!("{}::init", of(owner)),
            n => format!("{}::init#{}", of(owner), n + 1),
        },
        BodyOwner::Copy(s) => format!("{}::copy", of(s)),
        BodyOwner::Drop(s) => format!("{}::drop", of(s)),
        BodyOwner::FieldDefault { owner, index } => {
            let field = table.struct_sig(*owner).and_then(|s| s.fields.get(*index));
            format!("{}::{}", of(owner), field.map_or("?", |f| f.name.as_str()))
        }
        BodyOwner::PayloadDefault { owner, variant, index } => {
            format!("{}::{variant}::{index}", of(owner))
        }
        BodyOwner::ImplMethod { imp, name } => match table.impls().get(*imp as usize) {
            Some(i) => {
                let on = match i.self_ty.peeled() {
                    Ty::Named { sym, .. } => of(sym),
                    t => ty_name(t, res),
                };
                format!("{on}::{name}")
            }
            None => name.clone(),
        },
        BodyOwner::Closure { parent, index } => {
            format!("{}::closure#{index}", owner_name(parent, table, res))
        }
    }
}

fn ty_name(t: &Ty, res: &Resolution) -> String {
    let list = |ts: &[Ty]| ts.iter().map(|t| ty_name(t, res)).collect::<Vec<_>>().join(", ");
    let writable = |m: &bool| if *m { "mut " } else { "" };
    match t {
        Ty::Named { sym, args } => {
            let name = &res.symbol(*sym).name;
            if args.is_empty() {
                name.clone()
            } else {
                format!("{name}<{}>", list(args))
            }
        }
        Ty::Ref { mutable, inner } => format!("&{}{}", writable(mutable), ty_name(inner, res)),
        Ty::Ptr { mutable, inner } => format!("^{}{}", writable(mutable), ty_name(inner, res)),
        Ty::OwnPtr { mutable, inner } => {
            format!("own ^{}{}", writable(mutable), ty_name(inner, res))
        }
        Ty::Optional(i) => format!("{}?", ty_name(i, res)),
        Ty::Fallible(i) => format!("{}!", ty_name(i, res)),
        Ty::Slice { mutable, elem } => format!("[]{}{}", writable(mutable), ty_name(elem, res)),
        Ty::ConstSlice(elem) => format!("const []{}", ty_name(elem, res)),
        Ty::Array { len, elem } => format!("[{len}]{}", ty_name(elem, res)),
        Ty::Tuple(ts) => format!("({})", list(ts)),
        Ty::Range(i) => format!("range<{}>", ty_name(i, res)),
        Ty::Fn { params, view, .. } => {
            format!("{}fn({})", if *view { "view " } else { "" }, list(params))
        }
        Ty::Int(i) => i.name().to_owned(),
        Ty::Float(f) => f.name().to_owned(),
        Ty::Bool => "bool".into(),
        Ty::Char => "char".into(),
        Ty::Str => "str".into(),
        Ty::ConstStr => "const str".into(),
        Ty::CStr | Ty::ConstCStr | Ty::RawCStr => "cstr".into(),
        Ty::Param(p) => p.name.to_string(),
        Ty::Assoc(p) => format!("{}::{}", ty_name(&p.on, res), p.name),
        Ty::SelfTy => "Self".into(),
        Ty::Each(e) => format!("..{}", ty_name(&e.ty, res)),
        Ty::Variant(sym, i, _) => format!("{}#{i}", res.symbol(*sym).name),
        Ty::Builtin(b) => b.name().to_owned(),
        Ty::Void => "void".into(),
        Ty::Never => "never".into(),
        Ty::Error | Ty::IntLit | Ty::FloatLit => "?".into(),
    }
}

impl Printer<'_> {
    pub fn print(&self, steps: &Steps) -> String {
        let names = self.names(steps);
        let mut out = String::new();
        let name = owner_name(&steps.owner, self.table, self.res);
        let part = match steps.part {
            Part::Body => String::new(),
            Part::ParamDefault(i) => format!(", the default of parameter {i}"),
        };
        let params = steps.params.iter().map(|p| {
            format!("{}: {}", names[p.index()], ty_name(&steps.names[p.index()].ty, self.res))
        });
        let params = params.collect::<Vec<_>>().join(", ");
        let _ = writeln!(out, "fn `{name}`({params}){part}");
        let one = P { p: self, steps, names: &names };
        for (i, b) in steps.blocks.iter().enumerate() {
            let _ = writeln!(out, "b{i}:");
            one.block(b, &mut out);
        }
        out
    }

    fn names(&self, steps: &Steps) -> Vec<String> {
        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut temps = 0;
        let mut unique = |n: String| {
            let count = seen.entry(n.clone()).or_default();
            *count += 1;
            if *count == 1 {
                n
            } else {
                format!("{n}'{count}")
            }
        };
        let local = |l: &dz_hir::LocalId| self.body.local(*l).name.clone();
        let each = steps.names.iter().map(|n| match &n.kind {
            NameKind::Local(l) | NameKind::Param(l) => unique(local(l)),
            NameKind::Static(s) => self.res.symbol(*s).name.clone(),
            NameKind::Const(e) => match &self.body.expr(*e).kind {
                ExprKind::Const(s) => self.res.symbol(*s).name.clone(),
                ExprKind::AssocConst { name, .. } => name.clone(),
                _ => "const".into(),
            },
            NameKind::Literal(Some(v)) => v.to_string(),
            NameKind::Literal(None) => "lit".into(),
            NameKind::Captures => unique("captures".into()),
            NameKind::Temp => {
                temps += 1;
                format!("%{}", temps - 1)
            }
        });
        each.collect()
    }
}

struct P<'a> {
    p: &'a Printer<'a>,
    steps: &'a Steps,
    names: &'a [String],
}

impl P<'_> {
    fn name(&self, n: NameId) -> &str {
        &self.names[n.index()]
    }

    fn list(&self, ns: &[NameId]) -> String {
        ns.iter().map(|n| self.name(*n)).collect::<Vec<_>>().join(", ")
    }

    fn block(&self, b: &Block, out: &mut String) {
        for i in &b.instrs {
            let mark = if i.is_unsafe { "unsafe " } else { "" };
            let _ = writeln!(out, "    {mark}{}", self.op(&i.op));
        }
        let end = match &b.end {
            Terminator::Jump(t) => format!("go b{}", t.0),
            Terminator::Branch { on, yes, no } => {
                let on = on.map_or("another", |n| self.name(n));
                format!("if {on} then b{} else b{}", yes.0, no.0)
            }
            Terminator::Switch { on, cases } => {
                let cases = cases.iter().map(|(c, b)| format!("{} b{}", self.case(on, c), b.0));
                format!("switch {} {{ {} }}", self.path(on), cases.collect::<Vec<_>>().join(", "))
            }
            Terminator::Return(Some(n)) => format!("return {}", self.name(*n)),
            Terminator::Return(None) => "return".into(),
            Terminator::Stop => "stop".into(),
        };
        let _ = writeln!(out, "    {end}");
    }

    fn case(&self, on: &Path, c: &Case) -> String {
        match c {
            Case::Variant(v) => {
                let t = self.ty_at(on);
                self.variant(&t, *v)
            }
            Case::Value(e) => {
                let value = self.p.body.expr(*e);
                match &value.kind {
                    ExprKind::Int(v) => v.to_string(),
                    ExprKind::Str(s) => format!("{s:?}"),
                    ExprKind::Bool(b) => b.to_string(),
                    ExprKind::Char(c) => format!("{c:?}"),
                    _ => "value".into(),
                }
            }
            Case::Holds => "holds".into(),
            Case::Empty => "empty".into(),
            Case::Else => "else".into(),
        }
    }

    fn ty_at(&self, p: &Path) -> Ty {
        let mut t = (self.steps.names[p.root.index()].ty.clone(), false);
        for s in &p.steps {
            match super::step_type(self.p.table, &t.0, t.1, s) {
                Ok(next) => t = next,
                Err(_) => return Ty::Error,
            }
        }
        t.0
    }

    fn variant(&self, t: &Ty, index: usize) -> String {
        let found = match t.peeled() {
            Ty::Named { sym, .. } => match self.p.table.get(*sym) {
                Some(ItemSig::Union { variants, .. }) => {
                    variants.get(index).map(|v| v.name.clone())
                }
                Some(ItemSig::Enum { variants, .. }) => variants.get(index).map(|v| v.name.clone()),
                _ => None,
            },
            _ => None,
        };
        found.unwrap_or_else(|| format!("#{index}"))
    }

    fn path(&self, p: &Path) -> String {
        let mut out = self.name(p.root).to_owned();
        let mut t = (self.steps.names[p.root.index()].ty.clone(), false);
        for s in &p.steps {
            out.push_str(&self.step(&t.0, s));
            t = super::step_type(self.p.table, &t.0, t.1, s).unwrap_or((Ty::Error, false));
        }
        out
    }

    fn step(&self, of: &Ty, s: &Step) -> String {
        let end = |e: &End| match e {
            End::Front(i) => i.to_string(),
            End::Back(i) => format!("-{i}"),
        };
        match s {
            Step::Field(n) | Step::Overlaid(n) => format!(".{n}"),
            Step::AnyField(_) | Step::AnyPart => "._".into(),
            Step::Part(i) => format!(".{i}"),
            Step::Parts(a, b) => format!(".({}..{})", end(a), end(b)),
            Step::Element(Element::Literal(i)) => format!("[{i}]"),
            Step::Element(Element::Name { name, plus: 0 }) => format!("[{}]", self.name(*name)),
            Step::Element(Element::Name { name, plus }) => {
                format!("[{}{plus:+}]", self.name(*name))
            }
            Step::Element(Element::Any) => "[_]".into(),
            Step::Range => "[..]".into(),
            Step::Payload(v) => format!("<{}>", self.variant(of, *v)),
            Step::Some => "<some>".into(),
            Step::Ok => "<ok>".into(),
            Step::Error => "<error>".into(),
            Step::Deref => "*".into(),
            Step::Owned => "^".into(),
            Step::Raw => "^?".into(),
            Step::Unknown => "?".into(),
        }
    }

    fn op(&self, op: &Op) -> String {
        match op {
            Op::Borrow { to, place, mutable } => {
                let m = if *mutable { "mut " } else { "" };
                format!("{} = &{m}{}", self.name(*to), self.path(place))
            }
            Op::Read { to, place, moved } => {
                let m = if *moved { "move " } else { "" };
                format!("{} = {m}{}", self.name(*to), self.path(place))
            }
            Op::Write { place, value, old } => {
                let how = match old {
                    Old::None => ":=",
                    Old::Value => "<-",
                    Old::Maybe => "<-?",
                };
                format!("{} {how} {}", self.path(place), self.name(*value))
            }
            Op::Call { to, callee, args, why } => {
                let to = to.map_or(String::new(), |n| format!("{} = ", self.name(n)));
                let why = match why {
                    Why::Written | Why::Builtin => "",
                    Why::Operator => " [operator]",
                    Why::Index => " [index]",
                    Why::Loop => " [loop]",
                    Why::Default => " [default]",
                    Why::Clone => " [clone]",
                    Why::Format => " [format]",
                    Why::Constant => " [constant]",
                };
                format!("{to}call {}({}){why}", self.callee(callee), self.list(args))
            }
            Op::Make { to, what, parts } => {
                let ty = &self.steps.names[to.index()].ty;
                let parts = parts.iter().map(|(step, given)| {
                    let given = match given {
                        Given::Value(n) => self.name(*n),
                        Given::Later => "later",
                    };
                    match step {
                        Some(s) => format!("{}: {given}", self.step(ty, s)),
                        None => given.to_owned(),
                    }
                });
                let parts = parts.collect::<Vec<_>>().join(", ");
                format!("{} = make {} {{ {parts} }}", self.name(*to), self.made(what, ty))
                    .replace("{  }", "{ }")
            }
            Op::End { place, how, maybe } => {
                let how = match how {
                    Ending::Drop => "drop",
                    Ending::DropRest => "drop rest",
                    Ending::Gone => "gone",
                };
                format!("{how}{} {}", if *maybe { "?" } else { "" }, self.path(place))
            }
            Op::Use { name } => format!("use {}", self.name(*name)),
            Op::Parallel { begins: true, .. } => "together {".into(),
            Op::Parallel { begins: false, .. } => "}".into(),
        }
    }

    fn made(&self, what: &Made, ty: &Ty) -> String {
        match what {
            Made::Struct => "struct".into(),
            Made::Tuple => "tuple".into(),
            Made::Pack => "pack".into(),
            Made::Array => "array".into(),
            Made::Range => "range".into(),
            Made::Variant(v) => self.variant(ty, *v),
            Made::Some => "some".into(),
            Made::Ok => "ok".into(),
            Made::Error => "error".into(),
            Made::Closure(i) => format!("closure#{i}"),
            Made::Convert => format!("as {}", ty_name(ty, self.p.res)),
            Made::Operator => "value".into(),
            Made::Len => "len".into(),
            Made::Count => "count".into(),
        }
    }

    fn callee(&self, c: &Callee) -> String {
        let of = |s: &dz_resolve::SymbolId| self.p.res.symbol(*s).name.clone();
        let name = match c {
            Callee::Written(_) => match c.written(self.p.body) {
                Some(HirCallee::Fn { sym, .. }) => of(sym),
                Some(
                    HirCallee::Method { owner, name, .. }
                    | HirCallee::BaseMethod { owner, name, .. }
                    | HirCallee::Assoc { owner, name, .. },
                ) => format!("{}::{name}", of(owner)),
                Some(HirCallee::TraitFn { trait_sym, name, .. }) => {
                    format!("{}::{name}", of(trait_sym))
                }
                Some(HirCallee::Ctor { owner, .. }) => of(owner),
                Some(HirCallee::Value(_)) | None => return "value".into(),
            },
            Callee::Loop(name) => (*name).to_owned(),
            Callee::Clone => "clone".into(),
            Callee::Constant(e) => match &self.p.body.expr(*e).kind {
                ExprKind::Const(s) => of(s),
                ExprKind::AssocConst { owner, name } => format!("{}::{name}", of(owner)),
                _ => "constant".into(),
            },
            Callee::ParamDefault { call, index } => {
                let c = Callee::Written(*call);
                return format!("the default {index} of {}", self.callee(&c));
            }
            Callee::Default(owner) => owner_name(owner, self.p.table, self.p.res),
            Callee::DefaultOf(t) => return format!("the default of {}", ty_name(t, self.p.res)),
            Callee::Builtin(name) => name.to_string(),
        };
        format!("`{name}`")
    }
}
