//! What lowering makes, by name, and the files put together from it (T-0348, T-0349).
//!
//! Lowering a program gives named **pieces**: each function (a module's own, an instance, or
//! one copied into each file that calls it), each helper made per type, each trait table, the
//! types, the string literals and the source locations. A module's files, and the glue, are
//! then put together from pieces alone, so a build that lowers only some modules can take the
//! others' pieces from what an earlier build recorded and put together the same files.
//!
//! **The store** is every piece of the last build, by name (`dz`'s `reuse::Records::store`).
//! What a build keeps of it is what the modules it does not lower reach from their own
//! functions, closed over the identifiers their texts name (`Pieces::kept`); with what this
//! build lowered and what the program makes each build (its statics, `main`), that is every
//! piece a whole build makes.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write;

use dz_project::{ModuleId, Workspace};

use crate::fast::{FastMap, FastSet};
use crate::idents;
use crate::types::{section, written_with, TypeDef, TypeDeps};

/// A function: its module's own, or an instance made from a generic (or a constant's value,
/// a field's default, a default argument's), with how files copy it.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct FnPiece {
    /// The module it was lowered for, as a file name's stem.
    pub module: String,
    pub instance: bool,
    pub proto: String,
    pub def: String,
    /// Copied `static inline` into each file that names it: 1, or 2 forced inline.
    pub inline: u8,
    /// Every word its prototype and definition hold, each once, sorted, separated by spaces:
    /// found when it is lowered and kept with it in the store, so that a build which keeps it
    /// never scans its text again (T-0403).
    pub words: String,
}

impl FnPiece {
    /// Lowering makes its own, with the words found on several threads (`crate::lower`).
    #[cfg(test)]
    pub fn new(module: String, instance: bool, proto: String, def: String, inline: u8) -> Self {
        let words = words_of(&proto, &def);
        FnPiece { module, instance, proto, def, inline, words }
    }

    pub fn words(&self) -> impl Iterator<Item = &str> {
        self.words.split(' ').filter(|w| !w.is_empty())
    }
}

/// A helper made per type (a drop, a copy, a default, a trait table's entry), as lowering
/// wrote it, `static`: copied into each file that names it, or the glue's alone, when it
/// keeps a `static` of its own.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Helper {
    pub proto: String,
    pub def: String,
    pub copied: bool,
    /// Every word its prototype and definition hold, each once, sorted, as [`FnPiece::words`]: found when
    /// it is made and kept in the store, so a build that keeps it scans it no more (T-0424).
    pub words: String,
}

impl Helper {
    pub fn new(proto: String, def: String, copied: bool) -> Self {
        let words = words_of(&proto, &def);
        Helper { proto, def, copied, words }
    }
}

/// The words of a prototype and a definition that can name a piece, each once, sorted,
/// separated by spaces. Not a number: a constant edited leaves what a body names as it was,
/// and so its files' structure (T-0424, `layout`).
pub(crate) fn words_of(proto: &str, def: &str) -> String {
    // Each once, then sorted: a body repeats its words many times over.
    let mut found: Vec<&str> = crate::layout::names(proto)
        .chain(crate::layout::names(def))
        .collect::<FastSet<&str>>()
        .into_iter()
        .collect();
    found.sort_unstable();
    found.join(" ")
}

/// Everything files are put together from, by C name.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Pieces {
    pub fns: BTreeMap<String, FnPiece>,
    pub helpers: BTreeMap<String, Helper>,
    /// Each trait table's definition, without `static`.
    pub tables: BTreeMap<String, String>,
    /// The runtime's natives, by their C name, and their prototypes.
    pub natives: BTreeMap<String, String>,
    pub types: BTreeMap<String, TypeDef>,
    pub strings: BTreeMap<String, String>,
    pub locations: BTreeMap<String, String>,
    /// In a build whose code can be swapped, what each table and each function's slot of `tables`
    /// is, for the library to tell the runtime (`notes.rs`): kept with its table.
    pub hot: BTreeMap<String, String>,
}

/// What the program itself makes at each build, around the pieces: its statics, the type
/// table, and its entry.
pub struct Program {
    pub entry: Option<String>,
    /// The statics' globals, in the glue.
    pub globals: String,
    /// Their declarations, in each file that names them.
    pub externs: Vec<String>,
    pub type_table: String,
    /// The glue's end: the statics built and dropped, and `main`.
    pub tail: String,
    /// `--profile`: every type's drop is timed, and so is the glue's alone (`Gen::time_drop`).
    pub profiled: bool,
}

impl Pieces {
    /// Adds what `other` has that this has not.
    pub fn merge(&mut self, other: Pieces) {
        fn add<V>(into: &mut BTreeMap<String, V>, from: BTreeMap<String, V>) {
            for (k, v) in from {
                into.entry(k).or_insert(v);
            }
        }
        add(&mut self.fns, other.fns);
        add(&mut self.helpers, other.helpers);
        add(&mut self.tables, other.tables);
        add(&mut self.natives, other.natives);
        add(&mut self.types, other.types);
        add(&mut self.strings, other.strings);
        add(&mut self.locations, other.locations);
        add(&mut self.hot, other.hot);
    }

    /// The names of the pieces `roots` reach: themselves, and every piece any of their texts
    /// names, but the functions `skip` leaves out, and what only they name.
    fn reach<'a>(
        &'a self,
        roots: impl IntoIterator<Item = &'a str>,
        skip: &dyn Fn(&FnPiece) -> bool,
    ) -> FastSet<&'a str> {
        Reach::of(self).walk(roots, skip)
    }

    /// The names of the pieces the files of `program` need: those every module's own functions
    /// reach, and the trait tables and the program's own texts.
    fn reached_by<'a>(&'a self, program: &Program) -> FastSet<&'a str> {
        let reach = Reach::of(self);
        let texts = [&program.globals, &program.type_table, &program.tail];
        let named = texts.into_iter().flat_map(|t| idents(t)).filter_map(|w| reach.named(w));
        let own = self.fns.iter().filter(|(_, f)| !f.instance).map(|(n, _)| n.as_str());
        let tables = self.tables.keys().map(String::as_str);
        let roots: Vec<&str> = own.chain(tables).chain(named).collect();
        reach.walk(roots, &|_| false)
    }

    /// The pieces `roots` reach, as [`Pieces::reach`] finds them.
    pub fn closure<'a>(
        &'a self,
        roots: impl IntoIterator<Item = &'a str>,
        skip: &dyn Fn(&FnPiece) -> bool,
    ) -> Pieces {
        let names = self.reach(roots, skip);
        self.clone().only(&names)
    }

    /// These pieces, but those `names` does not hold.
    fn only(self, names: &FastSet<&str>) -> Pieces {
        fn keep<V>(map: BTreeMap<String, V>, names: &FastSet<&str>) -> BTreeMap<String, V> {
            map.into_iter().filter(|(k, _)| names.contains(k.as_str())).collect()
        }
        Pieces {
            fns: keep(self.fns, names),
            helpers: keep(self.helpers, names),
            tables: keep(self.tables, names),
            natives: keep(self.natives, names),
            types: keep(self.types, names),
            strings: keep(self.strings, names),
            locations: keep(self.locations, names),
            hot: keep(self.hot, names),
        }
    }

    /// What an earlier build's pieces hold of the modules not lowered now: the pieces their
    /// own functions reach, but a lowered module's own functions, which are lowered again, and
    /// what only those name. Not a function copied into its callers: a kept module above one
    /// whose copied functions changed is lowered too (`Emitted::facts`).
    pub fn kept(mut self, lowered: &HashSet<&str>) -> Pieces {
        // Whether each piece, in each map's order, is kept: found while `reach` borrows the
        // names, then applied in place, so neither the names nor the maps are copied (T-0424).
        let flags = {
            let names = self.kept_names(lowered);
            let of = |keys: &mut dyn Iterator<Item = &String>| -> Vec<bool> {
                keys.map(|k| names.contains(k.as_str())).collect()
            };
            [
                of(&mut self.fns.keys()),
                of(&mut self.helpers.keys()),
                of(&mut self.tables.keys()),
                of(&mut self.natives.keys()),
                of(&mut self.types.keys()),
                of(&mut self.strings.keys()),
                of(&mut self.locations.keys()),
            ]
        };
        fn apply<V>(map: &mut BTreeMap<String, V>, flags: &[bool]) {
            let mut at = flags.iter();
            map.retain(|_, _| *at.next().unwrap_or(&false));
        }
        let [fns, helpers, tables, natives, types, strings, locations] = &flags;
        apply(&mut self.fns, fns);
        apply(&mut self.helpers, helpers);
        apply(&mut self.tables, tables);
        apply(&mut self.natives, natives);
        apply(&mut self.types, types);
        apply(&mut self.strings, strings);
        apply(&mut self.locations, locations);
        let tables = &self.tables;
        self.hot.retain(|n, _| tables.contains_key(n));
        self
    }

    fn kept_names(&self, lowered: &HashSet<&str>) -> FastSet<&str> {
        let roots = self
            .fns
            .iter()
            .filter(|(_, f)| !f.instance && !lowered.contains(f.module.as_str()))
            .map(|(n, _)| n.as_str());
        let skip =
            |f: &FnPiece| !f.instance && f.inline == 0 && lowered.contains(f.module.as_str());
        self.reach(roots, &skip)
    }

    /// What [`Pieces::kept`] keeps of [`Pieces::hot`]: what the modules not lowered now have the
    /// runtime told of, which lowering the others has to know.
    pub fn kept_hot(&self, lowered: &HashSet<&str>) -> BTreeMap<String, String> {
        if self.hot.is_empty() {
            return BTreeMap::new();
        }
        let names = self.kept_names(lowered);
        let kept = self.hot.iter().filter(|(n, _)| names.contains(n.as_str()));
        kept.map(|(n, t)| (n.clone(), t.clone())).collect()
    }

    /// For each of `stems`, the other modules, as their files' stems, whose instances that
    /// module's own functions reach, through other instances and every other kind of piece
    /// but another module's own functions (T-0650). An instance is its generic's module's
    /// piece, but [`Pieces::kept`] keeps it for the modules that reach it, as it was written
    /// for them: where the generic's lines are reaches their C, and only theirs, so a line
    /// that moves in that module makes these modules lowered again, not every module above it.
    ///
    /// A walk stops at any module's own function, whose module's roots it is, so what a piece
    /// reaches is the same whichever module's walk comes to it: it is worked out once for
    /// each piece the modules reach, a strongly connected component at a time, as instances
    /// may call each other in a ring.
    pub fn cites<'p>(&'p self, stems: &[&str]) -> Vec<Vec<String>> {
        let reach = Reach { calls: true, ..Reach::of(self) };
        let own = |n: &str| matches!(reach.known.get(n), Some((Some(f), _)) if !f.instance);
        // The modules that have instances, each as a bit.
        let mut modules: Vec<&str> = Vec::new();
        let mut bit: FastMap<&str, usize> = FastMap::default();
        for f in self.fns.values().filter(|f| f.instance) {
            bit.entry(f.module.as_str()).or_insert_with(|| {
                modules.push(f.module.as_str());
                modules.len() - 1
            });
        }
        let width = modules.len().div_ceil(64);
        // The pieces a piece names that a walk goes on to.
        let next = |n: &'p str| -> Vec<&'p str> {
            let Some(&(f, other)) = reach.known.get(n) else { return Vec::new() };
            let mut out: Vec<&'p str> = Vec::new();
            if let Some(f) = f {
                out.extend(f.words().filter_map(|w| reach.named(w)));
            }
            if other {
                out.extend(reach.other_words(n).iter().copied());
            }
            out.retain(|w| !own(w));
            out
        };
        let mut sccs = Sccs::default();
        let mut out = Vec::with_capacity(stems.len());
        for &stem in stems {
            let mut set = vec![0u64; width];
            for root in (self.fns.iter()).filter(|(_, f)| !f.instance && f.module == stem) {
                for w in next(root.0) {
                    let c = sccs.visit(
                        w,
                        &next,
                        &|n| self.fns.get(n).filter(|f| f.instance).map(|f| bit[f.module.as_str()]),
                        width,
                    );
                    for (a, b) in set.iter_mut().zip(&sccs.sets[c]) {
                        *a |= *b;
                    }
                }
            }
            let mut of: Vec<String> = (0..modules.len())
                .filter(|&i| set[i / 64] & (1 << (i % 64)) != 0 && modules[i] != stem)
                .map(|i| modules[i].to_owned())
                .collect();
            of.sort_unstable();
            out.push(of);
        }
        out
    }

    /// The name of every piece, whatever its kind.
    pub(crate) fn names(&self) -> FastSet<&str> {
        (self.fns.keys())
            .chain(self.helpers.keys())
            .chain(self.tables.keys())
            .chain(self.natives.keys())
            .chain(self.types.keys())
            .chain(self.strings.keys())
            .chain(self.locations.keys())
            .map(String::as_str)
            .collect()
    }

    /// These pieces but those of `other`'s kinds and names.
    pub(crate) fn without(mut self, other: &Pieces) -> Pieces {
        fn drop<V, W>(map: &mut BTreeMap<String, V>, other: &BTreeMap<String, W>) {
            map.retain(|k, _| !other.contains_key(k));
        }
        drop(&mut self.fns, &other.fns);
        drop(&mut self.helpers, &other.helpers);
        drop(&mut self.tables, &other.tables);
        drop(&mut self.natives, &other.natives);
        drop(&mut self.types, &other.types);
        drop(&mut self.strings, &other.strings);
        drop(&mut self.locations, &other.locations);
        drop(&mut self.hot, &other.hot);
        self
    }

    /// `newer`'s pieces put in this, each replacing one of the same name: what `newer.merge(self)`
    /// makes, inserting only `newer`'s few rather than every one of this store's (T-0424).
    pub fn overlaid(mut self, newer: Pieces) -> Pieces {
        fn put<V>(into: &mut BTreeMap<String, V>, from: BTreeMap<String, V>) {
            into.extend(from);
        }
        put(&mut self.fns, newer.fns);
        put(&mut self.helpers, newer.helpers);
        put(&mut self.tables, newer.tables);
        put(&mut self.natives, newer.natives);
        put(&mut self.types, newer.types);
        put(&mut self.strings, newer.strings);
        put(&mut self.locations, newer.locations);
        put(&mut self.hot, newer.hot);
        self
    }

    /// As text, for the store: each piece a line of its kind, name and field count,
    /// then each field as its length in bytes on a line and its text.
    pub fn to_text(&self) -> String {
        fn field(out: &mut String, s: &str) {
            let _ = write!(out, "{}\n{s}\n", s.len());
        }
        let mut out = String::new();
        let piece = |out: &mut String, kind: &str, name: &str, fields: &[&str]| {
            let _ = writeln!(out, "{kind} {name} {}", fields.len());
            for f in fields {
                field(out, f);
            }
        };
        for (n, f) in &self.fns {
            let flags = format!("{}{}", u8::from(f.instance), f.inline);
            piece(&mut out, "fn", n, &[&f.module, &flags, &f.proto, &f.def, &f.words]);
        }
        for (n, h) in &self.helpers {
            let copied = if h.copied { "1" } else { "0" };
            piece(&mut out, "helper", n, &[copied, &h.proto, &h.def, &h.words]);
        }
        for (n, t) in &self.tables {
            piece(&mut out, "table", n, &[t]);
        }
        for (n, p) in &self.natives {
            piece(&mut out, "native", n, &[p]);
        }
        for (n, t) in &self.types {
            let flags = format!(
                "{}{}{}",
                u8::from(t.forward.is_some()),
                u8::from(t.late),
                u8::from(t.declares_only)
            );
            let holds = t.holds.join(" ");
            let forward = t.forward.as_deref().unwrap_or("");
            piece(&mut out, "type", n, &[&flags, forward, &t.def, &holds]);
        }
        for (n, s) in &self.strings {
            piece(&mut out, "string", n, &[s]);
        }
        for (n, l) in &self.locations {
            piece(&mut out, "location", n, &[l]);
        }
        for (n, h) in &self.hot {
            piece(&mut out, "hot", n, &[h]);
        }
        out
    }

    /// What [`Pieces::to_text`] wrote; `None` for anything else. Each field is read as a slice
    /// of `text` and copied once, into the piece that keeps it: the store is tens of megabytes
    /// at a hundred modules, read on every edit (T-0424).
    pub fn from_text(text: &str) -> Option<Pieces> {
        let mut out = Pieces::default();
        let mut rest = text;
        fn line<'t>(rest: &mut &'t str) -> Option<&'t str> {
            let (l, r) = rest.split_once('\n')?;
            *rest = r;
            Some(l)
        }
        let mut fields: Vec<&str> = Vec::with_capacity(5);
        while !rest.is_empty() {
            let head = line(&mut rest)?;
            let mut parts = head.split(' ');
            let (kind, name, count) = (parts.next()?, parts.next()?, parts.next()?);
            let count: usize = count.parse().ok()?;
            fields.clear();
            for _ in 0..count {
                let len: usize = line(&mut rest)?.parse().ok()?;
                fields.push(rest.get(..len)?);
                rest = rest.get(len..)?.strip_prefix('\n')?;
            }
            let name = name.to_owned();
            let flag = |s: &str, i: usize| s.as_bytes().get(i).map(|b| *b == b'1');
            match (kind, fields.as_slice()) {
                ("fn", [module, flags, proto, def, words]) => {
                    let inline = flags.as_bytes().get(1).map(|b| b.wrapping_sub(b'0'))?;
                    let instance = flag(flags, 0)?;
                    out.fns.insert(
                        name,
                        FnPiece {
                            module: (*module).to_owned(),
                            instance,
                            proto: (*proto).to_owned(),
                            def: (*def).to_owned(),
                            inline,
                            words: (*words).to_owned(),
                        },
                    );
                }
                ("helper", [copied, proto, def, words]) => {
                    let copied = *copied == "1";
                    let (proto, def, words) =
                        ((*proto).to_owned(), (*def).to_owned(), (*words).to_owned());
                    out.helpers.insert(name, Helper { proto, def, copied, words });
                }
                ("table", [t]) => {
                    out.tables.insert(name, (*t).to_owned());
                }
                ("native", [p]) => {
                    out.natives.insert(name, (*p).to_owned());
                }
                ("type", [flags, forward, def, holds]) => {
                    let def = TypeDef {
                        forward: flag(flags, 0)?.then(|| (*forward).to_owned()),
                        def: (*def).to_owned(),
                        holds: holds.split_whitespace().map(str::to_owned).collect(),
                        late: flag(flags, 1)?,
                        declares_only: flag(flags, 2)?,
                    };
                    out.types.insert(name, def);
                }
                ("string", [s]) => {
                    out.strings.insert(name, (*s).to_owned());
                }
                ("location", [l]) => {
                    out.locations.insert(name, (*l).to_owned());
                }
                ("hot", [h]) => {
                    out.hot.insert(name, (*h).to_owned());
                }
                _ => return None,
            }
        }
        Some(out)
    }
}

/// [`Pieces::cites`]'s walk: Tarjan's strongly connected components over the pieces, each
/// found the first time a walk comes to it, with the set of modules, as bits, whose
/// instances it reaches. A component is finished before any that reaches it.
#[derive(Default)]
struct Sccs<'a> {
    /// Each piece visited, by name: its number.
    number: FastMap<&'a str, usize>,
    /// Each piece's name, by number.
    name: Vec<&'a str>,
    low: Vec<usize>,
    on_stack: Vec<bool>,
    stack: Vec<usize>,
    /// Each piece's component, once it is finished.
    component: Vec<Option<usize>>,
    next: Vec<Vec<&'a str>>,
    /// Each component's set.
    sets: Vec<Vec<u64>>,
}

impl<'a> Sccs<'a> {
    /// Piece `n` visited: numbered, on the stack, with what it names.
    fn enter(&mut self, n: &'a str, next: &dyn Fn(&'a str) -> Vec<&'a str>) -> usize {
        let i = self.name.len();
        self.number.insert(n, i);
        self.name.push(n);
        self.low.push(i);
        self.on_stack.push(true);
        self.stack.push(i);
        self.component.push(None);
        self.next.push(next(n));
        i
    }

    /// The component of `start`, finished: visited now if it was not before.
    fn visit(
        &mut self,
        start: &'a str,
        next: &dyn Fn(&'a str) -> Vec<&'a str>,
        bit: &dyn Fn(&'a str) -> Option<usize>,
        width: usize,
    ) -> usize {
        if let Some(c) = self.number.get(start).and_then(|&n| self.component[n]) {
            return c;
        }
        // Each frame: a piece, and how many of the pieces it names have been gone to.
        let mut frames: Vec<(usize, usize)> = vec![(self.enter(start, next), 0)];
        while let Some(&mut (v, ref mut k)) = frames.last_mut() {
            if let Some(&w) = self.next[v].get(*k) {
                *k += 1;
                match self.number.get(w) {
                    None => frames.push((self.enter(w, next), 0)),
                    Some(&wi) if self.on_stack[wi] => self.low[v] = self.low[v].min(wi),
                    Some(_) => {}
                }
                continue;
            }
            frames.pop();
            if let Some(&(parent, _)) = frames.last() {
                self.low[parent] = self.low[parent].min(self.low[v]);
            }
            if self.low[v] != v {
                continue;
            }
            // `v` is the root of a component: its pieces are on the stack above it.
            let c = self.sets.len();
            let mut members = Vec::new();
            while let Some(x) = self.stack.pop() {
                self.on_stack[x] = false;
                self.component[x] = Some(c);
                members.push(x);
                if x == v {
                    break;
                }
            }
            let mut set = vec![0u64; width];
            for &x in &members {
                if let Some(b) = bit(self.name[x]) {
                    set[b / 64] |= 1 << (b % 64);
                }
                for w in &self.next[x] {
                    if let Some(d) = self.number.get(w).and_then(|&wi| self.component[wi]) {
                        if d != c {
                            for (a, b) in set.iter_mut().zip(&self.sets[d]) {
                                *a |= *b;
                            }
                        }
                    }
                }
            }
            self.sets.push(set);
        }
        self.component[self.number[start]].expect("a finished walk")
    }
}

/// What [`Pieces::reach`] walks, found once for any number of walks: every name, with its
/// function if it is one and whether another kind of piece has it, and each other piece's
/// words, found the first time a walk comes to it.
struct Reach<'a> {
    pieces: &'a Pieces,
    known: FastMap<&'a str, (Option<&'a FnPiece>, bool)>,
    words: std::cell::RefCell<FastMap<&'a str, std::rc::Rc<Vec<&'a str>>>>,
    /// Only the texts that can name a function are read: a helper's, a table's, a native's.
    /// A type's definition names types, and a location its file's literal.
    calls: bool,
}

impl<'a> Reach<'a> {
    fn of(pieces: &'a Pieces) -> Reach<'a> {
        // Every name once, in one set: a store holds megabytes of text, and each identifier in
        // it is looked up.
        let mut known: FastMap<&str, (Option<&FnPiece>, bool)> = FastMap::default();
        for (n, f) in &pieces.fns {
            known.insert(n, (Some(f), false));
        }
        for n in (pieces.helpers.keys())
            .chain(pieces.tables.keys())
            .chain(pieces.natives.keys())
            .chain(pieces.types.keys())
            .chain(pieces.strings.keys())
            .chain(pieces.locations.keys())
        {
            known.entry(n).or_insert((None, true)).1 = true;
        }
        Reach { pieces, known, words: Default::default(), calls: false }
    }

    /// The piece a word of a text is of, by its own name.
    fn named(&self, word: &str) -> Option<&'a str> {
        self.known.get_key_value(written_with(word)).map(|(k, _)| *k)
    }

    /// The names the pieces other than functions called `n` hold that are pieces' names.
    fn other_words(&self, n: &'a str) -> std::rc::Rc<Vec<&'a str>> {
        if let Some(w) = self.words.borrow().get(n) {
            return w.clone();
        }
        let p = self.pieces;
        let mut texts: Vec<&'a str> = Vec::new();
        if let Some(h) = p.helpers.get(n) {
            texts.extend([h.proto.as_str(), h.def.as_str()]);
        }
        texts.extend(p.tables.get(n).map(String::as_str));
        texts.extend(p.natives.get(n).map(String::as_str));
        if !self.calls {
            if let Some(t) = p.types.get(n) {
                texts.push(&t.def);
                texts.extend(t.forward.as_deref());
            }
            texts.extend(p.locations.get(n).map(String::as_str));
        }
        let words: Vec<&'a str> =
            texts.iter().flat_map(|t| idents(t)).filter_map(|w| self.named(w)).collect();
        let words = std::rc::Rc::new(words);
        self.words.borrow_mut().insert(n, words.clone());
        words
    }

    /// The names of the pieces `roots` reach: themselves, and every piece any of their texts
    /// names, but the functions `skip` leaves out, and what only they name.
    fn walk(
        &self,
        roots: impl IntoIterator<Item = &'a str>,
        skip: &dyn Fn(&FnPiece) -> bool,
    ) -> FastSet<&'a str> {
        let mut seen: FastSet<&str> = FastSet::default();
        let mut todo: Vec<&str> = roots.into_iter().collect();
        while let Some(n) = todo.pop() {
            if seen.contains(n) {
                continue;
            }
            let Some(&(f, other)) = self.known.get(n) else {
                seen.insert(n);
                continue;
            };
            if let Some(f) = f {
                if skip(f) {
                    continue;
                }
                // Its words, found when it was lowered: most of the store's text is functions.
                todo.extend(f.words().filter_map(|w| self.named(w)));
            }
            seen.insert(n);
            if other {
                todo.extend(self.other_words(n).iter().filter(|w| !seen.contains(*w)));
            }
        }
        seen
    }
}

/// A text of a piece's own in a file, which an edit inside a body changes while the file's
/// structure stays as it was (T-0424): a function's definition, in its module's file or the
/// instance file that owns it; a copy of an `#[inline]` function or a helper; a literal's
/// line; a location's line. Each is whole lines, so a file's `#line` renames rename it as
/// they would alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Text {
    Def,
    Copy,
    String,
    Location,
}

/// Where [`assemble`] put each piece it was asked to track: its name, which of its texts, and
/// the index of the file in the list it gave back.
pub type Places<'p> = Vec<(&'p str, Text, usize)>;

/// A copied helper as each file that names it holds it: its declaration, and its definition.
pub(crate) fn helper_copy(h: &Helper) -> (String, String) {
    let (line, head, rest) = helper_parts(h);
    // A cold path is kept out of line on purpose, and gcc warns at `inline` with `noinline`
    // on the same function.
    let inline = if head.starts_with("DZ_COLD ") { "" } else { "inline " };
    let proto = format!("static {inline}{};", head.trim_end_matches(" {"));
    (proto, format!("{line}static {inline}{head}\n{rest}"))
}

/// A helper that keeps a `static` of its own, as the glue holds it.
fn helper_in_glue(h: &Helper) -> String {
    let (line, head, rest) = helper_parts(h);
    format!("{line}{head}\n{rest}\n")
}

/// A helper's definition as its `#line`, its head and the rest.
fn helper_parts(h: &Helper) -> (&str, &str, &str) {
    // A `#line` before the head, naming the declaration the helper is for (T-0410), stays in
    // front of it.
    let (line, def) = match h.def.strip_prefix("#line ") {
        Some(after) => {
            let end = after.find('\n').map_or(h.def.len(), |i| "#line ".len() + i + 1);
            h.def.split_at(end)
        }
        None => ("", h.def.as_str()),
    };
    let (head, rest) = def.split_once('\n').unwrap_or((def, ""));
    // A function of the glue is called from every file, so it is not `static`.
    let head = match head.strip_prefix("static ") {
        Some(s) if head.ends_with('{') => s,
        _ => head,
    };
    (line, head, rest)
}

/// An `#[inline]` function as each file that names it holds it.
fn fn_copy(f: &FnPiece) -> (String, String) {
    let kw = if f.inline == 2 { "DZ_INLINE" } else { "inline" };
    let head = format!("{} {{", f.proto);
    let def = f.def.replacen(&head, &format!("static {kw} {head}"), 1);
    (format!("static {kw} {};", f.proto), def)
}

fn string_line(name: &str, text: &str) -> String {
    format!("static const char {name}[] = {text};\n")
}

fn location_line(name: &str, value: &str) -> String {
    format!("static const dz_SourceLocation {name} = {value};\n")
}

/// The runtime's two files, the same in every program.
pub(crate) fn runtime_files() -> Vec<(String, String)> {
    vec![
        ("dz_rt.h".to_owned(), crate::runtime::RT_H.to_owned()),
        ("dz_rt.c".to_owned(), crate::runtime::RT_C.to_owned()),
    ]
}

/// What every file starts with: every C header the program imports. What a file names of
/// them is decided by the program's imports, not by which bodies were lowered (spec §15.1).
pub fn prelude(ws: &Workspace) -> String {
    let mut prelude = String::from(
        "// Generated by the Dazzle compiler's C backend (T-0338). Do not edit.\n#include \"dz_rt.h\"\n",
    );
    let mut headers: BTreeSet<&str> = BTreeSet::new();
    let mut tags: BTreeSet<String> = BTreeSet::new();
    for m in ws.modules() {
        if let Some(f) = &m.foreign {
            // A C++ header is C++'s alone: the C reaches it through wrappers, laying out its
            // classes itself, and declares the tags of the handles it passes (T-0352).
            if f.header.cpp {
                tags.extend(crate::wrap::handle_tags(&f.header));
            } else {
                headers.extend(f.header.requested.iter().map(String::as_str));
            }
        }
    }
    if !headers.is_empty() {
        prelude.push_str("DZ_HEADERS_BEGIN\n");
        for h in &headers {
            let _ = writeln!(prelude, "#include <{h}>");
        }
        prelude.push_str("DZ_HEADERS_END\n");
    }
    // Where the libraries are DLLs, their variables are reached another way, which `dz` says
    // here once the headers have declared them (T-0779, `dlls.rs`).
    if !headers.is_empty() {
        prelude.push_str("#ifdef DZ_DLLS\n#include \"dz_dlls.h\"\n#endif\n");
    }
    for t in tags {
        let _ = writeln!(prelude, "{t}");
    }
    prelude
}

impl Pieces {
    /// `which` of `name`'s texts, as [`assemble`] puts it in a file; `None` if it has none.
    pub(crate) fn text(&self, which: Text, name: &str) -> Option<String> {
        match which {
            Text::Def => self.fns.get(name).map(|f| format!("{}\n", f.def)),
            // As `assemble` makes them: a helper's copy, unless a function has its name.
            Text::Copy => match self.fns.get(name) {
                Some(f) => Some(format!("{}\n", fn_copy(f).1)),
                None => self.helpers.get(name).map(|h| format!("{}\n", helper_copy(h).1)),
            },
            Text::String => self.strings.get(name).map(|s| string_line(name, s)),
            Text::Location => self.locations.get(name).map(|l| location_line(name, l)),
        }
    }
}

/// The files the program's C is: the runtime, each module's own functions in `<module>.c`,
/// each instance in the `.inst.c` of the first module, in `order`, whose code needs it, and
/// the glue. Each file declares and defines what it names, and nothing else, so each module's
/// files are a pure function of its own code, what it uses and the build's options (T-0348).
pub fn assemble<'p>(
    ws: &Workspace,
    order: &[ModuleId],
    p: &'p Pieces,
    program: &Program,
    track: &FastSet<&str>,
) -> (Vec<(String, String)>, Vec<String>, Places<'p>) {
    // The functions, trait tables and statics a file can name are declared in the file
    // itself, only those it names, as are the types it names; there is no header.
    let mut decls: Vec<String> = Vec::new();
    let entry_head = program.entry.as_ref().map(|e| format!(" {e}("));
    for f in p.fns.values().filter(|f| f.inline == 0) {
        let hot = entry_head.as_ref().is_some_and(|h| f.proto.contains(h.as_str()));
        decls.push(format!("{}{};", if hot { "DZ_HOT " } else { "" }, f.proto));
    }
    // What is made per type: a drop, a default, a copy, a trait table's entry. Each is a
    // small function every file may call, so each file that names one has a `static inline`
    // copy, as `#[inline]` functions are copied: the C compiler then sees, say, that a value
    // reset and dropped holds nothing to free, where a call into another file hid it. One
    // that keeps a `static` of its own stays in `dz_glue.c`, declared, so there is one of it.
    for h in p.helpers.values().filter(|h| !h.copied && !h.proto.is_empty()) {
        decls.push(h.proto.strip_prefix("static ").unwrap_or(&h.proto).to_owned());
    }
    decls.extend(p.natives.values().cloned());
    // The trait tables, defined in `dz_glue.c`.
    for t in p.tables.values() {
        if let Some((decl, _)) = t.split_once(" = ") {
            decls.push(format!("extern {decl};"));
        }
    }
    decls.extend(program.externs.iter().cloned());
    decls.sort();
    decls.dedup();
    // Each declaration by the name it declares; one whose name is not found is in every file.
    let decls: Vec<(Option<&str>, &str)> =
        decls.iter().map(|l| (crate::declared_name(l), l.as_str())).collect();
    // Each text is scanned for the names it holds once, not once for each file that holds it:
    // the types each type, and each declaration, names.
    let type_deps = TypeDeps::of(&p.types);
    let type_words = |text: &str| -> Vec<&str> {
        let mut found: Vec<&str> = idents(text).filter_map(|w| type_deps.key(w)).collect();
        found.sort_unstable();
        found.dedup();
        found
    };
    let decl_types: Vec<Vec<&str>> = decls.iter().map(|(_, line)| type_words(line)).collect();

    // The glue: per-type helpers that keep state, the trait tables, the statics, `main`.
    let mut glue = String::from("// --- statics\n");
    glue.push_str(&program.globals);
    glue.push('\n');
    // By name, looked up for every word of every file; a file takes what it needs of it in
    // name order (`needed` below), so the map's own order is never seen (T-0424).
    let mut inline_defs: FastMap<&'p str, (String, String)> = FastMap::default();
    let mut glue_helpers: Vec<&'p str> = Vec::new();
    // One nothing reaches, a drop asked for and then left out, is not written: a build that
    // kept the module that asked does not have it, and must write what one that lowered it
    // does (T-1578). Only a profiled program has any, where every drop is in the glue.
    let reached = program.profiled.then(|| p.reached_by(program));
    for (name, h) in &p.helpers {
        if h.copied {
            inline_defs.insert(name, helper_copy(h));
        } else if !h.def.is_empty() && reached.as_ref().is_none_or(|r| r.contains(name.as_str())) {
            glue.push_str(&helper_in_glue(h));
            glue_helpers.push(name);
        }
    }
    // What follows is the glue's own, with no Dazzle declaration to name, after helpers that
    // name theirs: back to the glue file's own lines (T-0410).
    glue.push_str(HERE);
    for t in p.tables.values() {
        let _ = writeln!(glue, "{t}");
    }
    glue.push_str(&program.type_table);
    glue.push_str(&program.tail);

    // The functions: each module's own, every one it declares, in its `<module>.c`; the
    // instances, each in the `.inst.c` of the first module, in a fixed order, whose code
    // needs it; and the `#[inline]` ones, and in an optimised build those `copied_body`
    // picks, copied `static inline` into each file that names one, as the C++ output's are
    // in its headers (spec §12.8). A module's own functions are external: which file names
    // one is another module's business, and every optimised build is link-time optimised,
    // which makes `static` what nothing else calls.
    let mut own: BTreeMap<String, Vec<(&str, &str)>> = BTreeMap::new();
    let mut instances: FastMap<&str, &str> = FastMap::default();
    for (name, f) in &p.fns {
        if f.inline != 0 {
            inline_defs.insert(name, fn_copy(f));
        } else if f.instance {
            instances.insert(name, &f.def);
        } else {
            own.entry(format!("{}.c", f.module)).or_default().push((name, &f.def));
        }
    }
    // Every function's words, found once (T-0403): the program's C is megabytes, and each of
    // its texts is asked which instances and copies it names, then which names, types and
    // declarations its file needs. A text's words are the same wherever it is put, and a
    // function's were found when it was lowered (`FnPiece::words`).
    fn words_of<'t>(texts: &[&'t str]) -> FastSet<&'t str> {
        texts.iter().flat_map(|t| idents(t)).collect()
    }
    let words: FastMap<&str, &str> =
        p.fns.iter().map(|(n, f)| (n.as_str(), f.words.as_str())).collect();
    // What a word names of the instances and the copies.
    let linked: FastSet<&'p str> = instances.keys().chain(inline_defs.keys()).copied().collect();
    let link_of = |w: &str| -> Option<&'p str> { linked.get(w).copied() };
    let helper_words: FastMap<&str, String> = inline_defs
        .iter()
        .filter(|(n, _)| !words.contains_key(**n))
        .map(|(n, (proto, def))| {
            // A helper's own words, found when it was made: its copy adds only `static` and
            // `inline` to them, which name nothing.
            let found = match p.helpers.get(*n) {
                Some(h) => format!("{} inline static", h.words),
                None => words_of(&[proto, def]).into_iter().collect::<Vec<_>>().join(" "),
            };
            (*n, found)
        })
        .collect();
    // Every word of each copy, for the declarations and types of a file that holds it.
    let inline_words = |n: &str| {
        let text = words.get(n).copied().or_else(|| helper_words.get(n).map(String::as_str));
        text.unwrap_or("").split(' ').filter(|w| !w.is_empty())
    };
    let links: FastMap<&'p str, Vec<&'p str>> = (instances.keys().copied())
        .chain(inline_defs.keys().copied())
        .map(|n| (n, inline_words(n).filter_map(link_of).collect()))
        .collect();
    // The instances a file whose words are `names` needs, through other instances and through
    // the copies they hold.
    let needs = |names: &FastSet<&str>| -> BTreeSet<&str> {
        let mut found = BTreeSet::new();
        let mut copied: FastSet<&str> = FastSet::default();
        let mut todo: Vec<&str> = names.iter().filter_map(|&w| link_of(w)).collect();
        while let Some(n) = todo.pop() {
            let first = if instances.contains_key(n) { found.insert(n) } else { copied.insert(n) };
            if first {
                todo.extend(links.get(n).into_iter().flatten().copied());
            }
        }
        found
    };
    // The words of a file of functions, which say what instances it needs and, below, what
    // the file declares.
    let file_words = |fns: &[(&str, &str)]| -> FastSet<&str> {
        fns.iter().flat_map(|(n, _)| words[*n].split(' ').filter(|w| !w.is_empty())).collect()
    };
    let mut owner: FastMap<&str, String> = FastMap::default();
    for &m in order {
        let stem = crate::module_stem(&ws.module(m).name);
        let Some(fns) = own.get(&format!("{stem}.c")) else { continue };
        for inst in needs(&file_words(fns)) {
            owner.entry(inst).or_insert_with(|| format!("{stem}.inst.c"));
        }
    }
    for inst in needs(&words_of(&[&glue])) {
        owner.entry(inst).or_insert_with(|| "dz_glue.c".to_owned());
    }
    let mut by_file: BTreeMap<String, Vec<(&str, &str)>> = own;
    let mut glue_instances: Vec<(&str, &str)> = Vec::new();
    for (name, def) in instances {
        match owner.remove(name) {
            Some(file) if file == "dz_glue.c" => glue_instances.push((name, def)),
            Some(file) => by_file.entry(file).or_default().push((name, def)),
            // Asked for, then named by nothing that is emitted: a wrapper every call took the
            // out form of.
            None => {}
        }
    }
    glue_instances.sort();
    for (_, def) in &glue_instances {
        glue.push('\n');
        glue.push_str(def);
    }

    let mut files = runtime_files();
    let mut sources = vec!["dz_rt.c".to_owned()];
    let prelude = prelude(ws);
    // Each declaration by the name it declares, so a file finds those it names by its names
    // rather than by asking every declaration of the program; those with no name found go in
    // every file.
    let mut decl_at: FastMap<&str, Vec<usize>> = FastMap::default();
    let mut everywhere: Vec<usize> = Vec::new();
    for (i, (name, _)) in decls.iter().enumerate() {
        match name {
            Some(n) => decl_at.entry(n).or_default().push(i),
            None => everywhere.push(i),
        }
    }
    // Each source location's and literal's line, with the literals and types it names, made
    // once rather than in each of the files that name it.
    struct Line<'t> {
        text: String,
        strings: Vec<&'t str>,
        types: Vec<&'t str>,
    }
    let strings: FastMap<&'p str, Line<'p>> = (p.strings.iter())
        .map(|(n, s)| {
            let text = string_line(n, s);
            let types = type_words(&text);
            (n.as_str(), Line { text, strings: Vec::new(), types })
        })
        .collect();
    // The words around a location's name and value are the same in every line, so their
    // types are found once, and only the name and value scanned (T-0424).
    let location_types = type_words("static const dz_SourceLocation");
    let locations: FastMap<&'p str, Line<'p>> = (p.locations.iter())
        .map(|(n, l)| {
            let text = location_line(n, l);
            let names: Vec<&str> =
                idents(l).filter_map(|w| strings.get_key_value(w).map(|(k, _)| *k)).collect();
            let mut types = location_types.clone();
            types.extend(idents(n).chain(idents(l)).filter_map(|w| type_deps.key(w)));
            types.sort_unstable();
            types.dedup();
            (n.as_str(), Line { text, strings: names, types })
        })
        .collect();
    // A file: `body`, whose words are `names`, and where in it each piece `track` holds put
    // text of its own: a literal, a location or a copy (the body's are its caller's to say).
    let assemble_file = one_lifetime(
        |body: &str, mut names: FastSet<&str>, placed: &mut Vec<(Text, &'p str)>| -> String {
            // The copies the file's text needs, declared, then defined, ahead of the rest of it.
            let mut needed: BTreeSet<&'p str> = BTreeSet::new();
            let mut todo: Vec<&'p str> = names
                .iter()
                .filter_map(|&w| inline_defs.get_key_value(w).map(|(k, _)| *k))
                .collect();
            while let Some(n) = todo.pop() {
                if needed.insert(n) {
                    todo.extend(links[n].iter().copied().filter(|w| inline_defs.contains_key(w)));
                }
            }
            for n in &needed {
                names.extend(inline_words(n));
            }
            let mut text = String::new();
            let mut types: Vec<&str> = names.iter().filter_map(|w| type_deps.key(w)).collect();
            // The declarations the file names, in the order sorted above.
            let mut named_decls: Vec<usize> = everywhere.clone();
            for n in &names {
                if let Some(at) = decl_at.get(n) {
                    named_decls.extend(at.iter().copied());
                }
            }
            named_decls.sort_unstable();
            named_decls.dedup();
            for i in named_decls {
                text.push_str(decls[i].1);
                text.push('\n');
                types.extend(decl_types[i].iter().copied());
            }
            // The source locations this file names, each defined once in it, after the strings
            // they point at (`Gen::location`).
            let mut locs: Vec<(&'p str, &Line)> = names
                .iter()
                .filter_map(|w| locations.get_key_value(*w).map(|(k, l)| (*k, l)))
                .collect();
            locs.sort_unstable_by_key(|(n, _)| *n);
            // The literals this file names, each defined once in it.
            let mut used: Vec<(&'p str, &Line)> = (names.iter().copied())
                .chain(locs.iter().flat_map(|(_, l)| l.strings.iter().copied()))
                .filter_map(|w| strings.get_key_value(w).map(|(k, l)| (*k, l)))
                .collect();
            used.sort_unstable_by_key(|(n, _)| *n);
            used.dedup_by_key(|(n, _)| *n);
            for (n, l) in &used {
                text.push_str(&l.text);
                types.extend(l.types.iter().copied());
                if track.contains(n) {
                    placed.push((Text::String, n));
                }
            }
            for (n, l) in &locs {
                text.push_str(&l.text);
                types.extend(l.types.iter().copied());
                if track.contains(n) {
                    placed.push((Text::Location, n));
                }
            }
            text.push('\n');
            for n in &needed {
                text.push_str(&inline_defs[*n].0);
                text.push('\n');
            }
            if !needed.is_empty() {
                text.push('\n');
            }
            for n in &needed {
                text.push_str(&inline_defs[*n].1);
                text.push('\n');
                if track.contains(n) {
                    placed.push((Text::Copy, n));
                }
            }
            text.push_str(body);
            // Then the types all of that names, ahead of it.
            format!("{prelude}{}\n{text}", section(&type_deps, types))
        },
    );
    // Each file is put together on its own, from what is above, so the files are made on
    // every core: they are tens of megabytes of C in a large program (T-0403).
    let mut by_file: Vec<(String, Vec<(&str, &str)>)> = by_file.into_iter().collect();
    for (_, fns) in &mut by_file {
        fns.sort_by(|a, b| a.0.cmp(b.0));
    }
    let made = in_parallel(&by_file, |(_, fns)| {
        let mut body = String::new();
        let mut placed = Vec::new();
        for (name, def) in fns {
            body.push_str(def);
            body.push('\n');
            if track.contains(name) {
                placed.push((Text::Def, *name));
            }
        }
        let text = assemble_file(&body, file_words(fns), &mut placed);
        (text, placed)
    });
    let mut places: Places<'p> = Vec::new();
    for ((file, _), (text, placed)) in by_file.into_iter().zip(made) {
        places.extend(placed.into_iter().map(|(t, n)| (n, t, files.len())));
        files.push((file.clone(), text));
        sources.push(file);
    }
    // The glue's own texts are never put in again alone (its `#line`s count its lines), so
    // what of `track` it holds is only noted as there.
    let mut placed: Vec<(Text, &'p str)> = Vec::new();
    for n in glue_helpers.iter().chain(glue_instances.iter().map(|(n, _)| n)) {
        if track.contains(n) {
            placed.push((Text::Def, n));
        }
    }
    let glue = assemble_file(&glue, words_of(&[&glue]), &mut placed);
    let glue = here_lines(&glue, "dz_glue.c");
    places.extend(placed.into_iter().map(|(t, n)| (n, t, files.len())));
    files.push(("dz_glue.c".to_owned(), glue));
    sources.push("dz_glue.c".to_owned());
    (files, sources, places)
}

/// A line that [`here_lines`] makes a `#line` naming the file's own next line.
const HERE: &str = "#line DZ_HERE\n";

/// `text` with each [`HERE`] line a `#line` to the line after it in `file` itself: C with no
/// Dazzle source of its own, after C that has, is placed in the generated file again rather
/// than at the last `#line` before it. Written once the file is whole, since that is when
/// its line numbers are known; `#line` renames later keep every line where it is. A marker
/// with no `#line` before it, as where line directives are off, is dropped.
fn here_lines(text: &str, file: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut line = 1;
    while let Some(i) = text[copied..].find(HERE) {
        let at = copied + i;
        let before = &text[copied..at];
        out.push_str(before);
        if text[..at].contains("#line ") {
            line += before.bytes().filter(|&b| b == b'\n').count();
            // The directive is line `line`; it numbers the one after it.
            let _ = writeln!(out, "#line {} \"{file}\"", line + 1);
            line += 1;
        } else {
            line += before.bytes().filter(|&b| b == b'\n').count();
        }
        copied = at + HERE.len();
    }
    out.push_str(&text[copied..]);
    out
}

/// `f` of each of `items`, in order, on up to eight threads, each taking every n-th item so
/// that large ones spread out. The web build has no threads, and runs them in turn.
fn in_parallel<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = if cfg!(target_family = "wasm") {
        1
    } else {
        std::thread::available_parallelism().map_or(1, |n| n.get()).min(8).min(items.len())
    };
    if threads <= 1 {
        return items.iter().map(f).collect();
    }
    let f = &f;
    let mut made: Vec<(usize, R)> = std::thread::scope(|scope| {
        let parts: Vec<_> = (0..threads)
            .map(|i| {
                let work = move || {
                    (items.iter().enumerate().skip(i).step_by(threads))
                        .map(|(at, item)| (at, f(item)))
                        .collect::<Vec<_>>()
                };
                // Where no thread can be had, this part runs here instead.
                std::thread::Builder::new().spawn_scoped(scope, work).map_err(|_| work())
            })
            .collect();
        parts
            .into_iter()
            .flat_map(|p| match p {
                Ok(thread) => thread.join().unwrap_or_else(|e| std::panic::resume_unwind(e)),
                Err(done) => done,
            })
            .collect()
    });
    made.sort_unstable_by_key(|(at, _)| *at);
    made.into_iter().map(|(_, r)| r).collect()
}

/// `f`, its names all of one lifetime: a closure's parameters are each of any lifetime
/// otherwise, which the names a file gathers from the pieces and from its own text are not.
fn one_lifetime<'a, 'p, F: Fn(&str, FastSet<&'a str>, &mut Vec<(Text, &'p str)>) -> String>(
    f: F,
) -> F {
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_reads_back_as_it_was_written() {
        let mut p = Pieces::default();
        p.fns.insert(
            "m__f".into(),
            FnPiece::new(
                "m".into(),
                false,
                "int32_t m__f(void)".into(),
                "int32_t m__f(void) {\n    return dz_s_1;\n}\n".into(),
                2,
            ),
        );
        assert_eq!(p.fns["m__f"].words, "dz_s_1 int32_t m__f return void");
        p.helpers.insert(
            "dz_drop__T".into(),
            Helper::new("static void dz_drop__T(T* v);".into(), String::new(), true),
        );
        p.types.insert(
            "T".into(),
            TypeDef {
                forward: Some("typedef struct T T;".into()),
                def: "struct T { U u; };\n".into(),
                holds: vec!["U".into(), "V".into()],
                late: false,
                declares_only: true,
            },
        );
        p.strings.insert("dz_s_1".into(), "two\nlines \u{e9}".into());
        p.natives.insert("dz_native_x".into(), "void dz_native_x(void);".into());
        let text = p.to_text();
        assert_eq!(Pieces::from_text(&text), Some(p));
        assert_eq!(Pieces::from_text("fn x 1\n9\nshort\n"), None);
    }

    #[test]
    fn a_closure_follows_the_names_texts_name() {
        let mut p = Pieces::default();
        let f = |module: &str, def: &str| {
            FnPiece::new(module.into(), false, String::new(), def.into(), 0)
        };
        p.fns.insert("a__f".into(), f("a", "void a__f(void) { b__g(); i__x(); }"));
        p.fns.insert("b__g".into(), f("b", "void b__g(void) { T t; }"));
        p.fns.insert("b__h".into(), f("b", "void b__h(void) { }"));
        p.types.insert(
            "T".into(),
            TypeDef { def: "struct T { int x; };".into(), ..TypeDef::default() },
        );
        p.fns.insert(
            "i__x".into(),
            FnPiece { instance: true, ..f("b", "void i__x(void) { T t; }") },
        );
        let all = p.closure(["a__f"], &|_| false);
        assert_eq!(all.fns.keys().collect::<Vec<_>>(), ["a__f", "b__g", "i__x"]);
        assert!(all.types.contains_key("T"));
        // With `b` lowered again, what is kept of the last build is `a`'s, and the instance it
        // needs, but none of `b`'s own.
        let kept = p.kept(&HashSet::from(["b"]));
        assert_eq!(kept.fns.keys().collect::<Vec<_>>(), ["a__f", "i__x"]);
        assert!(kept.types.contains_key("T"));
    }
}
