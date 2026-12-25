//! `dz bind` (T-0679, D-0173): the first draft of a binding for a C library, written from its
//! header as the project imports it.
//!
//! A binding is a Dazzle module that wraps the library once, so programs call it and not the
//! library (spec §15.2). The draft is a function for each of the header's. What the types show
//! is safe is a plain call: numbers, enums and structs of those, and text the library does not
//! keep. The rest is set apart under `#[review("…")]`, which a program cannot call (DZ0327)
//! and which checking the binding lists (DZ0328), so nothing generated looks finished when it
//! is not. Names never decide; they only group what is set apart and suggest.
//!
//! The library's plain structs become the binding's own, converted at each call, so the
//! binding can give them operators and methods (D-0173 point 6). Its enums, constants and the
//! structs that hold a pointer are exported as they are (D-0174).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use dz_check::{FnSig, ItemSig, TypeTable};
use dz_hir::ty::Ty;
use dz_project::ModuleId;
use dz_resolve::{Resolution, SymbolId, SymbolKind};

use crate::project::Loaded;

const USAGE: &str = "usage:
    dz bind <key>                a binding for the C library the project names `<key>`
                                 (`rl = { cpp = \"raylib\" }`), written to `bindings/<key>`

    --path <dir>                 the project that imports the library (default: here)
    --out <dir>                  where to write the binding's module
    --strip-prefix <prefix>      leave the library's prefix off its functions' names, so
                                 `GuiButton` is `gui::button` (`--strip-prefix Gui`)";

pub fn bind(args: &[String]) -> ExitCode {
    let mut key: Option<&str> = None;
    let mut path = ".";
    let mut out: Option<PathBuf> = None;
    let mut strip: Option<String> = None;
    let mut rest = args.iter();
    while let Some(a) = rest.next() {
        match a.as_str() {
            "--path" => match rest.next() {
                Some(p) => path = p,
                None => return usage("`--path` needs a folder"),
            },
            "--out" => match rest.next() {
                Some(p) => out = Some(PathBuf::from(p)),
                None => return usage("`--out` needs a folder"),
            },
            "--strip-prefix" => match rest.next() {
                Some(p) => strip = Some(p.clone()),
                None => return usage("`--strip-prefix` needs the prefix, `Gui`"),
            },
            "--help" | "-h" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            other if other.starts_with("--") => return usage(&format!("unknown option `{other}`")),
            other if key.is_none() => key = Some(other),
            _ => return usage("name one library"),
        }
    }
    let Some(key) = key else { return usage("name the library, by its key in `[dependencies]`") };
    let mut loaded = match Loaded::fetching(path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let Some(root_dir) = loaded.root.clone() else {
        eprintln!("error: no project here: `dz bind` reads a project that imports the library");
        return ExitCode::FAILURE;
    };
    let out = out.unwrap_or_else(|| root_dir.join("bindings").join(key));
    // A first draft names what the library calls by a word Dazzle keeps, so the project is read
    // again with those names in its recipe. A binding written once keeps the ones it has.
    let mut renames = Vec::new();
    if let Some(ws) = loaded.analysis.ws.as_ref() {
        let dep = ws.module(ws.root).deps.iter().find(|d| d.alias == key);
        if let Some(foreign) = dep.and_then(|d| ws.module(d.module).foreign.as_ref()) {
            let recipe = foreign.trust.recipe.clone();
            renames = if out.join("src").exists() {
                let mut had = renames_in(&out, &recipe);
                // What the header no longer has is said of the function that calls it.
                had.retain(|(from, to)| {
                    dz_project::cppimport::Header::clone(&foreign.header).rename(from, to)
                });
                had
            } else {
                unwritable_names(&foreign.header)
            };
            if !renames.is_empty() {
                loaded.analysis = dz_driver::analyse_prepared(
                    &root_dir.join("dazzle.toml"),
                    &|_| None,
                    dz_driver::Mode::Build,
                    &dz_driver::BuildOptions::default(),
                    &mut |ws, _| ws.rename_in_recipe(&recipe, &renames),
                );
            }
        }
    }
    let a = &loaded.analysis;
    let (Some(ws), Some(res), Some(table)) = (&a.ws, &a.resolution, &a.table) else {
        loaded.note_errors();
        eprintln!("error: the project did not check far enough to read its libraries");
        return ExitCode::FAILURE;
    };
    let root = ws.module(ws.root);
    let Some(dep) = root.deps.iter().find(|d| d.alias == key) else {
        eprintln!("error: `{key}` is not a dependency of `{}`", root.name);
        return ExitCode::FAILURE;
    };
    let Some(foreign) = ws.module(dep.module).foreign.as_ref() else {
        eprintln!("error: `{key}` is not a C library: `dz bind` binds a `cpp = \"…\"` dependency");
        return ExitCode::FAILURE;
    };
    let recipe = foreign.trust.recipe.clone();
    // A folder is written in when it is new, or holds this library's binding already: another
    // project's manifest was replaced by the binding's, and nothing was said (T-0847).
    let theirs = out.join("dazzle.toml");
    let own = |p: &Path| p.canonicalize().ok();
    if theirs.exists()
        && (own(&theirs) == own(&root_dir.join("dazzle.toml"))
            || recipe_tables(&theirs, &recipe).is_none())
    {
        eprintln!(
            "error: {} is another project's, not a binding of `{key}`, so it is left as it is\n  \
             = help: give `--out` a folder of its own",
            theirs.display()
        );
        return ExitCode::FAILURE;
    }
    let have = if out.join("src").exists() {
        match read_have(&out) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("error: cannot read the binding in {}: {e}", out.display());
                return ExitCode::FAILURE;
            }
        }
    } else {
        Have::default()
    };
    let Some(recipe_text) = recipe_tables(&root_dir.join("dazzle.toml"), &recipe) else {
        eprintln!(
            "error: `[cpp.libs.{recipe}]` is not in {}",
            root_dir.join("dazzle.toml").display()
        );
        return ExitCode::FAILURE;
    };
    let keeps: HashSet<String> =
        foreign.trust.keeps.clone().unwrap_or_default().into_iter().collect();
    let docs: HashMap<&str, &str> =
        foreign.header.decls.iter().map(|d| (d.name.as_str(), d.docs.as_str())).collect();
    let opaque: HashSet<&str> = foreign
        .header
        .decls
        .iter()
        .filter(|d| {
            matches!(
                d.kind,
                dz_project::cppimport::DeclKind::Struct { opaque: true, .. }
                    | dz_project::cppimport::DeclKind::Struct { is_union: true, .. }
            )
        })
        .map(|d| d.name.as_str())
        .collect();
    let decls: HashMap<&str, &dz_project::cppimport::Decl> =
        foreign.header.decls.iter().map(|d| (d.name.as_str(), d)).collect();
    let mut g = Gen {
        decls,
        res,
        table,
        module: dep.module,
        keeps,
        docs,
        fn_types: Vec::new(),
        opaque,
        va_list_forms: foreign
            .header
            .skipped
            .iter()
            .filter(|s| s.scope.is_empty() && s.split().0.is_none() && s.reason.contains("va_list"))
            .filter(|s| !s.reason.starts_with(dz_project::cppimport::TYPEDEF))
            .map(|s| s.name.clone())
            .collect(),
        skipped: foreign.header.skipped.iter().map(|s| s.name.as_str()).collect(),
        vouched: foreign.trust.keeps.is_some(),
        thread_safe: foreign.trust.thread_safe.clone(),
        own: BTreeMap::new(),
        elsewhere: HashSet::new(),
        theirs: HashMap::new(),
        theirs_owned: HashMap::new(),
        their_deps: Vec::new(),
        strip,
        plain_memo: HashMap::new(),
        map: &a.map,
        have: Have::default(),
        spelt_as: HashMap::new(),
    };
    if let Err(e) = std::fs::create_dir_all(&out) {
        eprintln!("error: cannot write {}: {e}", out.display());
        return ExitCode::FAILURE;
    }
    their_types(&mut g, ws, &root_dir, foreign, dep.module);
    // A binding the project reaches by `path` is reached from where this one is written.
    let deps: Vec<String> = g.their_deps.iter().map(|l| repath(l, &root_dir, &out)).collect();
    g.their_deps = deps;
    // And each recipe it `uses`, whose headers its sources include (spec §15.1): ImGui's
    // SDL3 backend builds against SDL's.
    let mut recipe_text = rooted(&recipe_text, &root_dir, &out);
    if !renames.is_empty() {
        recipe_text = with_renames(&recipe_text, &recipe, &renames);
    }
    let mut todo = uses(&recipe_text);
    let mut seen: HashSet<String> = HashSet::from([recipe.clone()]);
    while let Some(used) = todo.pop() {
        if !seen.insert(used.clone()) {
            continue;
        }
        if let Some(text) = recipe_tables(&root_dir.join("dazzle.toml"), &used) {
            let text = rooted(&text, &root_dir, &out);
            todo.extend(uses(&text));
            recipe_text.push('\n');
            recipe_text.push_str(&text);
        }
    }
    g.have = have;
    let binding = g.generate(key, &recipe, &recipe_text);
    if g.have.again {
        return again(&g, &out, &binding);
    }
    if let Err(e) = write_binding(&out, key, &binding) {
        eprintln!("error: cannot write {}: {e}", out.display());
        return ExitCode::FAILURE;
    }
    format(&out);
    println!(
        "wrote {}: {} functions, {} of them awaiting review, and {} types of its own",
        out.display(),
        binding.functions,
        binding.reviews,
        binding.types
    );
    if !renames.is_empty() {
        let names: Vec<String> = renames.iter().map(|(n, to)| format!("`{n}` as `{to}`")).collect();
        println!(
            "renamed in its manifest, since each is a word Dazzle keeps (spec §2.7) or a type's \
             name too (spec §15.2): {}",
            names.join(", ")
        );
    }
    println!(
        "next: `dz check {}` lists each function awaiting review. To use it, depend on it \
         (`{key} = {{ path = \"…\" }}`) in place of `{key} = {{ cpp = \"{recipe}\" }}`, and \
         remove `[cpp.libs.{recipe}]`, which the binding now carries.",
        out.display()
    );
    ExitCode::SUCCESS
}

/// What another binding of the project already has (D-0173): a header another import reads,
/// `raylib.h` under `raygui.h`, is that import's, so its declarations are left out here, and
/// a type of it is spelt as the binding over that import spells it: `rl::Rectangle`, the
/// raylib binding's copy, converted field by field; `rl::Texture`, which it exports as it
/// is; or `rl::Font`, which it owns, set apart.
fn their_types(
    g: &mut Gen,
    ws: &dz_project::Workspace,
    root_dir: &Path,
    foreign: &dz_project::Foreign,
    this: ModuleId,
) {
    // The headers a binding the project depends on reads: one the project imports itself,
    // beside this one, is not another binding's, and its declarations stay here.
    let mut files: HashSet<PathBuf> = HashSet::new();
    let mut imports: HashSet<ModuleId> = HashSet::new();
    let root = ws.module(ws.root);
    for d in root.deps.iter().filter(|d| !d.implicit && d.module != ws.prelude) {
        if ws.module(d.module).foreign.is_some() {
            continue;
        }
        for m in ws.reachable(d.module) {
            if let Some(f) = ws.module(m).foreign.as_ref().filter(|_| m != this) {
                imports.insert(m);
                files.extend(f.header.files.iter().map(|p| p.canonicalize().unwrap_or(p.clone())));
            }
        }
    }
    let header = &foreign.header;
    for d in &header.decls {
        let file = header.files.get(d.loc.file as usize);
        if file.is_some_and(|f| files.contains(&f.canonicalize().unwrap_or(f.clone()))) {
            g.elsewhere.insert(d.name.clone());
        }
    }
    if g.elsewhere.is_empty() {
        return;
    }
    // The bindings among the project's dependencies: Dazzle modules, not imports.
    let bindings: Vec<(&str, ModuleId)> = root
        .deps
        .iter()
        .filter(|d| !d.implicit && d.module != ws.prelude)
        .filter(|d| ws.module(d.module).foreign.is_none())
        .map(|d| (d.alias.as_str(), d.module))
        .collect();
    let manifest = std::fs::read_to_string(root_dir.join("dazzle.toml")).unwrap_or_default();
    let mut used: HashSet<&str> = HashSet::new();
    // A type both imports declare is one symbol, the import's whose own header defines it
    // (`dz_resolve`'s `unify_foreign_types`): `Rectangle` is the raylib binding's import's.
    let syms: Vec<SymbolId> = (0..g.res.symbols.len() as u32)
        .map(SymbolId)
        .filter(|s| {
            let at = g.res.symbol(*s).module;
            (at == this || imports.contains(&at)) && g.elsewhere.contains(g.name(*s))
        })
        .collect();
    for s in syms {
        let name = g.name(s).to_owned();
        for &(alias, b) in &bindings {
            let Some(t) = g.res.lookup(b, &name) else { continue };
            let path = format!("{alias}::{name}");
            if t == s {
                g.theirs.insert(s, path);
            } else if g.res.symbol(t).module == b && g.res.symbol(t).kind == SymbolKind::Struct {
                // A copy of the library's struct whose fields are all public, named as the
                // library's are, is converted here as its own binding converts it.
                let fields = |x: SymbolId| match g.table.get(x) {
                    Some(ItemSig::Struct(sig)) => Some(sig.fields.clone()),
                    _ => None,
                };
                let copy = match (fields(t), fields(s)) {
                    (Some(theirs), Some(ours)) => {
                        theirs.len() == ours.len()
                            && theirs.iter().zip(&ours).all(|(a, b)| {
                                a.vis == dz_ast::Vis::Public && a.name == field_name(&b.name)
                            })
                    }
                    _ => false,
                };
                if copy {
                    g.own.insert(s, path);
                } else {
                    g.theirs_owned.insert(s, path);
                }
            } else {
                continue;
            }
            used.insert(alias);
            break;
        }
    }
    for alias in used {
        if let Some(line) = manifest
            .lines()
            .find(|l| l.strip_prefix(alias).is_some_and(|rest| rest.trim_start().starts_with('=')))
        {
            // Public: their types are in this binding's signatures (no `DZ0311`).
            let line = match line.rfind('}') {
                Some(end) if !line.contains("pub ") && !line.contains("pub=") => {
                    format!("{}, pub = true }}", line[..end].trim_end())
                }
                _ => line.to_owned(),
            };
            g.their_deps.push(line);
        }
    }
}

fn usage(what: &str) -> ExitCode {
    eprintln!("error: {what}\n\n{USAGE}");
    ExitCode::FAILURE
}

/// What `dz bind` writes: the manifest and the one source file.
struct Binding {
    manifest: String,
    source: String,
    functions: usize,
    reviews: usize,
    types: usize,
    /// The names the manifest exports from the library.
    exports: Vec<String>,
}

struct Gen<'a> {
    res: &'a Resolution,
    table: &'a TypeTable,
    module: ModuleId,
    /// The functions the recipe's `keeps` says keep a pointer past the call.
    keeps: HashSet<String>,
    docs: HashMap<&'a str, &'a str>,
    /// The header's declarations by name, for what the checker's types no longer say: that a
    /// C `long` is as wide as the target makes it.
    decls: HashMap<&'a str, &'a dz_project::cppimport::Decl>,
    /// The header's names for function types: a callback is written `LoadFileDataCallback`,
    /// as the header does, and not spelt out.
    fn_types: Vec<(Ty, String)>,
    /// Structs the header declares and never defines, and C unions: no Dazzle copy of either.
    opaque: HashSet<&'a str>,
    /// The free functions the import left out for a `va_list` (D-0111), which a binding says
    /// it does not bind.
    va_list_forms: Vec<String>,
    /// Everything the import left out, for any reason: still the library's. A function a
    /// person bound by hand, `SetTraceLogCallback` through a shim, whose callback takes a
    /// `va_list`, is not gone when the import cannot read it (T-0714).
    skipped: HashSet<&'a str>,
    /// The functions that may run on any thread; the rest are `#[main_thread]` (spec §22.5).
    thread_safe: dz_project::ThreadSafe<String>,
    /// The recipe vouched for the library with `keeps`: text and pointers it does not list
    /// are not kept past a call (spec §15.2).
    vouched: bool,
    /// The library's plain structs, which the binding has its own copy of, by symbol.
    own: BTreeMap<SymbolId, String>,
    plain_memo: HashMap<SymbolId, bool>,
    map: &'a dz_span::SourceMap,
    /// What the binding being written again already has; nothing, for a first draft.
    have: Have,
    /// The functions Dazzle would spell alike, `SDL_Log` and `SDL_log` as `sdl_log`, each with
    /// the others: they keep their C names, so neither takes the other's.
    spelt_as: HashMap<String, String>,
    /// Declarations of a header another of the project's imports reads, `raylib.h` under
    /// `raygui.h`: another binding's to bind, so this one leaves them out.
    elsewhere: HashSet<String>,
    /// Their types this binding's functions take, as the binding that has them spells them:
    /// one it exports as the library's, `rl::Texture`, by its path there.
    theirs: HashMap<SymbolId, String>,
    /// Their types a binding made its own and owns, `rl::Font`, whose library value this one
    /// cannot reach: a function taking one is set apart.
    theirs_owned: HashMap<SymbolId, String>,
    /// The dependencies those bindings are, as the project's manifest writes them, for the
    /// binding's own: `rl = { git = "…" }`.
    their_deps: Vec<String>,
    /// `--strip-prefix Gui`: the prefix every function of the library has, which the
    /// binding's name says already, left off: `GuiButton` is `gui::button`.
    strip: Option<String>,
}

/// What a binding has, read from its source: the C functions it calls, by the doc comment
/// each ends with, and the names it declares (T-0682).
#[derive(Default)]
struct Have {
    /// A C function's name, and the declaration its doc comment says it was written from.
    calls: HashMap<String, Option<String>>,
    /// Every name the binding declares at its top level or exports: a type a review made
    /// the binding's own, `Image`, is not exported again.
    names: HashSet<String>,
    /// The library's structs the binding has a type of its own for, by the library's name:
    /// `Vector2` in a binding that kept raylib's, which a rerun keeps rather than drafting
    /// `std`'s `Vec2` for its new functions (T-0751).
    own_types: HashSet<String>,
    again: bool,
}

/// What one parameter or result needs, as the binding writes it.
enum Pass {
    /// As it is: a number, a `bool`, an enum.
    Same(String),
    /// One of the binding's own structs, converted to the library's on the way in.
    Own(String),
    /// Text, `&cstr`, which a literal and a `String` both are.
    Text,
    /// Text the library keeps past the call, `const &cstr`: a literal, which never dies.
    StaticText,
}

impl Gen<'_> {
    fn name(&self, sym: SymbolId) -> &str {
        &self.res.symbol(sym).name
    }

    /// A C++ class with methods of its own, `JPH::Vec3::Length`, which keeps its meaning in
    /// them, and whose storage may not be its fields alone (SIMD): it stays the library's.
    /// Constructors and operators do not count: `ImVec2` is still data.
    fn has_methods(&self, sym: SymbolId) -> bool {
        matches!(
            self.decls.get(self.name(sym)).map(|d| &d.kind),
            Some(dz_project::cppimport::DeclKind::Struct { methods, .. })
                if methods.iter().any(|m| !m.is_ctor && m.op.is_none())
        )
    }

    /// A function's name as Dazzle spells it, `GuiButton` as `button` under `--strip-prefix
    /// Gui`: a name that would be nothing, or begin with a digit, keeps the prefix.
    fn spelt(&self, c_name: &str) -> String {
        let rest = self
            .strip
            .as_deref()
            .and_then(|p| c_name.strip_prefix(p))
            .map(|r| r.trim_start_matches('_'))
            .filter(|r| r.chars().next().is_some_and(|c| c.is_ascii_alphabetic()));
        field_name(&snake(rest.unwrap_or(c_name)))
    }

    /// A library declaration by its path, `JPH::EMotionType` inside a C++ namespace, which is
    /// how the binding exports it and how its own source writes it (D-0174).
    fn path(&self, sym: SymbolId) -> String {
        self.decls
            .get(self.name(sym))
            .map(|d| d.qualified())
            .unwrap_or_else(|| self.name(sym).to_owned())
    }

    /// Plain data, which may be copied into C and back with nothing to free: numbers,
    /// `bool`, enums, fixed arrays of those, and structs of those (D-0173 point 2).
    fn plain(&mut self, t: &Ty) -> bool {
        match t {
            Ty::Bool | Ty::Char | Ty::Int(_) | Ty::Float(_) => true,
            Ty::Array { elem, .. } => self.plain(elem),
            Ty::Named { sym, args } if args.is_empty() => self.plain_named(*sym),
            _ => false,
        }
    }

    fn plain_named(&mut self, sym: SymbolId) -> bool {
        if let Some(p) = self.plain_memo.get(&sym) {
            return *p;
        }
        // A cycle is through a pointer, which is not plain, so this is never read as true.
        self.plain_memo.insert(sym, false);
        let p = match self.table.get(sym) {
            Some(ItemSig::Enum { .. }) => true,
            Some(ItemSig::Struct(s)) => {
                !self.opaque.contains(self.name(sym))
                    && !s.fields.is_empty()
                    && s.fields.clone().iter().all(|f| self.plain(&f.ty))
            }
            _ => false,
        };
        self.plain_memo.insert(sym, p);
        p
    }

    /// A plain struct the binding copies: every field plain, and none an array of structs,
    /// which a conversion would have to walk.
    fn copied(&mut self, sym: SymbolId) -> bool {
        let Some(ItemSig::Struct(s)) = self.table.get(sym) else { return false };
        let fields = s.fields.clone();
        // Neither its name nor its fields can be written to convert one.
        if !writable(self.name(sym)) || fields.iter().any(|f| !writable(&f.name)) {
            return false;
        }
        // A `long` field is another width on another target, which one copy cannot be.
        if let Some(dz_project::cppimport::DeclKind::Struct { fields, .. }) =
            self.decls.get(self.name(sym)).map(|d| &d.kind)
        {
            if fields.iter().any(|f| varies(&f.ty)) {
                return false;
            }
            if self.has_methods(sym) {
                return false;
            }
        }
        // A C++ struct only a constructor builds is copied only through one that takes its
        // fields, in order: `ImVec2(float x, float y)`.
        if let Some(ItemSig::Struct(s)) = self.table.get(sym) {
            if s.ctor_only
                && !s.ctors.iter().any(|c| {
                    c.params.len() == fields.len()
                        && c.params.iter().zip(&fields).all(|(p, f)| p.ty == f.ty)
                })
            {
                return false;
            }
        }
        // A struct holding a C array is exported as it is rather than copied: such structs are
        // large, or hold text the binding would have to read.
        self.plain_named(sym) && !fields.iter().any(|f| matches!(f.ty, Ty::Array { .. }))
    }

    /// `std`'s type for a copied struct that is only a vector, which the binding writes in its
    /// place (spec §15.2, D-0173 point 6, T-0751): two to four fields of one type, `f32` or
    /// `i32`, named `x, y`, `x, y, z` or `x, y, z, w` in that order, and no bit-field.
    /// `SDL_FPoint` is a `Vec2`, `ImVec2` a `Vec2`, a struct called a quaternion a `Quat`.
    /// Anything else, `r, g, b, a` or `w, h` or four `i32`s, stays the binding's own.
    ///
    /// The shape is enough because a value crosses converted field by field, at each call,
    /// which holds whatever the library's alignment or padding: a `Vector4` aligned to 16 is
    /// still a `Vec4` here. Only a pointer to many, handed to C uncopied, needs the layouts
    /// to agree, and that the draft leaves to a review and a test of the binding's own.
    fn std_vector(&self, sym: SymbolId) -> Option<&'static str> {
        use dz_hir::ty::{FloatTy, IntTy};
        let Some(ItemSig::Struct(s)) = self.table.get(sym) else { return None };
        let names = ["x", "y", "z", "w"];
        let n = s.fields.len();
        if !(2..=4).contains(&n) || s.fields.iter().zip(names).any(|(f, want)| f.name != want) {
            return None;
        }
        let first = &s.fields[0].ty;
        if s.fields.iter().any(|f| f.ty != *first) {
            return None;
        }
        if let Some(dz_project::cppimport::DeclKind::Struct { fields, .. }) =
            self.decls.get(self.name(sym)).map(|d| &d.kind)
        {
            if fields.iter().any(|f| f.bitfield) {
                return None;
            }
        }
        let quat = self.name(sym).to_ascii_lowercase().contains("quat");
        match (first, n) {
            (Ty::Float(FloatTy::F32), 4) if quat => Some("Quat"),
            (Ty::Float(FloatTy::F32), 2) => Some("Vec2"),
            (Ty::Float(FloatTy::F32), 3) => Some("Vec3"),
            (Ty::Float(FloatTy::F32), 4) => Some("Vec4"),
            (Ty::Int(IntTy::I32), 2) => Some("Vec2i"),
            (Ty::Int(IntTy::I32), 3) => Some("Vec3i"),
            _ => None,
        }
    }

    /// Whether the binding writes `sym` as `std`'s vector, so declares no type for it.
    fn is_std(&self, sym: SymbolId) -> bool {
        self.std_vector(sym).is_some_and(|v| self.own.get(&sym).is_some_and(|n| n == v))
    }

    /// How a value of `t` crosses, or why it cannot be shown to be safe.
    fn pass(&mut self, t: &Ty, keeps: bool) -> Result<Pass, String> {
        match t {
            Ty::Bool | Ty::Char | Ty::Int(_) | Ty::Float(_) => {
                Ok(Pass::Same(dz_check::type_name(self.res, t)))
            }
            Ty::Named { sym, .. } if self.own.contains_key(sym) => {
                Ok(Pass::Own(self.own[sym].clone()))
            }
            // Another binding's export, `rl::KeyboardKey`: an enum crosses as it is, and
            // anything else is what it would be here, a struct that holds a pointer.
            Ty::Named { sym, .. } if self.theirs.contains_key(sym) => {
                if matches!(self.table.get(*sym), Some(ItemSig::Enum { .. })) {
                    Ok(Pass::Same(self.theirs[sym].clone()))
                } else {
                    Err(format!(
                        "`{}` holds a pointer: who frees what it points at, and when?",
                        self.theirs[sym]
                    ))
                }
            }
            Ty::Named { sym, .. } if self.theirs_owned.contains_key(sym) => Err(format!(
                "`{0}` is its binding's own and holds the library's value where this one cannot \
                 reach it: give `{0}` a way to lend it, or leave this function to that binding",
                self.theirs_owned[sym]
            )),
            Ty::Named { sym, .. } if matches!(self.table.get(*sym), Some(ItemSig::Enum { .. })) => {
                Ok(Pass::Same(self.path(*sym)))
            }
            Ty::RawCStr if keeps => Ok(Pass::StaticText),
            Ty::RawCStr if !self.vouched => Err("may keep the text past the call, and the \
                 recipe has no `keeps` to say it does not"
                .to_owned()),
            Ty::RawCStr => Ok(Pass::Text),
            Ty::Named { sym, .. } if self.has_methods(*sym) => Err(format!(
                "`{}` is a C++ class with methods, crossing by value: is a copy of it the same \
                 value, and does Dazzle need its methods?",
                self.path(*sym)
            )),
            Ty::Named { sym, .. } => Err(format!(
                "`{}` holds a pointer: who frees what it points at, and when?",
                self.path(*sym)
            )),
            // To `std`'s vector: many of them go to C uncopied only where the binding's own
            // test holds the layouts alike, as the value's conversion does not need (T-0751).
            Ty::Ptr { inner, .. } if matches!(&**inner, Ty::Named { sym, .. } if self.is_std(*sym)) =>
            {
                let Ty::Named { sym, .. } = &**inner else { unreachable!() };
                Err(format!(
                    "a pointer to `{0}`, here `{1}`: to one, or to how many? Does the library \
                     keep it? Many `{1}` go to C uncopied only once a test of the binding holds \
                     `sizeof`, `alignof` and a value read back alike for both",
                    self.name(*sym),
                    self.own[sym]
                ))
            }
            Ty::Ptr { inner, .. } => Err(format!(
                "a pointer to `{}`: to one, or to how many? Does the library keep it?",
                self.shown(inner)
            )),
            Ty::Fn { .. } | Ty::Optional(_) => {
                Err("a callback: on which thread is it called, and for how long \
                 is it kept?"
                    .to_owned())
            }
            // A pointer the recipe's `spans` pairs with its length is a slice: the call gives
            // C its address and its length, so a library that keeps neither reads and writes
            // inside it (spec §15.1).
            Ty::Slice { elem, .. } if is_scalar(elem) && self.vouched && !keeps => {
                Ok(Pass::Same(self.shown(t)))
            }
            other => Err(format!("`{}` is not plain data", self.shown(other))),
        }
    }

    /// A function type the header gives no name, returning a pointer: Dazzle writes one only
    /// with an `in` saying where it points (spec §6.7), which the header does not say.
    fn unspellable(&self, t: &Ty) -> bool {
        if self.fn_types.iter().any(|(f, _)| f == t) {
            return false;
        }
        let t = match t {
            Ty::Optional(inner) => inner,
            t => t,
        };
        match t {
            Ty::Fn { ret, .. } => {
                !self.fn_types.iter().any(|(f, _)| f == t)
                    && matches!(
                        &**ret,
                        Ty::Ptr { .. } | Ty::RawCStr | Ty::Ref { .. } | Ty::Optional(_)
                    )
            }
            _ => false,
        }
    }

    /// A type the compiler declares, `__va_list_tag`, anywhere in `t`.
    fn internal(&self, t: &Ty) -> bool {
        match t {
            Ty::Named { sym, .. } => self.name(*sym).starts_with("__"),
            Ty::Ptr { inner, .. } | Ty::Ref { inner, .. } | Ty::Optional(inner) => {
                self.internal(inner)
            }
            Ty::Array { elem, .. } | Ty::Slice { elem, .. } => self.internal(elem),
            _ => false,
        }
    }

    /// A type whose name is a word Dazzle keeps, `match`, anywhere in `t`: no source can write
    /// it (T-0971).
    fn unwritable(&self, t: &Ty) -> bool {
        match t {
            Ty::Named { sym, .. } => !writable(&self.path(*sym)),
            Ty::Ptr { inner, .. } | Ty::Ref { inner, .. } | Ty::Optional(inner) => {
                self.unwritable(inner)
            }
            Ty::Array { elem, .. } | Ty::Slice { elem, .. } => self.unwritable(elem),
            _ => false,
        }
    }

    /// A type as the binding's own source writes it: its own structs by their names, the
    /// library's exported ones bare, which an export is in the module's own files (D-0174).
    fn shown(&self, t: &Ty) -> String {
        // A callback by the header's name for its type, `LoadFileDataCallback`, as a
        // parameter or a result: spelt out, a function type that returns a pointer would
        // have to say where it points (spec §6.7), which the header does not.
        if let Some((_, alias)) = self.fn_types.iter().find(|(f, _)| f == t) {
            return alias.clone();
        }
        match t {
            // The compiler's own, `__va_list_tag`, is not exported: the library's name for it.
            Ty::Named { sym, .. } if self.name(*sym).starts_with("__") => {
                format!("native::{}", self.name(*sym))
            }
            Ty::Named { sym, .. } if self.own.contains_key(sym) => self.own[sym].clone(),
            Ty::Named { sym, .. } if self.theirs.contains_key(sym) => self.theirs[sym].clone(),
            Ty::Named { sym, .. } if self.theirs_owned.contains_key(sym) => {
                self.theirs_owned[sym].clone()
            }
            Ty::Named { sym, .. } => self.path(*sym),
            Ty::Ptr { mutable, inner } => {
                format!("^{}{}", if *mutable { "mut " } else { "" }, self.shown(inner))
            }
            Ty::Array { len, elem } => format!("[{len}]{}", self.shown(elem)),
            Ty::Ref { mutable, inner } => {
                format!("&{}{}", if *mutable { "mut " } else { "" }, self.shown(inner))
            }
            // Borrowed, as Dazzle writes a slice: `&mut []i32` (spec §5.3).
            Ty::Slice { mutable, elem } => {
                format!("&{}[]{}", if *mutable { "mut " } else { "" }, self.shown(elem))
            }
            Ty::Optional(inner) => format!("{}?", self.shown(inner)),
            Ty::RawCStr => "^cstr".to_owned(),
            Ty::Void => "void".to_owned(),
            other => dz_check::type_name(self.res, other),
        }
    }

    fn generate(&mut self, key: &str, recipe: &str, recipe_text: &str) -> Binding {
        // The header's declarations, in its order, and another binding's copies, whose
        // conversions are this one's: a type both imports declare is the other import's
        // symbol (`their_types`).
        let mut syms: Vec<SymbolId> = (0..self.res.symbols.len() as u32)
            .map(SymbolId)
            .filter(|s| self.res.symbol(*s).module == self.module || self.own.contains_key(s))
            .collect();
        syms.sort_by_key(|s| self.res.symbol(*s).span.start);
        for &s in &syms {
            // A callback's name. A number's is not looked for: `u32` may be any of a header's,
            // and the one a parameter was written with is not known here (D-0239).
            if let Some(ItemSig::TypeAlias(t @ Ty::Optional(_))) = self.table.get(s) {
                // By its path, `n::Inner` in a C++ namespace, which is how it is exported.
                let path = self.path(s);
                if writable(&path) {
                    self.fn_types.push((t.clone(), path));
                }
            }
        }
        for &s in &syms {
            let here = !self.elsewhere.contains(self.name(s));
            if here && self.res.symbol(s).kind == SymbolKind::Struct && self.copied(s) {
                // `std`'s vector, unless the binding already has a type of its own for it,
                // which a rerun keeps (T-0751).
                let name = match self.std_vector(s) {
                    Some(v) if !self.have.own_types.contains(self.name(s)) => v.to_owned(),
                    _ => self.name(s).to_owned(),
                };
                self.own.insert(s, name);
            }
        }
        let mut exports: Vec<String> = Vec::new();
        let mut src = String::new();
        if self.have.again {
            let _ = writeln!(
                src,
                "// What `{recipe}`'s header has that the binding did not, which `dz bind` \
                 added when it was\n// run again (T-0682): review it as the first draft was, \
                 and move each where it belongs.\n"
            );
        } else {
            let _ = writeln!(
                src,
                "// The binding for `{recipe}`, as `dz bind` first wrote it (D-0173). Programs \
                 depend on this\n// module, and it on the library. A function under \
                 `#[review]` cannot be called until a\n// person has decided what its text \
                 asks, made it safe and removed the marker; `dz check`\n// on this module \
                 lists every one still to do.\n"
            );
        }
        // Types: the binding's own copies, and what is exported as it is.
        let mut types = 0;
        let mut consts = String::new();
        // Their conversions, kept aside until the functions show which are called.
        let mut theirs: Vec<(String, String, String)> = Vec::new();
        const THEIRS: &str = "\u{0}theirs\u{0}";
        // What no Dazzle source can name.
        let mut unnamed: Vec<String> = Vec::new();
        for &s in &syms {
            let sym = self.res.symbol(s);
            match sym.kind {
                _ if self.have.names.contains(&sym.name) => {}
                // Another binding's copy: only the conversions are this one's.
                SymbolKind::Struct if self.elsewhere.contains(&sym.name) => {
                    if self.own.contains_key(&s) {
                        if theirs.is_empty() {
                            src.push_str(THEIRS);
                        }
                        let mut text = String::new();
                        self.own_struct(&mut text, s);
                        theirs.push((snake(&sym.name), self.own[&s].clone(), text));
                    }
                }
                _ if self.elsewhere.contains(&sym.name) => {}
                SymbolKind::Fn => {}
                _ if !writable(&self.path(s)) => unnamed.push(self.path(s)),
                SymbolKind::Struct if self.own.contains_key(&s) => {
                    types += 1;
                    self.own_struct(&mut src, s);
                }
                // The compiler's own names, `__va_list_tag`, are no part of the library.
                _ if sym.name.starts_with("__") => {}
                // A value that is a function, `#define GetMouseRay GetScreenToWorldRay`, would
                // call the library past the binding: its function is the binding's to wrap.
                SymbolKind::Const | SymbolKind::Static if self.is_function_value(s) => {}
                SymbolKind::Const => match self.own_const(s) {
                    Some(text) => consts.push_str(&text),
                    None => exports.push(self.path(s)),
                },
                SymbolKind::Struct
                | SymbolKind::Union
                | SymbolKind::Enum
                | SymbolKind::Static
                | SymbolKind::TypeAlias => exports.push(self.path(s)),
                _ => {}
            }
        }
        src.push_str(&consts);
        // A header's second names for a type, `Texture2D` for `Texture`, follow it: exported
        // with an exported type, and left for a copied one, whose functions name it once.
        if let Some(scope) = self.res.scopes.get(&self.module) {
            let mut aliases: Vec<(&String, &SymbolId)> = scope
                .items
                .iter()
                .filter(|(n, s)| **n != self.res.symbol(**s).name && !self.own.contains_key(s))
                .filter(|(n, s)| {
                    !self.elsewhere.contains(n.as_str())
                        && !self.elsewhere.contains(&self.res.symbol(**s).name)
                })
                .filter(|(_, s)| {
                    matches!(
                        self.res.symbol(**s).kind,
                        SymbolKind::Struct | SymbolKind::Enum | SymbolKind::Union
                    )
                })
                .collect();
            aliases.sort();
            exports.extend(
                aliases
                    .into_iter()
                    .map(|(n, _)| n.clone())
                    .filter(|n| !self.have.names.contains(n) && writable(n)),
            );
        }
        // Functions: the plain calls first, then what is set apart, by the type it touches.
        let mut plain = String::new();
        let mut apart: BTreeMap<String, String> = BTreeMap::new();
        let (mut functions, mut reviews) = (0, 0);
        let mut spelt: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for &s in &syms {
            if self.res.symbol(s).kind == SymbolKind::Fn && !self.elsewhere.contains(self.name(s)) {
                let c = self.name(s).to_owned();
                let alike = spelt.entry(self.spelt(&c)).or_default();
                if !alike.contains(&c) {
                    alike.push(c);
                }
            }
        }
        for alike in spelt.values().filter(|a| a.len() > 1) {
            for c in alike {
                let others: Vec<String> =
                    alike.iter().filter(|o| *o != c).map(|o| format!("`{o}`")).collect();
                self.spelt_as.insert(c.clone(), others.join(", "));
            }
        }
        let mut overloads: HashMap<String, Result<String, (String, String)>> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        let mut unbound: Vec<String> = Vec::new();
        for &s in &syms {
            // Another binding's function, `DrawText` under `raygui.h`, is not this one's.
            if self.res.symbol(s).kind != SymbolKind::Fn || self.elsewhere.contains(self.name(s)) {
                continue;
            }
            let Some(ItemSig::Fn(sig)) = self.table.get(s) else { continue };
            if self.have.calls.contains_key(self.name(s)) {
                continue;
            }
            let sig = sig.clone();
            let name = self.name(s).to_owned();
            // `ma_log_postv(…, va_list args)`: Dazzle cannot make a `va_list`, and its type
            // is the compiler's, which no program can name.
            if sig.params.iter().any(|p| self.internal(&p.ty)) {
                unbound.push(name);
                continue;
            }
            if !writable(&self.path(s))
                || sig.params.iter().any(|p| self.unwritable(&p.ty))
                || self.unwritable(&sig.ret)
            {
                unnamed.push(self.path(s));
                continue;
            }
            let made = self.function(s, &sig);
            // A C++ header's overloads, `sapp_run(const sapp_desc&)` beside the C
            // `sapp_run(const sapp_desc*)`, are one name, and Dazzle has no overloading: the
            // binding takes the first the types show safe, else the first.
            match overloads.get(&name) {
                Some(Ok(_)) => continue,
                Some(Err(_)) if made.is_err() => continue,
                _ => {}
            }
            if overloads.insert(name.clone(), made).is_none() {
                order.push(name);
            }
        }
        for name in &order {
            functions += 1;
            match overloads.remove(name).unwrap() {
                Ok(text) => plain.push_str(&text),
                Err((group, text)) => {
                    reviews += 1;
                    apart.entry(group).or_default().push_str(&text);
                }
            }
        }
        src.push_str(&plain);
        // The import leaves a `va_list` form out on every target (D-0111); where it did not,
        // the compiler's `__va_list_tag` above caught it.
        for name in &self.va_list_forms {
            if !self.elsewhere.contains(name)
                && !unbound.contains(name)
                && !self.have.calls.contains_key(name)
            {
                unbound.push(name.clone());
            }
        }
        if !unbound.is_empty() {
            // In order, so the draft is the same on every system: x86-64 Linux's `va_list` is
            // the compiler's `__va_list_tag`, which the import keeps for this loop to catch,
            // and elsewhere it is a pointer the import leaves out, so the two lists meet in
            // another order.
            unbound.sort();
            let names: Vec<String> = unbound.iter().map(|n| format!("`{n}`")).collect();
            let _ = writeln!(
                src,
                "\n// Not bound: {}, which take{} a `va_list`. Dazzle cannot make one; call the \
                 `...`\n// form, where the header has one.",
                names.join(", "),
                if names.len() == 1 { "s" } else { "" }
            );
        }
        if !unnamed.is_empty() && !self.have.again {
            unnamed.sort();
            unnamed.dedup();
            let names: Vec<String> = unnamed.iter().map(|n| format!("`{n}`")).collect();
            let _ = writeln!(
                src,
                "\n// Not bound, since a name in them is a word Dazzle keeps (spec §2.7), which no \
                 Dazzle source\n// can write: {}. Reach them through\n// functions and types of \
                 other names, in a C file among the recipe's `sources`.",
                names.join(", ")
            );
        }
        if !apart.is_empty() {
            src.push_str(
                "\n// --- Awaiting review ------------------------------------------------\n\
                 //\n\
                 // What the types alone cannot show to be safe, grouped by the type each \
                 touches. Each\n// body is the call it would make, kept as a comment until \
                 the review writes it.\n",
            );
            for (group, text) in &apart {
                let _ = writeln!(src, "\n// --- {group}\n");
                src.push_str(text);
            }
        }
        // Only the conversions of a type the binding names, `rl::Vector2` in `scroll: ^mut
        // rl::Vector2`, which its review will call, or that another kept one calls: raygui
        // takes four of raylib's copies, not all twenty.
        let mut kept = vec![false; theirs.len()];
        loop {
            let mut more = false;
            for i in 0..theirs.len() {
                let (name, path, _) = &theirs[i];
                let called = |t: &str| {
                    t.contains(&format!("{name}_to_c(")) || t.contains(&format!("{name}_from_c("))
                };
                let named = src.match_indices(path.as_str()).any(|(at, _)| {
                    !src[at + path.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_')
                });
                let by_kept = theirs.iter().zip(&kept).any(|((_, _, t), k)| *k && called(t));
                if !kept[i] && (named || by_kept) {
                    kept[i] = true;
                    more = true;
                }
            }
            if !more {
                break;
            }
        }
        let text: String = theirs
            .iter()
            .zip(&kept)
            .filter(|(_, k)| **k)
            .map(|((_, _, t), _)| t.as_str())
            .collect();
        src = src.replacen(THEIRS, &text, 1);
        exports.dedup();
        let exports_added = exports.clone();
        // Wrapped as `dz fmt` would wrap a list, one line of names under another.
        let mut list = String::new();
        let mut line = String::new();
        for e in &exports {
            let item = format!("\"{e}\",");
            if !line.is_empty() && line.len() + 1 + item.len() > 92 {
                let _ = writeln!(list, "    {line}");
                line.clear();
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(&item);
        }
        if !line.is_empty() {
            let _ = writeln!(list, "    {line}");
        }
        let manifest = format!(
            "[module]\nname    = \"{key}\"\nversion = \"0.1.0\"\n\
             dazzle  = \"{dazzle}\"    # the oldest Dazzle it is for\nsources = [\"src/**/*.dz\"]\n\n\
             # Written by `dz bind` from `{recipe}`'s header (D-0173). The library is private: \
             programs\n# reach its types and constants through `export`, and its functions \
             through this module's.\n\
             [dependencies]\nstd    = {{ open = true }}\n{their}native = {{ cpp = \"{recipe}\", \
             export = [\n{list}] }}\n\n[build]\noutput = \"static-lib\"\n\n{recipe_text}",
            dazzle = dz_project::compat::Version::this().line(),
            their = self.their_deps.iter().map(|l| format!("{l}\n")).collect::<String>()
        );
        Binding { manifest, source: src, functions, reviews, types, exports: exports_added }
    }

    fn doc_line(&self, out: &mut String, c_name: &str, what: &str) {
        // A function's line records the declaration it was written from, which the review
        // reads and a later `dz bind` compares with the header (T-0682).
        let said = match self.c_signature(c_name) {
            Some(sig) => format!("{what} `{c_name}`: `{sig}`."),
            None => format!("{what} `{c_name}`."),
        };
        let before = self
            .docs
            .get(c_name)
            .and_then(|d| d.lines().map(str::trim).find(|l| !l.is_empty()))
            .map(str::to_owned);
        let first = before.or_else(|| self.trailing_comment(c_name)).unwrap_or_default();
        if first.is_empty() {
            let _ = writeln!(out, "/// {said}");
        } else {
            let _ = writeln!(out, "/// {first}\n///\n/// {said}");
        }
    }

    /// A function's declaration as C writes it, `void DrawText(const char *text, int posX)`.
    fn c_signature(&self, c_name: &str) -> Option<String> {
        let dz_project::cppimport::DeclKind::Fn { params, ret, .. } = &self.decls.get(c_name)?.kind
        else {
            return None;
        };
        let params: Vec<String> = params.iter().map(|p| c_declared(&p.ty, &p.name)).collect();
        let params = if params.is_empty() { "void".to_owned() } else { params.join(", ") };
        Some(format!("{}({params})", c_declared(ret, c_name)))
    }

    /// The comment after a declaration on its own line, `RLAPI void InitWindow(…);  //
    /// Initialize window and OpenGL context`, as raylib writes its documentation.
    fn trailing_comment(&self, c_name: &str) -> Option<String> {
        let symbol =
            self.res.symbols.iter().find(|s| s.module == self.module && s.name == c_name)?;
        let file = self.map.try_get(symbol.file)?;
        let line = file.line_text(file.line_index(symbol.span.start as usize))?;
        let (_, comment) = line.split_once("//")?;
        let comment = comment.trim();
        (!comment.is_empty()).then(|| comment.to_owned())
    }

    /// The binding's own copy of a plain struct, and its two conversions.
    fn own_struct(&mut self, out: &mut String, s: SymbolId) {
        let c_name = self.name(s).to_owned();
        let Some(ItemSig::Struct(sig)) = self.table.get(s) else { return };
        let fields = sig.fields.clone();
        // `rl::Rectangle`, another binding's copy, is declared there: only its conversions
        // are written here.
        let name = self.own[&s].clone();
        // `std`'s vector is declared there, even when the header names its own `Vec2`.
        if name == c_name && !self.is_std(s) {
            self.doc_line(out, &name, "The library's");
            let _ = writeln!(out, "pub struct {name} {{");
            for f in &fields {
                let _ = writeln!(out, "    pub {}: {}", field_name(&f.name), self.shown(&f.ty));
            }
            out.push_str("}\n\n");
        }
        let snake = snake(&c_name);
        // `JPH::Float3` in a C++ namespace.
        let native =
            self.decls.get(c_name.as_str()).map(|d| d.qualified()).unwrap_or(c_name.clone());
        let to: Vec<String> = fields
            .iter()
            .map(|f| {
                format!(
                    "{}: {}",
                    f.name,
                    self.convert(&f.ty, &format!("v.{}", field_name(&f.name)), true)
                )
            })
            .collect();
        let from: Vec<String> = fields
            .iter()
            .map(|f| {
                format!(
                    "{}: {}",
                    field_name(&f.name),
                    self.convert(&f.ty, &format!("v.{}", f.name), false)
                )
            })
            .collect();
        // A C++ struct only a constructor builds, `ImVec2`, is built by the one that takes
        // its fields in order (`copied` makes sure there is one).
        let built = if sig.ctor_only {
            let args: Vec<String> = fields
                .iter()
                .map(|f| self.convert(&f.ty, &format!("v.{}", field_name(&f.name)), true))
                .collect();
            format!("native::{native}({})", args.join(", "))
        } else {
            format!("native::{native}{{ {} }}", to.join(", "))
        };
        // A constructor is a call into C++, on the main thread unless the recipe says not.
        let thread = if sig.ctor_only && !self.thread_safe.covers(&c_name) {
            "#[main_thread]\n"
        } else {
            ""
        };
        let _ = writeln!(
            out,
            "{thread}fn {snake}_to_c(v: {name}) -> native::{native} {{\n    return {built}\n}}\n"
        );
        let _ = writeln!(
            out,
            "fn {snake}_from_c(v: native::{native}) -> {name} {{\n    return {name}{{ {} }}\n}}\n",
            from.join(", ")
        );
    }

    /// A constant or a static whose value is a function: `GetMouseRay`, raylib's old name
    /// for `GetScreenToWorldRay`.
    fn is_function_value(&self, s: SymbolId) -> bool {
        let t = match self.table.get(s) {
            Some(ItemSig::Const(t) | ItemSig::Static(t)) => t,
            _ => return false,
        };
        match t {
            Ty::Fn { .. } => true,
            Ty::Optional(inner) => matches!(**inner, Ty::Fn { .. }),
            _ => false,
        }
    }

    /// A constant whose type is one of the binding's own structs, `RAYWHITE`, written with
    /// its value, which the header's macro gives as `{ 245, 245, 245, 255 }`. `None` when it
    /// is not one, or its value cannot be read: it is exported as it is.
    fn own_const(&self, s: SymbolId) -> Option<String> {
        let Some(ItemSig::Const(Ty::Named { sym: ty, .. })) = self.table.get(s) else {
            return None;
        };
        let ty_name = self.own.get(ty)?;
        let Some(ItemSig::Struct(sig)) = self.table.get(*ty) else { return None };
        let symbol = self.res.symbol(s);
        let file = self.map.try_get(symbol.file)?;
        let line = file.line_text(file.line_index(symbol.span.start as usize))?;
        let open = line.find('{')?;
        let close = open + line[open..].find('}')?;
        let values: Vec<&str> = line[open + 1..close].split(',').map(str::trim).collect();
        let numbers = values.iter().all(|v| !v.is_empty() && v.parse::<f64>().is_ok());
        if !numbers || values.len() != sig.fields.len() {
            return None;
        }
        let fields: Vec<String> = sig
            .fields
            .iter()
            .zip(&values)
            .map(|(f, v)| format!("{}: {v}", field_name(&f.name)))
            .collect();
        let mut out = String::new();
        if let Some(comment) = line[close..].split_once("//").map(|(_, c)| c.trim()) {
            if !comment.is_empty() {
                let _ = writeln!(out, "/// {comment}");
            }
        }
        let _ = writeln!(
            out,
            "pub const {}: {ty_name} = {ty_name}{{ {} }}\n",
            symbol.name,
            fields.join(", ")
        );
        Some(out)
    }

    /// `value` of type `t` converted to the library's (`to_c`) or back.
    fn convert(&self, t: &Ty, value: &str, to_c: bool) -> String {
        match t {
            Ty::Named { sym, .. } if self.own.contains_key(sym) => {
                let way = if to_c { "to_c" } else { "from_c" };
                format!("{}_{way}({value})", snake(self.name(*sym)))
            }
            _ => value.to_owned(),
        }
    }

    /// A function of the binding: `Ok` a plain call, or `Err` the group and the text of one
    /// set apart for review.
    fn function(&mut self, s: SymbolId, sig: &FnSig) -> Result<String, (String, String)> {
        let c_name = self.name(s).to_owned();
        let keeps = self.keeps.contains(&c_name);
        let mut why: Vec<String> = Vec::new();
        let mut hints: Vec<String> = Vec::new();
        let mut group: Option<String> = None;
        let mut params: Vec<String> = Vec::new();
        let mut args: Vec<String> = Vec::new();
        // The parameters a result may point into, which a pointer result names (spec §6.7).
        let mut views: Vec<String> = Vec::new();
        let (c_params, c_ret) = match self.decls.get(c_name.as_str()).map(|d| &d.kind) {
            Some(dz_project::cppimport::DeclKind::Fn { params, ret, .. }) => {
                (params.iter().map(|p| varies(&p.ty)).collect(), varies(ret))
            }
            _ => (Vec::new(), false),
        };
        for (i, p) in sig.params.iter().enumerate() {
            let name = field_name(&snake(&p.name));
            if c_params.get(i).copied().unwrap_or(false) {
                group.get_or_insert_with(|| "long".to_owned());
                why.push(format!(
                    "`{name}`: a C `long`, 32 bits on Windows and the web and 64 elsewhere: \
                     take the narrower, or check that a wider one fits"
                ));
                params.push(format!("{name}: {}", self.shown(&p.ty)));
                args.push(name);
                continue;
            }
            let count = sig.params.get(i + 1).filter(|n| {
                matches!(n.ty, Ty::Int(_))
                    && ["size", "count", "len", "length"]
                        .iter()
                        .any(|w| n.name.to_lowercase().ends_with(w))
            });
            if matches!(p.ty, Ty::Ptr { .. } | Ty::RawCStr | Ty::Slice { .. }) {
                views.push(name.clone());
            }
            if self.unspellable(&p.ty) {
                group.get_or_insert_with(|| "callbacks".to_owned());
                why.push(format!(
                    "`{name}`: a callback, `{}`, which returns a pointer: where does it point, \
                     and on which thread is it called? (held as an address, `^void`, until then)",
                    c_spelling_of(&self.decls, &c_name, i)
                ));
                params.push(format!("{name}: ^void"));
                args.push(name);
                continue;
            }
            match self.pass(&p.ty, keeps) {
                Ok(Pass::Same(t)) => {
                    params.push(format!("{name}: {t}"));
                    args.push(name);
                }
                Ok(Pass::Own(t)) => {
                    params.push(format!("{name}: {t}"));
                    args.push(self.convert(&p.ty, &name, true));
                }
                Ok(Pass::Text) => {
                    params.push(format!("{name}: &cstr"));
                    args.push(name);
                }
                Ok(Pass::StaticText) => {
                    params.push(format!("{name}: const &cstr"));
                    args.push(name);
                }
                Err(reason) => {
                    group.get_or_insert_with(|| self.touches(&p.ty));
                    why.push(format!("`{name}`: {reason}"));
                    if let Ty::Ptr { mutable, inner } = &p.ty {
                        let elem = self.shown(inner);
                        let m = if *mutable { "mut " } else { "" };
                        if let (Some(n), false) = (count, matches!(**inner, Ty::Void)) {
                            hints.push(format!(
                                "if `{}` is how many, take a slice, `[]{m}{elem}`, and pass its \
                                 length",
                                snake(&n.name)
                            ));
                        } else if *mutable && is_scalar(inner) {
                            hints.push(format!(
                                "if it is one `{elem}` the library writes, take `&mut {elem}`"
                            ));
                        }
                    }
                    params.push(format!("{name}: {}", self.shown(&p.ty)));
                    args.push(name);
                }
            }
        }
        let path = self.decls.get(c_name.as_str()).map(|d| d.qualified()).unwrap_or(c_name.clone());
        let call = format!("native::{path}({})", args.join(", "));
        let (ret, body) = match &sig.ret {
            Ty::Void => (String::new(), call.clone()),
            // A C `long` is never wider than 64 bits, so every target's fits in one.
            Ty::Int(i) if c_ret => {
                let wide = if i.is_signed() { "i64" } else { "u64" };
                (format!(" -> {wide}"), format!("return {call} as {wide}"))
            }
            t => match self.pass(t, false) {
                Ok(Pass::Same(n)) => (format!(" -> {n}"), format!("return {call}")),
                Ok(Pass::Own(n)) => {
                    (format!(" -> {n}"), format!("return {}", self.convert(t, &call, false)))
                }
                Ok(Pass::Text | Pass::StaticText) | Err(_) => {
                    group.get_or_insert_with(|| self.touches(t));
                    why.push(match t {
                        Ty::RawCStr => "returns C's text: who owns it, and how long does it \
                             live?"
                            .to_owned(),
                        _ => format!("returns {}", self.returned(t)),
                    });
                    // As wide as it may be, for the review to narrow: the draft cannot tell.
                    let within = match views.as_slice() {
                        [one] if matches!(t, Ty::Ptr { .. }) => format!(" in {one}"),
                        [_, _, ..] if matches!(t, Ty::Ptr { .. }) => {
                            format!(" in ({})", views.join(", "))
                        }
                        _ => String::new(),
                    };
                    // A C++ reference, `ImGuiIO& GetIO()`, is the pointer it is in C until
                    // the review says what it points into.
                    let shown = match t {
                        Ty::Ref { mutable, inner } => {
                            format!("^{}{}", if *mutable { "mut " } else { "" }, self.shown(inner))
                        }
                        t => self.shown(t),
                    };
                    (format!(" -> {shown}{within}"), format!("return {call}"))
                }
            },
        };
        let mut out = String::new();
        self.doc_line(&mut out, &c_name, "The library's");
        let name = match self.spelt_as.get(&c_name) {
            Some(first) => {
                let _ = writeln!(
                    out,
                    "///\n/// Named as C names it: `{}` is also {first}.",
                    self.spelt(&c_name)
                );
                c_name.clone()
            }
            None => self.spelt(&c_name),
        };
        if why.is_empty() {
            // Only where it calls: a body awaiting review calls nothing yet, and DZ0592
            // asks for it once the review writes the call.
            if !self.thread_safe.covers(&c_name) {
                out.push_str("#[main_thread]\n");
            }
            let _ = writeln!(out, "pub fn {name}({}){ret} {{\n    {body}\n}}\n", params.join(", "));
            return Ok(out);
        }
        let group = group.unwrap_or_else(|| "other".to_owned());
        if let Some(hint) = frees_hint(&c_name, &group) {
            hints.push(hint);
        }
        if !hints.is_empty() {
            why.push(format!("a guess from the names: {}", hints.join("; ")));
        }
        let text = why.join("; ").replace('"', "'");
        // Another binding's own type, `rl::Font`, may drop on the main thread only, which a
        // function holding one by value must say (DZ0592).
        let holds_theirs = sig
            .params
            .iter()
            .any(|p| matches!(&p.ty, Ty::Named { sym, .. } if self.theirs_owned.contains_key(sym)));
        if holds_theirs && !self.thread_safe.covers(&c_name) {
            out.push_str("#[main_thread]\n");
        }
        let _ = writeln!(
            out,
            "#[review(\"{text}\")]\npub fn {name}({}){ret} {{\n    // {body}\n    panic!(\"`{name}` \
             awaits review\")\n}}\n",
            params.join(", ")
        );
        Err((group, out))
    }

    /// The type a set-apart function is grouped under: what its first unsafe part is of.
    fn touches(&self, t: &Ty) -> String {
        match t {
            Ty::Named { sym, .. } => self.name(*sym).to_owned(),
            Ty::Ptr { inner, .. } | Ty::Array { elem: inner, .. } => self.touches(inner),
            Ty::RawCStr => "text".to_owned(),
            Ty::Fn { .. } | Ty::Optional(_) => "callbacks".to_owned(),
            Ty::Void => "pointers".to_owned(),
            t if is_scalar(t) => "pointers".to_owned(),
            _ => "other".to_owned(),
        }
    }

    fn returned(&self, t: &Ty) -> String {
        match t {
            Ty::Ref { inner, .. } => {
                format!("a reference to `{}`: into what, and for how long?", self.shown(inner))
            }
            Ty::Ptr { inner, .. } => format!(
                "a pointer to `{}`: to one, or to how many, and who frees it?",
                self.shown(inner)
            ),
            Ty::Named { sym, .. } => {
                format!(
                    "{} `{}`, which holds a pointer: who frees it, and with what?",
                    article(self.name(*sym)),
                    self.name(*sym)
                )
            }
            other => format!("`{}`", self.shown(other)),
        }
    }
}

/// A hint, never a decision: a name that reads as freeing what its group's type is.
fn frees_hint(c_name: &str, group: &str) -> Option<String> {
    // Only a type can have a `drop`.
    if !group.starts_with(|c: char| c.is_ascii_uppercase()) {
        return None;
    }
    const FREES: &[&str] =
        &["Unload", "Free", "Destroy", "Close", "Delete", "Release", "Dispose", "Uninit"];
    // By whole words, `UnloadTexture` and `free_buffer` alike, so `Closest` is no `Close`.
    let words = snake(c_name);
    let verb = FREES.iter().find(|v| words.split('_').any(|w| w.eq_ignore_ascii_case(v)))?;
    Some(format!(
        "its name reads as freeing (`{verb}`): if it frees {} `{group}`, it is that type's \
         `drop`",
        article(group)
    ))
}

/// `a` or `an`, as the name is said: `an Image`, `a Font`.
/// The C type of a function's `i`th parameter, as C writes it.
fn c_spelling_of(
    decls: &HashMap<&str, &dz_project::cppimport::Decl>,
    c_name: &str,
    i: usize,
) -> String {
    match decls.get(c_name).map(|d| &d.kind) {
        Some(dz_project::cppimport::DeclKind::Fn { params, .. }) => {
            params.get(i).map(|p| c_spelling(&p.ty)).unwrap_or_default()
        }
        _ => String::new(),
    }
}

/// `name` declared with type `t`, as C writes it: `const char *text`, `int count`.
fn c_declared(t: &dz_project::cppimport::CType, name: &str) -> String {
    let t = c_spelling(t);
    if name.is_empty() {
        t
    } else if t.ends_with('*') {
        format!("{t}{name}")
    } else {
        format!("{t} {name}")
    }
}

fn c_spelling(t: &dz_project::cppimport::CType) -> String {
    use dz_project::cppimport::CType;
    match t {
        CType::Void => "void".to_owned(),
        CType::Bool => "bool".to_owned(),
        CType::Int(i) if i.varies => (if i.signed { "long" } else { "unsigned long" }).to_owned(),
        CType::Int(i) => {
            let base = match i.bits {
                8 => "char",
                16 => "short",
                64 => "long long",
                _ => "int",
            };
            if i.signed {
                base.to_owned()
            } else {
                format!("unsigned {base}")
            }
        }
        CType::Size { signed } => (if *signed { "ptrdiff_t" } else { "size_t" }).to_owned(),
        CType::Float { bits } => (if *bits == 32 { "float" } else { "double" }).to_owned(),
        CType::CStr => "const char *".to_owned(),
        CType::Ptr { mutable, pointee } => {
            let p = c_spelling(pointee);
            let p = if *mutable { p } else { format!("const {p}") };
            if p.ends_with('*') {
                format!("{p}*")
            } else {
                format!("{p} *")
            }
        }
        CType::Array { len, elem } => format!("{}[{len}]", c_spelling(elem)),
        CType::Fn { params, ret } => {
            let params: Vec<String> = params.iter().map(c_spelling).collect();
            format!("{} (*)({})", c_spelling(ret), params.join(", "))
        }
        CType::Ref { mutable, referent } => {
            format!("{}{} &", if *mutable { "" } else { "const " }, c_spelling(referent))
        }
        CType::Span { mutable, elem } => {
            format!("std::span<{}{}>", if *mutable { "" } else { "const " }, c_spelling(elem))
        }
        CType::StrView => "std::string_view".to_owned(),
        // `::Image`, as the importer qualifies a C name, is `Image` in the header.
        CType::Named(n) => n.trim_start_matches("::").to_owned(),
        CType::Unsupported(n) | CType::Std(n) => n.clone(),
        CType::Instance { cpp, .. } => cpp.clone(),
    }
}

fn article(name: &str) -> &'static str {
    if name.starts_with(['A', 'E', 'I', 'O', 'U', 'a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    }
}

/// A C `long` anywhere in a value passed by value: a field, or the type itself.
fn varies(t: &dz_project::cppimport::CType) -> bool {
    matches!(t, dz_project::cppimport::CType::Int(i) if i.varies)
}

fn is_scalar(t: &Ty) -> bool {
    matches!(t, Ty::Bool | Ty::Char | Ty::Int(_) | Ty::Float(_))
}

/// `DrawTextEx` → `draw_text_ex`, `GetFPS` → `get_fps`, `Camera3D` → `camera3d`.
fn snake(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if c.is_uppercase() {
            let prev = i.checked_sub(1).map(|j| chars[j]);
            let next = chars.get(i + 1);
            let after_lower = prev.is_some_and(|p| p.is_lowercase() || p.is_ascii_digit());
            let ends_run =
                prev.is_some_and(|p| p.is_uppercase()) && next.is_some_and(|n| n.is_lowercase());
            if (after_lower || ends_run) && !out.ends_with('_') {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// A name the binding may use as written, a keyword taking a `_` after it.
fn field_name(name: &str) -> String {
    // The lexer's own list, so a keyword added to the language is never missed, and the
    // words that begin a struct member without being keywords, `type Item` (spec §8.5).
    if !writable(name) || matches!(name, "type" | "view") {
        format!("{name}_")
    } else {
        name.to_owned()
    }
}

/// Whether Dazzle source can write a library's name, `impl` or `n::match`: not when a part of it
/// is a keyword or a reserved word (spec §2.7).
fn writable(path: &str) -> bool {
    path.split("::").all(|s| dz_lex::keyword(s).is_none() && !dz_lex::RESERVED.contains(&s))
}

/// The names `header` declares that are words Dazzle keeps, each with the one the binding's
/// recipe gives it by its `rename` (spec §15.1, T-1036), `match` as `match_`: a function, a type
/// or a constant that would be left out of the binding, and a struct's field, which would leave
/// the struct out of what it copies. And the functions and globals that share a type's name,
/// `stat` beside `struct stat`, which a binding has one declaration for (T-1191).
fn unwritable_names(header: &dz_project::cppimport::Header) -> Vec<(String, String)> {
    let mut renames: Vec<(String, String)> = Vec::new();
    let mut given: HashSet<String> = HashSet::new();
    let mut spare = |tag: &str, sides: &str, own: &str, shares: bool| {
        let from = format!("{tag}{sides}{own}");
        if writable(own) && !shares || renames.iter().any(|(f, _)| *f == from) {
            return;
        }
        let mut to = format!("{own}_");
        while given.contains(&format!("{sides}{to}"))
            || header.clone().rename(&format!("{sides}{to}"), "_")
        {
            to.push('_');
        }
        given.insert(format!("{sides}{to}"));
        renames.push((from, to));
    };
    for d in &header.decls {
        // Its namespaces and itself, each by the header's own names on the way to it.
        let mut sides = String::new();
        for own in &d.scope {
            spare("", &sides, own, false);
            sides += &format!("{own}::");
        }
        let shares = header.decls.iter().any(|o| {
            o.name == d.name && o.scope == d.scope && o.kind.is_type() != d.kind.is_type()
        });
        let tag = d.kind.tag().filter(|_| shares).map(|t| format!("{t} ")).unwrap_or_default();
        spare(&tag, &sides, &d.name, shares && !d.kind.is_type());
        if let dz_project::cppimport::DeclKind::Struct { fields, .. } = &d.kind {
            for f in fields {
                spare("", &format!("{}.", d.qualified()), &f.name, false);
            }
        }
    }
    renames
}

/// The `rename` of the `recipe` that the binding written in `out` carries.
fn renames_in(out: &Path, recipe: &str) -> Vec<(String, String)> {
    let (mut map, mut diags) = (dz_span::SourceMap::new(), dz_diag::Diagnostics::new());
    let ws = dz_project::load_for(out, &mut map, &mut diags, None, None, false, &mut |_, _| {});
    let libs = ws.iter().flat_map(|ws| ws.modules()).flat_map(|m| &m.cpp.libs);
    libs.filter(|l| l.name == recipe)
        .flat_map(|l| &l.rename)
        .map(|r| (r.from.clone(), r.to.clone()))
        .collect()
}

/// A manifest's text with `renames` in the `rename` of its `recipe`, beside what is there.
fn with_renames(text: &str, recipe: &str, renames: &[(String, String)]) -> String {
    let plain = |n: &str| n.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-');
    let made: Vec<String> = renames
        .iter()
        .map(|(n, to)| match plain(n) {
            true => format!("{n} = \"{to}\""),
            false => format!("\"{n}\" = \"{to}\""),
        })
        .collect();
    let made = made.join(", ");
    let is_rename = |l: &str| {
        l.trim_start().strip_prefix("rename").is_some_and(|r| r.trim_start().starts_with('='))
    };
    let head = format!("[cpp.libs.{recipe}]");
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let Some(at) = lines.iter().position(|l| l.trim_start().starts_with(&head)) else {
        return text.to_owned();
    };
    let had = lines[at + 1..]
        .iter()
        .take_while(|l| !l.trim_start().starts_with('['))
        .position(|l| is_rename(l))
        .map(|i| at + 1 + i);
    match had {
        Some(i) => {
            // A table over several lines becomes one.
            while !lines[i].contains('}') && i + 1 < lines.len() {
                let next = lines.remove(i + 1);
                lines[i] = format!("{} {}", lines[i].trim_end(), next.trim_start());
            }
            let end = lines[i].rfind('}').unwrap_or_default();
            let before = lines[i][..end].trim_end();
            let comma = if before.ends_with(['{', ',']) { "" } else { "," };
            lines[i] = format!("{before}{comma} {made} {}", &lines[i][end..]);
        }
        None => lines.insert(at + 1, format!("rename       = {{ {made} }}")),
    }
    lines.join("\n") + "\n"
}

/// `[cpp.libs.<recipe>]` and its own tables, as the manifest writes them.
fn recipe_tables(manifest: &Path, recipe: &str) -> Option<String> {
    let text = std::fs::read_to_string(manifest).ok()?;
    let head = format!("[cpp.libs.{recipe}]");
    let sub = format!("[cpp.libs.{recipe}.");
    let mut out = String::new();
    let mut inside = false;
    for line in text.lines() {
        let t = line.trim_start();
        if t.starts_with('[') {
            inside = t.starts_with(&head) || t.starts_with(&sub);
        }
        if inside {
            out.push_str(line);
            out.push('\n');
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The recipes a recipe's `uses = ["sdl3"]` names.
fn uses(recipe: &str) -> Vec<String> {
    recipe
        .lines()
        .filter_map(|l| l.trim_start().strip_prefix("uses"))
        .filter_map(|l| l.trim_start().strip_prefix('='))
        .flat_map(|l| l.split('"').skip(1).step_by(2).map(str::to_owned).collect::<Vec<_>>())
        .collect()
}

/// The recipe as the binding's manifest needs it. Its paths are relative to the manifest
/// that wrote it, unless it is fetched with `git` (spec §15.1), so a library on disk is given
/// a `root` that leads from the binding back to it.
fn rooted(recipe: &str, project: &Path, out: &Path) -> String {
    let mut lines: Vec<String> = recipe.lines().map(str::to_owned).collect();
    let key = |l: &str, k: &str| {
        l.trim_start().strip_prefix(k).is_some_and(|rest| rest.trim_start().starts_with('='))
    };
    // The library's own table: up to the first of its target tables.
    let end = lines
        .iter()
        .skip(1)
        .position(|l| l.trim_start().starts_with('['))
        .map_or(lines.len(), |i| i + 1);
    if lines[..end].iter().any(|l| key(l, "git")) {
        return recipe.to_owned();
    }
    let (Ok(project), Ok(out)) = (project.canonicalize(), out.canonicalize()) else {
        return recipe.to_owned();
    };
    let back = relative(&out, &project);
    let at = lines[..end].iter().position(|l| key(l, "root"));
    match at {
        Some(i) => {
            let old = lines[i].split_once('=').map(|(_, v)| v.trim().trim_matches('"').to_owned());
            let joined = back.join(old.unwrap_or_default());
            lines[i] = format!("root         = \"{}\"", slashes(&joined));
        }
        None => lines.insert(1, format!("root         = \"{}\"", slashes(&back))),
    }
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

/// `base = { path = "../base" }`, from the project's manifest, as the binding's own manifest
/// at `out` reaches the same folder. A git source, or a path that cannot be followed, is as
/// it was.
fn repath(line: &str, project: &Path, out: &Path) -> String {
    let Some((head, rest)) = line.split_once("path = \"") else { return line.to_owned() };
    let Some((old, tail)) = rest.split_once('"') else { return line.to_owned() };
    let (Ok(target), Ok(out)) = (project.join(old).canonicalize(), out.canonicalize()) else {
        return line.to_owned();
    };
    format!("{head}path = \"{}\"{tail}", slashes(&relative(&out, &target)))
}

/// The path from `from` to `to`, both absolute: `../..` up to what they share, then down.
fn relative(from: &Path, to: &Path) -> PathBuf {
    let a: Vec<_> = from.components().collect();
    let b: Vec<_> = to.components().collect();
    let shared = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut out = PathBuf::new();
    for _ in shared..a.len() {
        out.push("..");
    }
    for c in &b[shared..] {
        out.push(c.as_os_str());
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}

/// A manifest's paths are written with `/` on every system.
fn slashes(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

fn write_binding(out: &Path, key: &str, b: &Binding) -> std::io::Result<()> {
    std::fs::create_dir_all(out.join("src"))?;
    std::fs::write(out.join("dazzle.toml"), &b.manifest)?;
    std::fs::write(out.join("src").join(format!("{key}.dz")), &b.source)
}

/// The binding's source files, each with its text.
fn sources(out: &Path) -> std::io::Result<Vec<(PathBuf, String)>> {
    let mut files = Vec::new();
    let mut todo = vec![out.join("src")];
    while let Some(dir) = todo.pop() {
        for e in std::fs::read_dir(&dir)? {
            let path = e?.path();
            if path.is_dir() {
                todo.push(path);
            } else if path.extension().is_some_and(|x| x == "dz") {
                let text = std::fs::read_to_string(&path)?;
                files.push((path, text));
            }
        }
    }
    files.sort();
    Ok(files)
}

/// The C function a doc comment line names, and the declaration it records:
/// `/// The library's `DrawText`: `void DrawText(…)`.`
fn library_line(line: &str) -> Option<(&str, Option<&str>)> {
    let rest = line.trim_start().strip_prefix("/// The library's `")?;
    let (name, rest) = rest.split_once('`')?;
    // A name, `GuiSetStyle`, or a C++ one by its path; not a call written in prose,
    // raygui's `GuiSetStyle(DEFAULT, property, value)` (T-0714).
    if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == ':') {
        return None;
    }
    let sig = rest.strip_prefix(": `").and_then(|r| r.rsplit_once("`.")).map(|(s, _)| s);
    Some((name, sig))
}

/// The C names a `// Not bound:` comment lists, from line `at` on: ``// Not bound: `vlog`,
/// `set_log`, which take a `va_list`.`` as the draft writes it, or a review's own
/// ``// Not bound: `rlglInit`, `rlglClose`: why.`` (T-0714). A list may go on to the next
/// comment line, after a comma.
fn not_bound<'t>(lines: &[&'t str], at: usize) -> Vec<&'t str> {
    let mut names = Vec::new();
    let Some(mut rest) = lines[at].trim_start().strip_prefix("// Not bound: ") else {
        return names;
    };
    let mut next = at + 1;
    while let Some((name, after)) = rest.strip_prefix('`').and_then(|r| r.split_once('`')) {
        names.push(name);
        let after = after.trim_end();
        if let Some(more) = after.strip_prefix(", ").or_else(|| after.strip_prefix(" and ")) {
            rest = more.strip_prefix("and ").unwrap_or(more);
        } else if after == "," && next < lines.len() {
            match lines[next].trim_start().strip_prefix("// ") {
                Some(more) => rest = more.trim_start(),
                None => break,
            }
            next += 1;
        } else {
            break;
        }
    }
    names
}

/// The line a doc comment documents: past the rest of the comment and any attributes.
fn documented(lines: &[&str], from: usize) -> Option<usize> {
    (from + 1..lines.len()).find(|&i| {
        let l = lines[i].trim_start();
        !l.starts_with("///") && !l.starts_with("#[")
    })
}

/// A function's first line, whatever its visibility and whether it is `unsafe`: a review
/// that makes one `unsafe`, `mem_free`, still binds its C function (T-0703).
fn is_fn_line(line: &str) -> bool {
    let l = line.trim_start();
    let l = l.strip_prefix("pub").map_or(l, |rest| match rest.strip_prefix('(') {
        Some(scoped) => scoped.split_once(')').map_or(rest, |(_, r)| r),
        None => rest,
    });
    let l = l.trim_start();
    let l = l.strip_prefix("unsafe ").unwrap_or(l).trim_start();
    l.starts_with("fn ")
}

/// A type's first line, `pub struct GlDrawCall {`, whatever its visibility.
fn is_type_line(line: &str) -> bool {
    let l = line.trim_start();
    let l = l.strip_prefix("pub").map_or(l, |rest| match rest.strip_prefix('(') {
        Some(scoped) => scoped.split_once(')').map_or(rest, |(_, r)| r),
        None => rest,
    });
    let l = l.trim_start();
    let l = l.strip_prefix("view ").unwrap_or(l).trim_start();
    ["struct ", "enum ", "union ", "type "].iter().any(|k| l.starts_with(k))
}

/// What the binding in `out` already has.
fn read_have(out: &Path) -> std::io::Result<Have> {
    let mut have = Have { again: true, ..Have::default() };
    for (_, text) in sources(out)? {
        let lines: Vec<&str> = text.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            if let Some((name, sig)) = library_line(line) {
                match documented(&lines, i) {
                    Some(d) if is_fn_line(lines[d]) => {
                        have.calls.insert(name.to_owned(), sig.map(str::to_owned));
                    }
                    // The binding's copy of a library struct, as the draft writes it, under a
                    // name a review may have changed: rlgl's `rlDrawCall` as `GlDrawCall`
                    // (T-0714).
                    Some(d) if is_type_line(lines[d]) => {
                        have.names.insert(name.to_owned());
                        have.own_types.insert(name.to_owned());
                    }
                    _ => {}
                }
            }
            // What the binding leaves out, said so, is as known as what it binds: run again,
            // it is not added back (T-0714).
            for name in not_bound(&lines, i) {
                have.calls.entry(name.to_owned()).or_insert(None);
                have.names.insert(name.to_owned());
            }
            // A library type the binding writes as `native::ModelAnimation`, which is what
            // every binding calls its library, is one it knows, whatever the export list
            // says: a review that took it out of that list, and gave the binding a type of
            // its own for it, meant it (T-0703). Whatever its case: rlgl's `rlDrawCall`
            // (T-0714).
            for (at, _) in line.match_indices("native::") {
                let after = &line[at + "native::".len()..];
                let end = after.find(|c: char| !c.is_alphanumeric() && c != '_');
                let name = &after[..end.unwrap_or(after.len())];
                if !name.is_empty() {
                    have.names.insert(name.to_owned());
                }
            }
            let words: Vec<&str> = line.split_whitespace().collect();
            if let ["pub", "struct" | "const" | "enum" | "type", name, ..]
            | ["pub", "view", "struct", name, ..] = words.as_slice()
            {
                let name = name.split(|c: char| !c.is_alphanumeric() && c != '_').next();
                have.names.extend(name.map(str::to_owned));
                if words[1] != "const" {
                    have.own_types.extend(name.map(str::to_owned));
                }
            }
        }
    }
    let manifest = std::fs::read_to_string(out.join("dazzle.toml"))?;
    if let Some((_, list)) = manifest.split_once("export = [") {
        let list = list.split(']').next().unwrap_or_default();
        have.names.extend(list.split('"').skip(1).step_by(2).map(str::to_owned));
    }
    Ok(have)
}

/// `dz bind` on a binding that exists (T-0682): what a person wrote is kept, what the header
/// has and the binding does not is added in a file of its own, and a function the header
/// changed or no longer has is marked for review, so no program calls it until it is looked
/// at.
fn again(g: &Gen, out: &Path, b: &Binding) -> ExitCode {
    let fail = |e: std::io::Error| {
        eprintln!("error: cannot write {}: {e}", out.display());
        ExitCode::FAILURE
    };
    let (mut changed, mut gone) = (0, 0);
    let files = match sources(out) {
        Ok(f) => f,
        Err(e) => return fail(e),
    };
    for (path, text) in files {
        let lines: Vec<&str> = text.lines().collect();
        let mut marks: HashMap<usize, (String, Option<String>)> = HashMap::new();
        for (i, line) in lines.iter().enumerate() {
            let Some((name, sig)) = library_line(line) else { continue };
            let Some(at) = documented(&lines, i).filter(|&d| is_fn_line(lines[d])) else {
                continue;
            };
            let now = g.c_signature(name);
            let why = match (&now, sig) {
                (None, _) if g.skipped.contains(name) => continue,
                (None, _) => {
                    gone += 1;
                    format!(
                        "the library no longer has `{name}`, which this calls: remove it, or \
                         call what took its place"
                    )
                }
                (Some(now), Some(was)) if now != was => {
                    changed += 1;
                    format!("the library changed `{name}`: it was `{was}`, it is now `{now}`")
                }
                _ => continue,
            };
            marks.insert(at, (why, now.clone()));
            if let Some(now) = now {
                // The doc comment says what the function is written from now; the marker
                // keeps what it was.
                marks.entry(i).or_insert((String::new(), Some(now)));
            }
        }
        if marks.is_empty() {
            continue;
        }
        let mut new = String::new();
        for (i, line) in lines.iter().enumerate() {
            match marks.get(&i) {
                Some((why, Some(now))) if why.is_empty() => {
                    let (name, _) = library_line(line).unwrap();
                    let indent = &line[..line.len() - line.trim_start().len()];
                    let _ = writeln!(new, "{indent}/// The library's `{name}`: `{now}`.");
                    continue;
                }
                Some((why, _)) if !why.is_empty() => {
                    let indent = &line[..line.len() - line.trim_start().len()];
                    let why = why.replace('"', "'");
                    // One that awaits review already says why after this.
                    match lines[..i].iter().rposition(|l| !l.trim_start().starts_with("#[")) {
                        Some(top)
                            if lines[top + 1..i]
                                .iter()
                                .any(|l| l.trim_start().starts_with("#[review(\"")) =>
                        {
                            let at = new.rfind(&format!("{indent}#[review(\"")).unwrap();
                            new.insert_str(
                                at + indent.len() + "#[review(\"".len(),
                                &format!("{why}; "),
                            );
                        }
                        _ => {
                            let _ = writeln!(new, "{indent}#[review(\"{why}\")]");
                        }
                    }
                }
                _ => {}
            }
            new.push_str(line);
            new.push('\n');
        }
        if let Err(e) = std::fs::write(&path, new) {
            return fail(e);
        }
    }
    // What is new goes where the review sees it in one place.
    let added = out.join("src").join("added.dz");
    let mut wrote = false;
    if b.functions > 0 || b.types > 0 || b.source.lines().any(|l| l.starts_with("pub const ")) {
        let text = match std::fs::read_to_string(&added) {
            Ok(old) => {
                let body = b.source.split_once("\n\n").map(|(_, rest)| rest).unwrap_or_default();
                format!("{old}\n{body}")
            }
            Err(_) => b.source.clone(),
        };
        if let Err(e) = std::fs::write(&added, text) {
            return fail(e);
        }
        wrote = true;
    }
    // New types and constants are exported; nothing is taken out without a person's say.
    if !b.exports.is_empty() {
        let manifest_path = out.join("dazzle.toml");
        let Ok(manifest) = std::fs::read_to_string(&manifest_path) else {
            return fail(std::io::Error::other("no dazzle.toml"));
        };
        if let Some(at) = manifest
            .find("export = [")
            .and_then(|start| manifest[start..].find(']').map(|end| start + end))
        {
            let names: Vec<String> = b.exports.iter().map(|e| format!("\"{e}\",")).collect();
            let mut text = manifest.clone();
            text.insert_str(at, &format!("    {}\n", names.join(" ")));
            if let Err(e) = std::fs::write(&manifest_path, text) {
                return fail(e);
            }
        }
    }
    format(out);
    println!(
        "{}: kept what it had; added {} function{} ({} of them awaiting review){}; marked {} \
         the library changed and {} it no longer has",
        out.display(),
        b.functions,
        if b.functions == 1 { "" } else { "s" },
        b.reviews,
        if wrote { format!(", in {}", slashes(&added)) } else { String::new() },
        changed,
        gone
    );
    if changed + gone + b.reviews > 0 {
        println!("next: `dz check {}` lists each function awaiting review", out.display());
    }
    ExitCode::SUCCESS
}

/// `dz fmt` over what was written, so the draft reads as code a person wrote.
fn format(out: &Path) {
    if let Ok(dz) = std::env::current_exe() {
        let _ = std::process::Command::new(dz)
            .arg("fmt")
            .current_dir(out)
            .stdout(std::process::Stdio::null())
            .status();
    }
}
