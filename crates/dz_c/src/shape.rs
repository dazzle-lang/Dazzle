//! How to take each type of the program's state apart and make one, for `dz dev` to keep the state in new
//! code where a type has changed (spec §17.6, T-1583): a row for each type, with what it holds, where
//! that is, what a field with nothing to keep starts at and what drops one that has gone. The runtime
//! puts the old code's rows beside the new code's and matches them by name (`runtime/reshape.c`).
//!
//! A type is met **by value**, and then its row says all of that, or **behind** a pointer, where nothing
//! can be moved: such a row says only what the type is and holds, so that the runtime can tell that a
//! type which changed is behind one, and start the program again. What an `Rc` shares is met by value: all
//! that share it are counted before any of it is moved.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;

use dz_check::ItemSig;
use dz_hir::ty::Ty;
use dz_hir::BodyOwner;
use dz_resolve::{SymbolId, SymbolKind};

use crate::hot::fnv1a;
use crate::types::field_name;
use crate::{c_string_text, Gen};

/// What a row is, as `runtime/dz_rt.h` numbers them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A number, a `bool`: never different.
    Plain = 0,
    /// Holds others where they cannot be written anew: a pointer, a C or C++ library's type.
    Held = 1,
    Struct = 2,
    /// A struct whose layout is more than its fields: packed, or with a table.
    Rigid = 3,
    Tuple = 4,
    Array = 5,
    Optional = 6,
    Union = 7,
    Enum = 8,
    /// One of `std`'s that writes what it holds anew itself, `ReshapeItems`.
    Keeper = 9,
    /// A plain function kept as a value: the new code's by that name takes its place, `fixed` being its
    /// C type and `is` all that it is lent and gives.
    Function = 10,
}

struct Part {
    name: String,
    shown: String,
    /// The row of its type; empty for a variant's name, whose number is `at`.
    ty: String,
    at: String,
    /// The function that makes one where there is none to keep.
    make: String,
}

pub(crate) struct Shape {
    shown: String,
    kind: Kind,
    /// Must be the same for a value to be kept, whatever its fields.
    fixed: String,
    is: u64,
    size: String,
    align: String,
    /// An array's length, and the size of the flag or the number of an optional or an enum. For what a
    /// pointer cannot hold either, a C++ object, 1: it stays where it is.
    count: String,
    parts: Vec<Part>,
    drop: String,
    items: String,
    look: String,
}

/// Why a static's value stays where it is, as `runtime/dz_rt.h` numbers them.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum StaticHeld {
    #[default]
    No = 0,
    /// Each thread has its own.
    EachThread = 1,
    /// A `Mutex`, an atomic: a thread may be in it.
    Shared = 2,
    /// Another module's: a library's `on run` is in the middle of code that uses it.
    Library = 3,
}

#[derive(Default)]
pub(crate) struct Shapes {
    rows: BTreeMap<String, Shape>,
    /// The functions the rows name.
    defs: String,
    /// Each trait, and each struct with `virtual` methods, that something points at.
    objects: BTreeSet<SymbolId>,
    /// Each static, as the program names it: what keeps it in its place, and whether its drop needs
    /// the main thread.
    pub(crate) statics: BTreeMap<String, (StaticHeld, bool)>,
}

/// The row of all the program's statics.
const STATICS: &str = "~statics";

fn objects_of(sym: SymbolId) -> String {
    format!("~objects {sym:?}")
}

impl Gen<'_> {
    /// The rows of all that `state` holds, and of all that the program's statics do. Asked for while
    /// there are functions still to lower, as the defaults and the drops are.
    pub(crate) fn hot_shapes(&mut self, state: &Ty) -> Shapes {
        let mut out = Shapes::default();
        let mut behind = VecDeque::new();
        self.shape_values(&mut out, state.clone(), &mut behind);
        let statics: Vec<(SymbolId, Ty)> = (self.hir.bodies())
            .filter_map(|(_, b)| match b.owner {
                BodyOwner::Static(sym) => match self.table.get(sym) {
                    Some(ItemSig::Static(t)) => Some((sym, t.clone())),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        let mut row = bare(Kind::Held, "the statics");
        for (sym, t) in statics {
            let name = self.path_of(sym);
            row.parts.push(self.edge(&name, &t));
            let module = self.res.symbol(sym).module;
            let held = if self.table.is_thread_local(sym) {
                StaticHeld::EachThread
            } else if self.table.synchronises(&t) {
                StaticHeld::Shared
            } else if module != self.ws.root {
                StaticHeld::Library
            } else {
                StaticHeld::No
            };
            out.statics.insert(name, (held, self.table.dies_on_main_thread(&t)));
            // `std`'s own are the same in every version.
            match held {
                StaticHeld::EachThread | StaticHeld::Shared => behind.push_back(t),
                _ if module == self.res.prelude => behind.push_back(t),
                _ => self.shape_values(&mut out, t, &mut behind),
            }
        }
        out.rows.insert(STATICS.to_owned(), row);
        self.shapes_behind(&mut out, behind);
        out
    }

    /// The rows as C, with `types` objects known: what may be behind each trait or base pointed at.
    pub(crate) fn hot_shape_rows(&mut self, mut out: Shapes) -> (String, String) {
        let tables: Vec<(SymbolId, Ty)> =
            self.hot_tables.iter().map(|t| (t.of, t.concrete.clone())).collect();
        let mut done = BTreeSet::new();
        while let Some(sym) = out.objects.iter().find(|s| !done.contains(*s)).copied() {
            done.insert(sym);
            let mut row = bare(Kind::Held, &self.res.symbol(sym).name);
            let mut behind = VecDeque::new();
            let mut met = BTreeSet::new();
            for (of, t) in &tables {
                if !self.table.with_bases(*of).contains(&sym) && *of != sym {
                    continue;
                }
                let part = self.edge(&dz_check::type_name(self.res, t), t);
                if met.insert(part.ty.clone()) {
                    row.parts.push(part);
                    behind.push_back(t.clone());
                }
            }
            out.rows.insert(objects_of(sym), row);
            self.shapes_behind(&mut out, behind);
        }
        let q = c_string_text;
        let mut text = std::mem::take(&mut out.defs);
        let mut rows = Vec::new();
        for (i, (name, s)) in out.rows.iter().enumerate() {
            let parts = if s.parts.is_empty() {
                "NULL, 0".to_owned()
            } else {
                let list: Vec<String> = (s.parts.iter())
                    .map(|p| {
                        let (name, shown, ty) = (q(&p.name), q(&p.shown), q(&p.ty));
                        format!("{{\"{name}\", \"{shown}\", \"{ty}\", {}, {}}}", p.at, p.make)
                    })
                    .collect();
                let _ = write!(
                    text,
                    "static const dz_hot_part dz_hot_parts_{i}[] = {{\n    {}\n}};\n",
                    list.join(",\n    ")
                );
                format!("dz_hot_parts_{i}, {}", list.len())
            };
            rows.push(format!(
                "{{\"{}\", \"{}\", \"{}\", UINT64_C({}), {}, {}, {}, {}, {parts}, {}, {}, {}}}",
                q(name),
                q(&s.shown),
                q(&s.fixed),
                s.is,
                s.kind as u8,
                s.size,
                s.align,
                s.count,
                s.drop,
                s.items,
                s.look,
            ));
        }
        let n = rows.len();
        let _ = write!(
            text,
            "\nstatic const dz_hot_shape dz_hot_shapes[] = {{\n    {}\n}};\n",
            rows.join(",\n    ")
        );
        (text, format!("dz_hot_shapes, {n}"))
    }

    /// `name`, of type `t`, with nothing said of where it is.
    fn edge(&mut self, name: &str, t: &Ty) -> Part {
        Part {
            name: name.to_owned(),
            shown: dz_check::type_name(self.res, t),
            ty: self.mangle(t),
            at: "0".to_owned(),
            make: "NULL".to_owned(),
        }
    }

    /// The rows of `t` and of each type a `t` holds by value, or a container of `std`'s in it does; what
    /// is behind a pointer goes into `behind`.
    fn shape_values(&mut self, out: &mut Shapes, t: Ty, behind: &mut VecDeque<Ty>) {
        let mut todo = vec![t];
        while let Some(t) = todo.pop() {
            let name = self.mangle(&t);
            if matches!(t, Ty::Void) || out.rows.contains_key(&name) {
                continue;
            }
            let c = self.c_ty(&t);
            let mut row = bare(Kind::Plain, &dz_check::type_name(self.res, &t));
            (row.size, row.align) = (format!("sizeof({c})"), format!("_Alignof({c})"));
            if let Some(g) = self.drop_glue(&t) {
                row.drop = format!("dz_hot_drop__{name}");
                let _ = writeln!(out.defs, "static void {}(void* v) {{ {g}(({c}*)v); }}", row.drop);
            }
            match &t {
                Ty::Tuple(ts) => {
                    row.kind = Kind::Tuple;
                    for (i, t) in ts.iter().enumerate() {
                        let mut p = self.edge(&i.to_string(), t);
                        p.at = format!("offsetof({c}, v{i})");
                        row.parts.push(p);
                        todo.push(t.clone());
                    }
                }
                Ty::Array { len, elem } => {
                    (row.kind, row.count) = (Kind::Array, len.to_string());
                    row.parts.push(self.edge("an element", elem));
                    todo.push((**elem).clone());
                }
                Ty::Optional(inner) if !self.niche(inner) => {
                    row.kind = Kind::Optional;
                    row.count = format!("sizeof((({c}*)0)->has)");
                    let mut p = self.edge("value", inner);
                    p.at = format!("offsetof({c}, value)");
                    row.parts.push(p);
                    let has = format!("offsetof({c}, has)");
                    row.parts.push(marker("has", has));
                    todo.push((**inner).clone());
                }
                Ty::Named { sym, args } => {
                    self.shape_named(out, *sym, args, &c, &name, &mut row, &mut todo, behind);
                }
                other => {
                    let f = match other {
                        Ty::Optional(f) => &**f,
                        t => t,
                    };
                    if matches!(f, Ty::Fn { view: false, .. }) {
                        row.kind = Kind::Function;
                        (row.fixed, row.is) = (self.c_ty(f), self.hot_digest(f));
                    } else {
                        self.shape_behind(out, other, &mut row, behind);
                    }
                }
            }
            out.rows.insert(name, row);
        }
    }

    /// A struct, an enum or a union met by value.
    #[allow(clippy::too_many_arguments)]
    fn shape_named(
        &mut self,
        out: &mut Shapes,
        sym: SymbolId,
        args: &[Ty],
        c: &str,
        name: &str,
        row: &mut Shape,
        todo: &mut Vec<Ty>,
        behind: &mut VecDeque<Ty>,
    ) {
        let is = self.hot_named(sym, args, &mut Vec::new());
        row.is = fnv1a(&is);
        row.fixed = fixed(&is);
        if let Some((at, map)) = self.table.reshape_impl(sym, args) {
            if let Some(f) = self.impl_fn_name(at, &map, "reshape_items", &[]) {
                row.kind = Kind::Keeper;
                row.items = format!("dz_hot_items__{name}");
                let _ = writeln!(
                    out.defs,
                    "static void {}(void* v, size_t size, size_t align, void* how) {{ {f}(({c}*)v, size, align, how); }}",
                    row.items
                );
                if let Some(f) = self.impl_fn_name(at, &map, "look_items", &[]) {
                    row.look = format!("dz_hot_look__{name}");
                    let _ = writeln!(
                        out.defs,
                        "static void {}(void* v, size_t size, void* how) {{ {f}(({c}*)v, size, how); }}",
                        row.look
                    );
                }
                for (i, a) in args.iter().enumerate() {
                    row.parts.push(self.edge(&i.to_string(), a));
                    if i + 1 == args.len() {
                        todo.push(a.clone());
                    } else {
                        behind.push_back(a.clone());
                    }
                }
                return;
            }
        }
        match self.table.get(sym) {
            Some(ItemSig::Struct(s))
                if s.opaque
                    || s.cpp_owned
                    || self.foreign_c_name(sym).is_some()
                    || self.wrapped(sym).is_some() =>
            {
                row.kind = Kind::Held;
                let t = Ty::Named { sym, args: args.to_vec() };
                row.count = u8::from(!self.table.relocatable(&t)).to_string();
            }
            Some(ItemSig::Struct(s)) => {
                let rigid = s.packed || s.polymorphic || self.is_thin_impl(sym);
                row.kind = if rigid { Kind::Rigid } else { Kind::Struct };
                // In a `Box` it may be any type with it as a base, as a `TypeMap`'s entry is.
                if rigid && self.is_poly(sym) {
                    out.objects.insert(sym);
                    row.parts.push(objects_edge(sym));
                }
                let fields: Vec<(String, String, bool, SymbolId)> = (s.fields.iter())
                    .map(|f| {
                        let of = f.declared_in.unwrap_or(sym);
                        (f.name.to_string(), field_name(f), f.has_default, of)
                    })
                    .collect();
                let types = self.table.field_types(sym, args, &s.fields);
                let arenas = self.arena_fields(sym);
                let arena = self.owner_arena_ptr();
                for (i, ((f, cf, defaults, owner), t)) in fields.iter().zip(&types).enumerate() {
                    // The arena the compiler keeps for it is a pointer, made as it is first asked for.
                    if let (true, Some(a)) = (arenas.iter().any(|(k, _)| *k == i), &arena) {
                        let mut p = self.edge(&format!("{f}'s memory"), a);
                        p.at = format!("offsetof({c}, {})", crate::arena_slot(cf));
                        p.make = "dz_hot_no_arena".to_owned();
                        row.parts.push(p);
                        todo.push(a.clone());
                    }
                    let mut p = self.edge(f, t);
                    p.at = format!("offsetof({c}, {cf})");
                    let written = BodyOwner::FieldDefault { owner: *owner, index: i };
                    if *defaults || self.hir.find(&written).is_some() {
                        p.make = format!("dz_hot_make__{name}__{i}");
                        let value = self.field_default(sym, args, i).text();
                        let tc = self.c_ty(t);
                        let _ = writeln!(
                            out.defs,
                            "static void {}(void* v) {{ *({tc}*)v = {value}; }}",
                            p.make
                        );
                    }
                    row.parts.push(p);
                    todo.push(t.clone());
                }
            }
            Some(ItemSig::Enum { variants, values, .. }) => {
                (row.kind, row.count) = (Kind::Enum, format!("sizeof({c})"));
                let mut next = 0i128;
                for (i, v) in variants.iter().enumerate() {
                    let n = values.get(i).copied().flatten().unwrap_or(next);
                    next = n.wrapping_add(1);
                    // As its bytes are: a number below zero is one of the top ones.
                    let at = format!("(size_t)UINT64_C({})", n as u64);
                    row.parts.push(marker(&v.name, at));
                }
            }
            Some(ItemSig::Union { variants, .. }) => {
                row.kind = Kind::Union;
                for (i, v) in variants.clone().iter().enumerate() {
                    row.parts.push(marker(&v.name, i.to_string()));
                    if let Some(carried) = v.carries {
                        let t = Ty::plain(carried);
                        let mut p = self.edge("", &t);
                        p.at = format!("offsetof({c}, u.v{i})");
                        row.parts.push(p);
                        todo.push(t);
                        continue;
                    }
                    let types = self.table.payload_types(sym, args, v);
                    for (f, t) in v.fields.iter().zip(&types) {
                        let mut p = self.edge(&f.name, t);
                        p.at = format!("offsetof({c}, u.v{i}.{})", field_name(f));
                        row.parts.push(p);
                        todo.push(t.clone());
                    }
                }
            }
            _ => row.kind = Kind::Held,
        }
    }

    /// The rows of what is behind a pointer, and of all it holds.
    fn shapes_behind(&mut self, out: &mut Shapes, mut behind: VecDeque<Ty>) {
        while let Some(t) = behind.pop_front() {
            let name = self.mangle(&t);
            if matches!(t, Ty::Void) || out.rows.contains_key(&name) {
                continue;
            }
            let mut row = bare(Kind::Plain, &dz_check::type_name(self.res, &t));
            self.shape_behind(out, &t, &mut row, &mut behind);
            out.rows.insert(name, row);
        }
    }

    /// What `t` holds, by value or not, as what cannot be written anew.
    fn shape_behind(
        &mut self,
        out: &mut Shapes,
        t: &Ty,
        row: &mut Shape,
        behind: &mut VecDeque<Ty>,
    ) {
        let mut holds: Vec<(String, Ty)> = Vec::new();
        match t {
            Ty::Ptr { inner, .. }
            | Ty::OwnPtr { inner, .. }
            | Ty::Ref { inner, .. }
            | Ty::Optional(inner)
            | Ty::Fallible(inner)
            | Ty::Range(inner)
            | Ty::ConstSlice(inner) => holds.push((String::new(), (**inner).clone())),
            Ty::Array { elem, .. } | Ty::Slice { elem, .. } => {
                holds.push((String::new(), (**elem).clone()));
            }
            Ty::Tuple(ts) => {
                holds.extend(ts.iter().enumerate().map(|(i, t)| (i.to_string(), t.clone())));
            }
            Ty::Fn { params, ret, .. } => {
                holds.extend(params.iter().enumerate().map(|(i, t)| (i.to_string(), t.clone())));
                holds.push(("what it gives".to_owned(), (**ret).clone()));
            }
            Ty::Variant(sym, _, args) => {
                holds.push((String::new(), Ty::Named { sym: *sym, args: args.clone() }));
            }
            Ty::Named { sym, args } => {
                // Whatever is made of it, or has it as a base, may be there.
                let is_trait = self.res.symbol(*sym).kind == SymbolKind::Trait;
                if is_trait || self.is_poly(*sym) {
                    out.objects.insert(*sym);
                    row.parts.push(objects_edge(*sym));
                }
                if !is_trait {
                    let mut types = Vec::new();
                    let is = self.hot_named(*sym, args, &mut types);
                    row.is = fnv1a(&is);
                    holds.extend(types.into_iter().enumerate().map(|(i, t)| (i.to_string(), t)));
                }
            }
            _ => return,
        }
        row.kind = Kind::Held;
        for (name, t) in holds {
            if matches!(t, Ty::Void) {
                continue;
            }
            row.parts.push(self.edge(&name, &t));
            behind.push_back(t);
        }
    }
}

/// To the row of all that may be behind `sym`, a trait or a base.
fn objects_edge(sym: SymbolId) -> Part {
    let mut p = marker("", "0".to_owned());
    p.ty = objects_of(sym);
    p
}

fn marker(name: &str, at: String) -> Part {
    let (shown, ty, make) = (String::new(), String::new(), "NULL".to_owned());
    Part { name: name.to_owned(), shown, ty, at, make }
}

fn bare(kind: Kind, shown: &str) -> Shape {
    Shape {
        shown: shown.to_owned(),
        kind,
        fixed: String::new(),
        is: 0,
        size: "0".to_owned(),
        align: "1".to_owned(),
        count: "0".to_owned(),
        parts: Vec::new(),
        drop: "NULL".to_owned(),
        items: "NULL".to_owned(),
        look: "NULL".to_owned(),
    }
}

/// The lines of what `hot_named` says of a type that are not of a field or a variant.
fn fixed(is: &str) -> String {
    let marks = ["#[packed]", "a table of its methods", "its hash or order\t"];
    is.lines().filter(|l| marks.iter().any(|m| l.starts_with(m))).collect::<Vec<_>>().join(" ")
}
