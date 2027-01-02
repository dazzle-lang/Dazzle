//! What a project touches outside itself, and where: what `dz query uses` prints (T-1637).
//!
//! Every way out of a Dazzle program is a function with no body: one of `std`'s natives, which
//! [`native`] sorts, or one of C's. What a function of `std` touches is what its body reaches,
//! through whatever it calls, so nothing of `std` but the natives is listed here.

use super::*;

/// A thing outside the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Outside {
    Files,
    Programs,
    Environment,
    Input,
    Threads,
    Time,
    Randomness,
    /// C may do anything, so this is "unknown", and never "nothing".
    C,
}

impl Outside {
    pub fn name(self) -> &'static str {
        match self {
            Outside::Files => "files",
            Outside::Programs => "other programs",
            Outside::Environment => "the environment",
            Outside::Input => "the input",
            Outside::Threads => "threads",
            Outside::Time => "the time",
            Outside::Randomness => "randomness",
            Outside::C => "C code",
        }
    }
}

/// What one of `std`'s natives touches: `Some(None)` for nothing outside the program, and `None`
/// for one this has not been told of, which a test refuses.
fn native(name: &str) -> Option<Option<Outside>> {
    Some(match name {
        "file_open"
        | "file_close"
        | "file_read"
        | "file_write"
        | "file_seek"
        | "file_position"
        | "file_size"
        | "file_flush"
        | "file_lock"
        | "file_unlock"
        | "file_remove"
        | "file_rename"
        | "file_copy"
        | "path_exists"
        | "path_is_file"
        | "path_is_dir"
        | "path_modified_nanos"
        | "dir_create"
        | "dir_remove"
        | "dir_open"
        | "dir_next"
        | "dir_close" => Some(Outside::Files),
        "process_start" | "process_read" | "process_wait" => Some(Outside::Programs),
        "process_arg_count" | "process_arg" | "process_env" | "process_env_done"
        | "process_set_env" => Some(Outside::Environment),
        "input_hold" | "input_let_go" | "input_read" => Some(Outside::Input),
        "thread_start" | "thread_join" | "thread_detach" | "parallel_ranges" => {
            Some(Outside::Threads)
        }
        "monotonic_nanos" | "unix_nanos" | "sleep_nanos" => Some(Outside::Time),
        // What a program prints, as `println!` does, is not listed: nearly every one would be.
        "stream_write" | "output_flush" | "output_write" | "write_main_error" => None,
        "log_set_sink" | "log_stderr" | "log_write" | "log_keep" | "log_write_kept" => None,
        // Why the last call failed, which is asked where that call is; and the end of the program.
        "io_last_error" | "io_last_reason" | "process_exit" => None,
        // Its memory, its locks, its numbers and its text, and how it is measured and reloaded.
        n if [
            "atomic_", "memory_", "mutex_", "pages_", "profile_", "program_", "rc_", "reload_",
            "reshape_", "signal_", "text_",
        ]
        .iter()
        .any(|p| n.starts_with(p)) =>
        {
            None
        }
        "thread_number" | "format_float" | "cstr_text" => None,
        _ => return None,
    })
}

/// A place where the project reaches outside itself.
#[derive(Clone, Debug)]
pub struct Touch {
    pub what: Outside,
    pub file: FileId,
    pub span: Span,
    /// The function of `std`'s or of C's that is reached, or `parallel`.
    pub by: String,
}

/// A library the project depends on, `std` and C's headers aside.
#[derive(Clone, Debug)]
pub struct Library {
    pub name: String,
    /// What its code touches, with that of what it is itself built with.
    pub touches: Vec<Outside>,
    /// How many places in the project name something of its.
    pub places: usize,
}

/// A place where the project names something of a library's.
#[derive(Clone, Debug)]
pub struct Use {
    pub thing: String,
    pub file: FileId,
    pub span: Span,
}

/// What the project's own code touches outside itself, in the order of [`Outside`] and then of the
/// source, and the libraries it is built with.
pub fn uses(a: &Analysis) -> (Vec<Touch>, Vec<Library>) {
    let none = || (Vec::new(), Vec::new());
    let (Some(q), Some(ws)) = (Query::new(a), &a.ws) else { return none() };
    let (Some(hir), Some(table)) = (q.hir, q.table) else { return none() };
    let reach = Reach::new(&q, hir, table, ws.prelude);

    let mut touches = Vec::new();
    let mut by_module: HashMap<ModuleId, HashSet<Outside>> = HashMap::new();
    for (_, body) in hir.bodies_and_closures() {
        let Some(m) = q.res.file_module.get(&body.file).copied().filter(|m| *m != ws.prelude)
        else {
            continue;
        };
        for t in reach.touched(&q, body) {
            by_module.entry(m).or_default().insert(t.what);
            if m == ws.root {
                touches.push(t);
            }
        }
    }
    touches.sort_by(|x, y| {
        (x.what, x.file, x.span.start, &x.by).cmp(&(y.what, y.file, y.span.start, &y.by))
    });
    // A macro's code is all at the one place it was invoked.
    touches.dedup_by(|x, y| (x.what, x.file, x.span, &x.by) == (y.what, y.file, y.span, &y.by));

    let written = q.written();
    let mut places: HashMap<ModuleId, usize> = HashMap::new();
    for (m, _) in q.named_in_project(ws.root) {
        *places.entry(written.library(m)).or_default() += 1;
    }
    let keys = q.res.names.get(&ws.root).into_iter().flat_map(|n| &n.deps);
    let mut libraries: Vec<Library> = keys
        .filter(|(_, m)| **m != ws.prelude && ws.module(**m).foreign.is_none())
        .map(|(key, m)| {
            let mut all = vec![*m];
            let mut i = 0;
            while let Some(m) = all.get(i) {
                let more = ws.module(*m).deps.iter().map(|d| d.module);
                let more: Vec<ModuleId> = more.filter(|m| !all.contains(m)).collect();
                all.extend(more);
                i += 1;
            }
            let touches = all.iter().filter_map(|m| by_module.get(m)).flatten();
            let mut touches: Vec<Outside> = touches.copied().collect();
            touches.sort();
            touches.dedup();
            let places = places.get(m).copied().unwrap_or(0);
            Library { name: key.clone(), touches, places }
        })
        .collect();
    libraries.sort_by(|x, y| x.name.cmp(&y.name));
    (touches, libraries)
}

/// Every place in the project that names something of the library or the C header `asked`, sorted
/// by what is named. The error is the libraries there are.
pub fn uses_of(a: &Analysis, asked: &str) -> Result<Vec<Use>, Vec<String>> {
    let (Some(q), Some(ws)) = (Query::new(a), &a.ws) else { return Err(Vec::new()) };
    let keys = || q.res.names.get(&ws.root).into_iter().flat_map(|n| &n.deps);
    let path: Vec<&str> = asked.split("::").collect();
    let files = a.files.get(&ws.root).into_iter().flatten();
    // As a file of the project writes it, or as the library calls itself.
    let named = files
        .filter_map(|f| q.res.module_prefix(f.file, &path))
        .find(|(_, used)| *used == path.len())
        .map(|(m, _)| m);
    let itself = || keys().map(|(_, m)| *m).find(|m| ws.module(*m).name == asked);
    let Some(m) = named.or_else(itself) else {
        let mut known: Vec<String> =
            keys().filter(|(_, m)| **m != ws.prelude).map(|(k, _)| k.clone()).collect();
        known.sort();
        return Err(known);
    };
    let whole = keys().any(|(_, k)| *k == m);
    let written = q.written();
    let of_it = |of: ModuleId| of == m || (whole && written.library(of) == m);
    let mut out: Vec<Use> = (q.named_in_project(ws.root).into_iter())
        .filter(|(of, _)| of_it(*of))
        .map(|(_, u)| u)
        .collect();
    out.sort_by(|x, y| (&x.thing, x.file, x.span.start).cmp(&(&y.thing, y.file, y.span.start)));
    Ok(out)
}

/// How the project writes the names of what is not its own.
pub(super) struct Written {
    /// Each module the project reaches: the one it depends on that is, or leads to, it, and the
    /// path to it, `rl` or `rl::gl`.
    modules: HashMap<ModuleId, (ModuleId, String)>,
    /// What each declaration in a C++ namespace, a class or a submodule of `std` is in.
    outer: HashMap<SymbolId, SymbolId>,
}

impl Written {
    fn new(q: &Query) -> Written {
        let mut modules: HashMap<ModuleId, (ModuleId, String)> = HashMap::new();
        let mut left = Vec::new();
        if let Some(ws) = &q.a.ws {
            modules.insert(ws.root, (ws.root, String::new()));
            modules.insert(ws.prelude, (ws.prelude, String::new()));
            let mut keys: Vec<_> =
                q.res.names.get(&ws.root).into_iter().flat_map(|n| &n.deps).collect();
            keys.sort();
            for (key, m) in keys {
                modules.entry(*m).or_insert_with(|| (*m, key.clone()));
                left.push(*m);
            }
        }
        // What a library makes public is under its name, `rl::gl`, and what it exports is as its
        // own. What it only depends on can still be reached, by a field say: under its name too.
        let mut i = 0;
        while let Some(m) = left.get(i).copied() {
            i += 1;
            let (Some((library, path)), Some(names)) =
                (modules.get(&m).cloned(), q.res.names.get(&m))
            else {
                continue;
            };
            let mut next: Vec<(ModuleId, String)> =
                names.public.iter().map(|(key, m)| (*m, format!("{path}::{key}"))).collect();
            let exported = names.exported.values().chain(names.exported_paths.values());
            next.extend(exported.map(|s| (q.res.symbol(*s).module, path.clone())));
            next.extend(names.deps.values().map(|m| (*m, path.clone())));
            // Every run the same, whatever order the maps are in.
            next.sort_by(|x, y| (x.1 != path, &x.1, x.0 .0).cmp(&(y.1 != path, &y.1, y.0 .0)));
            for (m, path) in next {
                if let std::collections::hash_map::Entry::Vacant(at) = modules.entry(m) {
                    at.insert((library, path));
                    left.push(m);
                }
            }
        }
        let outer = q.res.inner.iter().map(|((outer, _), s)| (*s, *outer)).collect();
        Written { modules, outer }
    }

    /// The library that `m` is a part of, or itself.
    fn library(&self, m: ModuleId) -> ModuleId {
        self.modules.get(&m).map_or(m, |(library, _)| *library)
    }
}

/// What each function that is not the project's reaches, through whatever it calls.
struct Reach {
    of: HashMap<Callable, HashSet<Outside>>,
}

impl Reach {
    fn new(q: &Query, hir: &Hir, table: &TypeTable, std: ModuleId) -> Reach {
        let mut of: HashMap<Callable, HashSet<Outside>> = HashMap::new();
        for (i, s) in q.res.symbols.iter().enumerate() {
            if s.module == std && s.kind == SymbolKind::Fn {
                if let Some(Some(what)) = native(&s.name) {
                    of.entry(Callable::Fn(SymbolId(i as u32))).or_default().insert(what);
                }
            }
        }
        // `Random` takes its first number from the clocks, and is not asked for the time.
        let random: HashSet<FileId> = (q.a.files.get(&std).into_iter().flatten())
            .map(|f| f.file)
            .filter(|f| {
                let path = q.a.map.get(*f).path().to_string_lossy().replace('\\', "/");
                path.contains("/random/")
            })
            .collect();
        let mut calls: Vec<(Callable, bool, Vec<Callable>, bool)> = Vec::new();
        for (_, body) in hir.bodies() {
            if q.res.file_module.get(&body.file).copied() != Some(std) {
                continue;
            }
            // A trait's function is the type's that it is implemented for: one type's `next` may
            // read a folder, and every other's does not.
            let own = match &body.owner {
                BodyOwner::ImplMethod { imp, name } => {
                    let on = table.impls().get(*imp as usize).and_then(|i| declared_as(&i.self_ty));
                    on.map(|s| Callable::Member(s, base_name(name).to_owned()))
                }
                owner => callable_of(table, owner),
            };
            let Some(own) = own else { continue };
            let bodies = body.with_closures();
            let to = bodies.iter().flat_map(|b| b.exprs.iter().filter_map(|e| q.called(b, e)));
            let parallel = bodies.iter().any(|b| b.stmts.iter().any(|s| is_parallel(&s.kind)));
            calls.push((own, random.contains(&body.file), to.collect(), parallel));
        }
        loop {
            let mut grew = false;
            for (own, random, to, parallel) in &calls {
                let mut found: HashSet<Outside> =
                    to.iter().filter_map(|c| of.get(c)).flatten().copied().collect();
                if *parallel {
                    found.insert(Outside::Threads);
                }
                if *random && found.remove(&Outside::Time) {
                    found.insert(Outside::Randomness);
                }
                if found.is_empty() {
                    continue;
                }
                let had = of.entry(own.clone()).or_default();
                for f in found {
                    grew |= had.insert(f);
                }
            }
            if !grew {
                return Reach { of };
            }
        }
    }

    /// Where `body`, which is not `std`'s, reaches outside by its own calls.
    fn touched<'a>(&self, q: &Query<'a>, body: &'a Body) -> Vec<Touch> {
        let mut out = Vec::new();
        let mut add = |what, span, by| out.push(Touch { what, file: body.file, span, by });
        for s in body.stmts.iter().filter(|s| is_parallel(&s.kind)) {
            add(Outside::Threads, s.span, "parallel".to_owned());
        }
        for e in &body.exprs {
            // A header's function pointer, called.
            if let ExprKind::Call { callee: Callee::Value(f), .. } = &e.kind {
                let field = q.expr_refs(body, *f).into_iter().find_map(|r| q.thing(&r));
                if let Some((_, name)) = field.filter(|(m, _)| q.is_foreign(*m)) {
                    add(Outside::C, e.span, name);
                }
            }
            let Some(c) = q.called(body, e) else { continue };
            for what in self.of.get(&c).into_iter().flatten() {
                add(*what, e.span, q.callable_name(&c));
            }
            if q.is_c(&c) {
                add(Outside::C, e.span, q.callable_name(&c));
            }
        }
        out
    }
}

/// The type a value's functions are declared with.
fn declared_as(ty: &Ty) -> Option<SymbolId> {
    match adt_of(ty)? {
        Adt::Struct(s) => Some(s),
        Adt::Variant(..) => None,
    }
}

fn is_parallel(s: &StmtKind) -> bool {
    matches!(s, StmtKind::For { parallel: true, .. } | StmtKind::Parallel { .. })
}

impl<'a> Query<'a> {
    /// The function an expression calls, or takes as a value for something to call. One of a trait's
    /// is the type's it is called on, where that is known.
    fn called(&self, body: &Body, e: &dz_hir::Expr) -> Option<Callable> {
        let callee = match &e.kind {
            ExprKind::Call { callee, .. } => callee,
            ExprKind::FnItem { sym, .. } => return Some(Callable::Fn(*sym)),
            ExprKind::MethodItem { owner, name, .. } => {
                return Some(Callable::Member(*owner, base_name(name).to_owned()))
            }
            _ => return None,
        };
        let on = match callee {
            Callee::Method { recv, .. } => Some(body.ty(*recv)),
            Callee::TraitFn { self_ty, .. } => Some(self_ty),
            _ => None,
        };
        let is_trait = |s: SymbolId| self.res.symbol(s).kind == SymbolKind::Trait;
        Some(match (callable_called(callee)?, on.and_then(declared_as)) {
            (Callable::Member(owner, name), Some(on)) if is_trait(owner) => {
                Callable::Member(on, name)
            }
            (c, _) => c,
        })
    }

    fn is_foreign(&self, m: ModuleId) -> bool {
        self.a.ws.as_ref().is_some_and(|ws| ws.module(m).foreign.is_some())
    }

    /// Whether a call to `c` is one into C: of what a header declares.
    fn is_c(&self, c: &Callable) -> bool {
        let (Callable::Fn(s) | Callable::Member(s, _) | Callable::Ctor(s, _)) = c;
        self.is_foreign(self.res.symbol(*s).module)
    }

    fn callable_name(&self, c: &Callable) -> String {
        match c {
            Callable::Fn(s) | Callable::Ctor(s, _) => self.symbol_name(*s),
            Callable::Member(s, name) => format!("{}::{name}", self.symbol_name(*s)),
        }
    }

    fn written(&self) -> &Written {
        self.written.get_or_init(|| Written::new(self))
    }

    /// `name`, of the module `m`, as the project would write it: `rl::Window`, or `name` for one of
    /// its own or of `std`'s.
    fn in_module(&self, m: ModuleId, name: &str) -> String {
        match self.written().modules.get(&m) {
            Some((_, path)) if !path.is_empty() => format!("{path}::{name}"),
            _ => name.to_owned(),
        }
    }

    /// A declaration as the project would write it, with the C++ namespaces or the submodule of
    /// `std` it is in.
    fn symbol_name(&self, s: SymbolId) -> String {
        let sym = self.res.symbol(s);
        let name = dz_resolve::shown(&sym.name);
        match self.written().outer.get(&s) {
            Some(outer) => format!("{}::{name}", self.symbol_name(*outer)),
            None => self.in_module(sym.module, name),
        }
    }

    /// What `r` names, as the project would write it, and the module it is of. Nothing for a
    /// local.
    fn thing(&self, r: &Ref<'a>) -> Option<(ModuleId, String)> {
        let s = match r {
            Ref::Local(..) | Ref::LoopField(..) => return None,
            Ref::Symbol(s) | Ref::Ctor(s, _) | Ref::Method(s, _) => *s,
            Ref::Field(s, _) | Ref::VariantField(s, ..) | Ref::Variant(s, _) => *s,
        };
        let owner = self.symbol_name(s);
        let name = match r {
            Ref::Symbol(_) | Ref::Ctor(..) => owner,
            Ref::VariantField(s, v, _) => {
                let variant = self.name(&Ref::Variant(*s, *v))?;
                format!("{owner}::{variant}::{}", self.name(r)?)
            }
            _ => format!("{owner}::{}", base_name(&self.name(r)?)),
        };
        Some((self.res.symbol(s).module, name))
    }

    /// Every name in the project's own files that is for something of another module's.
    fn named_in_project(&self, root: ModuleId) -> Vec<(ModuleId, Use)> {
        let mut out = Vec::new();
        for f in self.a.files.get(&root).into_iter().flatten() {
            let file = f.file;
            let text = self.a.map.get(file).text();
            let tokens = dz_lex::lex(file, text).tokens;
            for i in (0..tokens.len()).filter(|i| is_name(tokens[*i].kind)) {
                let Some(Target::Ref(r)) = self.target_at(file, &tokens, text, i) else { continue };
                let Some((m, thing)) = self.thing(&r).filter(|(m, _)| *m != root) else { continue };
                out.push((m, Use { thing, file, span: tokens[i].span }));
            }
        }
        // A macro leaves no name in the code it became.
        for e in &self.a.expansions {
            let (Some(from), Some(m)) = (
                self.res.file_module.get(&e.file).copied(),
                self.res.file_module.get(&e.def_file).copied(),
            ) else {
                continue;
            };
            if from == root && m != root {
                let thing = self.in_module(m, &format!("{}!", e.name));
                out.push((m, Use { thing, file: e.file, span: e.name_span }));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A native `std` gains is sorted when it is written, or a program that reaches it would be
    /// said to touch nothing.
    #[test]
    fn every_native_is_sorted() {
        let mut natives = 0;
        for (path, text) in dz_project::STD_SOURCES {
            for line in text.lines() {
                let Some(rest) = line.trim_start().strip_prefix("extern fn ") else { continue };
                let name = rest.split(['(', '<']).next().unwrap();
                assert!(native(name).is_some(), "`{name}` in {path} is not in `uses::native`");
                natives += 1;
            }
        }
        assert!(natives > 80, "{natives}");
    }
}
