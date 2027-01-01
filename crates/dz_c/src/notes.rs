//! What a build of `dz dev` keeps of a trait's table or a function used as a value, so that the
//! next one can tell the runtime of it without lowering the module that asked for it (T-1596).
//!
//! A library whose code can be swapped says what each of its tables and functions is (`hot.rs`), in
//! terms of types, and a [`Ty`] names a struct by a number that another build gives another. A
//! note is the type as text, each struct by its path. It is a piece's companion: kept, and dropped,
//! with the table of its name ([`crate::Pieces::hot`]).
//!
//! A type a note cannot say, or a path that is nothing now, has no answer, and the whole program is
//! lowered.

use std::collections::HashMap;
use std::sync::Arc;

use dz_hir::ty::{BuiltinTy, FloatTy, FnKills, IntTy, Ty};
use dz_resolve::{SymbolId, SymbolKind};

use crate::hot::HotTable;
use crate::Gen;

/// The types that have no parts, by the word each is noted by.
const PLAIN: &[(&str, Ty)] = &[
    ("void", Ty::Void),
    ("bool", Ty::Bool),
    ("char", Ty::Char),
    ("str", Ty::Str),
    ("const-str", Ty::ConstStr),
    ("cstr", Ty::CStr),
    ("const-cstr", Ty::ConstCStr),
    ("raw-cstr", Ty::RawCStr),
    ("location", Ty::Builtin(BuiltinTy::SourceLocation)),
    ("i8", Ty::Int(IntTy::I8)),
    ("i16", Ty::Int(IntTy::I16)),
    ("i32", Ty::Int(IntTy::I32)),
    ("i64", Ty::Int(IntTy::I64)),
    ("u8", Ty::Int(IntTy::U8)),
    ("u16", Ty::Int(IntTy::U16)),
    ("u32", Ty::Int(IntTy::U32)),
    ("u64", Ty::Int(IntTy::U64)),
    ("isize", Ty::Int(IntTy::Isize)),
    ("usize", Ty::Int(IntTy::Usize)),
    ("f32", Ty::Float(FloatTy::F32)),
    ("f64", Ty::Float(FloatTy::F64)),
];

/// What is noted of a type no note can say: reading it gives nothing.
const UNSAID: &str = "unsaid";

/// Every type a value can be of, by its path, but one two of them share.
pub(crate) struct Paths(HashMap<String, Option<SymbolId>>);

impl Gen<'_> {
    fn paths(&self) -> Paths {
        let mut of: HashMap<String, Option<SymbolId>> = HashMap::new();
        for (i, s) in self.res.symbols.iter().enumerate() {
            if is_type(s.kind) {
                let sym = SymbolId(i as u32);
                of.entry(self.path_of(sym)).and_modify(|s| *s = None).or_insert(Some(sym));
            }
        }
        Paths(of)
    }

    /// `f`, a function used as a value of the type `ty`.
    pub(crate) fn note_of_fn(&self, f: &str, ty: &Ty) -> String {
        format!("fn\t{f}\t{}", self.said(ty))
    }

    pub(crate) fn note_of_table(&self, t: &HotTable) -> String {
        let of = self.path_of(t.of);
        format!("table\t{of}\t{}", self.said(&t.concrete))
    }

    fn said(&self, t: &Ty) -> String {
        let mut words = Vec::new();
        match self.say(t, false, &mut words) {
            Some(()) => words.join("\t"),
            None => UNSAID.to_owned(),
        }
    }

    /// `shown` is whether the user is shown this part of it, as the type arguments of a struct are in what
    /// its fields hold: a function type is shown with its clauses, which a note does not say. Everywhere else
    /// they say nothing of what the type is, nor does `unsafe` or `#[main_thread]`.
    fn say(&self, t: &Ty, shown: bool, out: &mut Vec<String>) -> Option<()> {
        if let Some((word, _)) = PLAIN.iter().find(|(_, p)| p == t) {
            out.push((*word).to_owned());
            return Some(());
        }
        let writes = |m: &bool, word: &str| format!("{word}{}", if *m { " mut" } else { "" });
        match t {
            Ty::Ptr { mutable, inner } => {
                out.push(writes(mutable, "ptr"));
                self.say(inner, shown, out)
            }
            Ty::OwnPtr { mutable, inner } => {
                out.push(writes(mutable, "own"));
                self.say(inner, shown, out)
            }
            Ty::Ref { mutable, inner } => {
                out.push(writes(mutable, "ref"));
                self.say(inner, shown, out)
            }
            Ty::Slice { mutable, elem } => {
                out.push(writes(mutable, "slice"));
                self.say(elem, shown, out)
            }
            Ty::Optional(inner) => {
                out.push("optional".to_owned());
                self.say(inner, shown, out)
            }
            Ty::Fallible(inner) => {
                out.push("fallible".to_owned());
                self.say(inner, shown, out)
            }
            Ty::Range(inner) => {
                out.push("range".to_owned());
                self.say(inner, shown, out)
            }
            Ty::ConstSlice(inner) => {
                out.push("const-slice".to_owned());
                self.say(inner, shown, out)
            }
            Ty::Array { len, elem } => {
                out.push(format!("array {len}"));
                self.say(elem, shown, out)
            }
            Ty::Tuple(ts) => {
                out.push(format!("tuple {}", ts.len()));
                ts.iter().try_for_each(|t| self.say(t, shown, out))
            }
            Ty::Fn { params, ret, kills, main_thread, is_unsafe, view } => {
                let plain = !main_thread.0 && !is_unsafe.0 && says_nothing(kills);
                if shown && !plain {
                    return None;
                }
                out.push(format!("{} {}", if *view { "view-fn" } else { "fn" }, params.len()));
                params.iter().try_for_each(|t| self.say(t, shown, out))?;
                self.say(ret, shown, out)
            }
            Ty::Named { sym, args } => {
                out.push(format!("named {}", args.len()));
                out.push(self.path_of(*sym));
                args.iter().try_for_each(|t| self.say(t, true, out))
            }
            Ty::Variant(sym, i, args) => {
                out.push(format!("variant {i} {}", args.len()));
                out.push(self.path_of(*sym));
                args.iter().try_for_each(|t| self.say(t, true, out))
            }
            _ => None,
        }
    }

    /// The C type of a table of `of`'s methods for a `concrete`, defined if nothing lowered now
    /// has done it.
    fn layout_of(&mut self, of: SymbolId, concrete: &Ty) -> Option<String> {
        if self.res.symbol(of).kind == SymbolKind::Trait {
            self.dyn_type(of);
            return Some(self.table_of_trait(of));
        }
        match concrete {
            Ty::Named { sym, args } => Some(self.poly_table_type(*sym, args)),
            _ => None,
        }
    }

    /// Adds what `kept` notes to what this lowering found: whether it could read them all.
    pub(crate) fn read_notes(&mut self, kept: &std::collections::BTreeMap<String, String>) -> bool {
        let known: std::collections::HashSet<String> = (self.hot_fns.iter())
            .map(|(f, _)| crate::hot::slot_of(f))
            .chain(self.hot_tables.iter().map(|t| t.name.clone()))
            .collect();
        let paths = self.paths();
        for (name, note) in kept.iter().filter(|(n, _)| !known.contains(*n)) {
            let mut words = note.split('\t');
            let read = (|| {
                match words.next()? {
                    "fn" => {
                        let f = words.next()?.to_owned();
                        let ty = read(&mut words, &paths)?;
                        self.hot_fns.push((f, ty));
                    }
                    "table" => {
                        let of = paths.0.get(words.next()?).copied()??;
                        let concrete = read(&mut words, &paths)?;
                        let layout = self.layout_of(of, &concrete)?;
                        self.hot_tables.push(HotTable { name: name.clone(), layout, of, concrete });
                    }
                    _ => return None,
                }
                words.next().is_none().then_some(())
            })();
            if read.is_none() {
                return false;
            }
        }
        true
    }
}

fn says_nothing(kills: &FnKills) -> bool {
    let FnKills::Known { results, paths, sends, homes, lends, .. } = kills else { return false };
    results.is_empty()
        && paths.is_empty()
        && sends.is_empty()
        && homes.is_empty()
        && lends.is_empty()
}

fn is_type(kind: SymbolKind) -> bool {
    matches!(kind, SymbolKind::Struct | SymbolKind::Enum | SymbolKind::Union | SymbolKind::Trait)
}

fn read<'t>(words: &mut impl Iterator<Item = &'t str>, paths: &Paths) -> Option<Ty> {
    let word = words.next()?;
    if let Some((_, t)) = PLAIN.iter().find(|(w, _)| *w == word) {
        return Some(t.clone());
    }
    let mut parts = word.split(' ');
    let kind = parts.next()?;
    let rest: Vec<&str> = parts.collect();
    let mutable = rest.first() == Some(&"mut");
    let count = |i: usize| rest.get(i).and_then(|n| n.parse::<usize>().ok());
    Some(match kind {
        "ptr" => Ty::Ptr { mutable, inner: Arc::new(read(words, paths)?) },
        "own" => Ty::OwnPtr { mutable, inner: Arc::new(read(words, paths)?) },
        "ref" => Ty::Ref { mutable, inner: Arc::new(read(words, paths)?) },
        "slice" => Ty::Slice { mutable, elem: Arc::new(read(words, paths)?) },
        "optional" => Ty::Optional(Arc::new(read(words, paths)?)),
        "fallible" => Ty::Fallible(Arc::new(read(words, paths)?)),
        "range" => Ty::Range(Arc::new(read(words, paths)?)),
        "const-slice" => Ty::ConstSlice(Arc::new(read(words, paths)?)),
        "array" => {
            Ty::Array { len: rest.first()?.parse().ok()?, elem: Arc::new(read(words, paths)?) }
        }
        "tuple" => Ty::Tuple(list(count(0)?, words, paths)?),
        "fn" | "view-fn" => Ty::Fn {
            params: list(count(0)?, words, paths)?,
            ret: Arc::new(read(words, paths)?),
            kills: FnKills::none(),
            main_thread: Default::default(),
            is_unsafe: Default::default(),
            view: kind == "view-fn",
        },
        "named" => {
            let sym = paths.0.get(words.next()?).copied()??;
            Ty::Named { sym, args: list(count(0)?, words, paths)? }
        }
        "variant" => {
            let sym = paths.0.get(words.next()?).copied()??;
            Ty::Variant(sym, count(0)?, list(count(1)?, words, paths)?)
        }
        _ => return None,
    })
}

fn list<'t>(n: usize, words: &mut impl Iterator<Item = &'t str>, paths: &Paths) -> Option<Vec<Ty>> {
    (0..n).map(|_| read(words, paths)).collect()
}
