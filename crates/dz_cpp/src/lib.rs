//! C++17 code generation (spec §16).
//!
//! One header and one translation unit per module (§16.1), `dz::`-scoped names (§16.2),
//! and a `#line` directive before every statement so debuggers, profilers and any C++
//! error that slips through all point at `.dz` source (§16.3).
//!
//! **Two inputs, one for each half of a module.** Declarations — what a struct's fields
//! are called, which constructors exist, what order members were written in — come from
//! the AST and the checker's signature table, because the HIR has no items. *Bodies* come
//! from the HIR: every name already bound, every expression already typed (spec §17.1).
//!
//! That split is what M5 bought. M4 emitted bodies from the AST and let C++ infer, which
//! worked while every Dazzle construct had a C++ expression to map onto. `or`, block
//! values and moves do not: `f() or return` is three statements, and knowing whether `x =
//! y` copies or moves needs `y`'s type. Both need the typed tree.
//!
//! **Statement hoisting.** Anything that is an expression in Dazzle but a statement in C++
//! — `or`, a block, an `if` or `switch` used as a value — emits its work as lines *before*
//! the statement being built and leaves a temporary behind as its value. [`Emitter::expr`]
//! may therefore write to the output; every caller is arranged so that it runs before the
//! line it contributes to is written. An immediately-invoked lambda would have been
//! shorter and is wrong: `return` inside one returns from the lambda, so `or return` — the
//! single most common clause in the language — would silently not propagate.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use dz_ast::{
    AssignOp, BinaryOp, Dispatch, EnumDecl, Item, ItemKind, MemberKind, StructDecl, UnaryOp,
    UnionDecl,
};
use dz_check::{ItemSig, TypeTable};
use dz_diag::{codes, Diagnostic, Diagnostics};
use dz_flow::placement::{BodyPlacement, Placed, PlacedCopy, Placements};
use dz_hir::ty::{FloatTy, IntTy, Ty};
use dz_hir::{self as hir, BlockId, BodyOwner, ExprId, Hir, LocalId, StmtId};
use dz_project::{ModuleId, Workspace};
use dz_resolve::{ParsedFile, Resolution, SymbolId};
use dz_span::{FileId, SourceMap, Span};

mod reflect;
mod runtime;

pub use runtime::{NATIVE_CPP, NATIVE_H, PRELUDE_H, RUNTIME_CPP, RUNTIME_H};

#[derive(Debug, Clone)]
pub struct GeneratedFile {
    /// Path relative to the build directory, e.g. `cpp/engine.h`.
    pub name: String,
    pub contents: String,
    /// The runtime and `std`: files that do not depend on the program, so one compiled copy
    /// can serve every program built with the same `std` (T-0182). A hint, not a promise:
    /// the build keys the copy by these files' contents, so a setting that changes them
    /// (`check_trusted`, a harness) gets a copy of its own rather than a wrong one.
    pub shared: bool,
    /// The module whose C++ this is, for a module's files; `None` for the runtime's and the
    /// program's own (the type table).
    pub module: Option<ModuleId>,
}

impl GeneratedFile {
    fn own(name: impl Into<String>, contents: impl Into<String>) -> Self {
        GeneratedFile { name: name.into(), contents: contents.into(), shared: false, module: None }
    }

    fn shared(name: impl Into<String>, contents: impl Into<String>) -> Self {
        GeneratedFile { name: name.into(), contents: contents.into(), shared: true, module: None }
    }
}

pub struct Emitted {
    pub files: Vec<GeneratedFile>,
    pub diagnostics: Diagnostics,
    /// The translation unit holding the real `int main()`, if the root module has one.
    pub entry: Option<String>,
    /// For each module emitted, the `_DEF` guard of every instance body it placed, and
    /// whether it defines that body: the first module in order to need one defines it
    /// (T-0185). What a later build that emits only some modules decides ownership from.
    pub claims: HashMap<ModuleId, Vec<(String, bool)>>,
    /// The modules emitted that read the type table (spec §13). Its ids are handed out in
    /// the order modules first name a type, so such a program is always emitted whole.
    pub reflects: HashSet<ModuleId>,
}

/// Which modules to emit, when not all (T-0197): the rest keep the files an earlier build
/// wrote. `claimed` is every instance body one of those defines, by its `_DEF` guard: a
/// module emitted now defines it only when it comes before that module, as it would have
/// if every module were emitted.
pub struct Selection {
    pub modules: HashSet<ModuleId>,
    pub claimed: HashMap<String, ModuleId>,
}

/// What is being built (spec §19 M14).
///
/// The two differ only at the edges — the same declarations, the same bodies — but they
/// differ in a way that must not blur: a program must not carry its tests, and a test
/// binary has no use for the program's `main`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    /// The program. `#[test]` functions are left out entirely, and the root module's
    /// `main` becomes the entry point.
    #[default]
    Program,
    /// The test binary. `#[test]` functions are emitted, and the entry point is a runner
    /// over them; the program's own `main` is not called.
    Tests,
    /// The benchmark binary, the same way for `#[bench]` (spec §19 M15).
    Benches,
}

impl Mode {
    /// The attribute this mode keeps. `Program` keeps neither.
    fn attribute(self) -> Option<&'static str> {
        match self {
            Mode::Program => None,
            Mode::Tests => Some("test"),
            Mode::Benches => Some("bench"),
        }
    }
}

/// How one build writes its C++, beyond what the program and its manifest say.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Options {
    pub mode: Mode,
    /// A `#line` before each statement, naming its `.dz` line (spec §16.3). Off for
    /// `--no-line-directives`, when it is the generated C++ itself being debugged or read.
    pub line_directives: bool,
    /// Put each allocation the analysis placed in a scope's region there, rather than on
    /// the heap (spec §14.6, T-0117). On by default since T-0117's gate kept regions;
    /// `DZ_REGIONS=0` turns it off, putting every value on the heap, for benchmarks and
    /// for telling a region bug from any other (T-0152).
    pub regions: bool,
    /// Put a generic instance's `#[inline]` bodies, and its constructors that only store
    /// their parameters, in the header of every module that needs the instance, so its calls
    /// can be inlined there (spec §12.8, T-0214). Off for a debug build, which inlines nothing
    /// at `-O0`: there they only made every module above parse them again, and a 100-module
    /// project's build from clean went from 8.1 s to 12.0 s. Off, they are defined once, in the
    /// first module that needs them, like the instance's other bodies (T-0185).
    pub inline_instances: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            mode: Mode::default(),
            line_directives: true,
            regions: true,
            inline_instances: true,
        }
    }
}

// Nine inputs because emission needs every earlier phase's output plus the options;
// bundling them into a struct would only move the list somewhere else.
#[allow(clippy::too_many_arguments)]
pub fn emit(
    ws: &Workspace,
    res: &Resolution,
    table: &TypeTable,
    hir: &Hir,
    mono: &dz_mono::Mono,
    placements: Option<&Placements>,
    map: &SourceMap,
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    options: Options,
) -> Emitted {
    emit_selected(ws, res, table, hir, mono, placements, map, files, options, None)
}

/// [`emit`], for the modules `selection` names, or every module for `None`.
#[allow(clippy::too_many_arguments)]
pub fn emit_selected(
    ws: &Workspace,
    res: &Resolution,
    table: &TypeTable,
    hir: &Hir,
    mono: &dz_mono::Mono,
    placements: Option<&Placements>,
    map: &SourceMap,
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    options: Options,
    selection: Option<&Selection>,
) -> Emitted {
    let mode = options.mode;
    let no_claims = HashMap::new();
    let claimed = selection.map_or(&no_claims, |s| &s.claimed);
    // The analysis decides every site whether or not regions are on; the switch only says
    // whether codegen reads the answer.
    let placements = placements.filter(|_| options.regions);
    // Every struct's declaration by symbol, across all modules, so an instance of a generic
    // declared in another module can still be emitted from its own AST (spec §8.4).
    let mut struct_asts: HashMap<SymbolId, (FileId, &StructDecl)> = HashMap::new();
    let mut union_asts: HashMap<SymbolId, (FileId, &UnionDecl)> = HashMap::new();
    for (mid, pfs) in files {
        for pf in pfs {
            for item in &pf.ast.items {
                match &item.kind {
                    ItemKind::Struct(s) => {
                        if let Some(sym) = res.lookup(*mid, &s.name.name) {
                            struct_asts.insert(sym, (pf.file, s));
                        }
                    }
                    ItemKind::Union(u) => {
                        if let Some(sym) = res.lookup(*mid, &u.name.name) {
                            union_asts.insert(sym, (pf.file, u));
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    let inline_fns = inline_fns(files.values().flatten());
    let forced_inline = forced_inline(hir, &inline_fns);

    // The root module's setting governs the whole build, since one C++ invocation
    // compiles every translation unit.
    let standard = cpp_standard_version(&ws.module(ws.root).build.cpp_standard);

    let mut out = Emitted {
        files: vec![
            GeneratedFile::shared("dz_runtime.h", RUNTIME_H),
            GeneratedFile::shared("dz_runtime.cpp", RUNTIME_CPP),
            GeneratedFile::shared("dz_prelude.h", PRELUDE_H),
            GeneratedFile::shared("dz_native.h", native_h(dz_check::runs_in_parallel(res, hir))),
            GeneratedFile::shared("dz_native.cpp", NATIVE_CPP),
        ],
        diagnostics: Diagnostics::new(),
        entry: None,
        claims: HashMap::new(),
        reflects: HashSet::new(),
    };
    let reflection: reflect::Shared = Default::default();
    let defined: std::cell::RefCell<HashSet<String>> = Default::default();

    // An imported header generates nothing: its names are the header's own (spec §15.1).
    for module in ws.modules().filter(|m| m.foreign.is_none()) {
        if selection.is_some_and(|s| !s.modules.contains(&module.id)) {
            continue;
        }
        let Some(module_files) = files.get(&module.id) else { continue };
        let first_file = out.files.len();
        let reflected_before = reflection.borrow().size();
        let mut e = Emitter {
            ws,
            res,
            table,
            hir,
            map,
            module: module.id,
            file: FileId(0),
            diags: Diagnostics::new(),
            header: String::new(),
            out: String::new(),
            indent: 0,
            temp: 0,
            current_fn: String::new(),
            last_line: 0,
            lines_since_directive: 0,
            standard,
            body: None,
            names: Vec::new(),
            hiding: HashSet::new(),
            writing: None,
            mono,
            struct_asts: &struct_asts,
            union_asts: &union_asts,
            instance: None,
            impl_instance: None,
            method_instance: None,
            impl_method_instance: None,
            chunks: Vec::new(),
            materialized: HashMap::new(),
            kept: HashMap::new(),
            callees: Vec::new(),
            owners_made: 0,
            guards_made: 0,
            ref_starts: Vec::new(),
            hold_args: false,
            header_ns: module.id,
            def_prefix: "",
            inline_fns: &inline_fns,
            forced_inline: &forced_inline,
            loop_views: Default::default(),
            unguarded: HashSet::new(),
            views: Vec::new(),
            inline_defs: String::new(),
            inline_only: false,
            lifted_stmts: 0,
            lifted_params: Vec::new(),
            inline_instances: options.inline_instances,
            qualify_all: false,
            mode,
            line_directives: options.line_directives,
            reflect: &reflection,
            defined: &defined,
            claimed,
            placed: Vec::new(),
            cpp_chunks: Vec::new(),
            emitting: module.id,
            placements,
            placement: None,
            regions: Vec::new(),
            unsafe_depth: 0,
            constant_text: None,
            celled_statics: Vec::new(),
            built_statics: Vec::new(),
            file_local: HashSet::new(),
            local_protos: String::new(),
            in_place_source: None,
            moved_locals: Vec::new(),
            keep_holder: false,
            site_consts: None,
        };
        e.emitting = module.id;
        e.module(module_files);
        e.drop_statics_fn();
        if module.id == ws.root {
            e.out.push_str(&drop_all_statics(ws));
            let _ = writeln!(e.header, "void dz_build_all_statics__();");
            e.out.push_str(&build_all_statics(ws));
        }
        e.finish_header();

        let stem = file_stem(&module.name);
        let ns_open = namespace_open(&module.name);
        let ns_close = namespace_close(&module.name);

        // The header is a sequence of namespace blocks: the module's own, and — for each
        // instance of a generic declared elsewhere — that generic's, since an instance
        // lives with its generic so every module using it names one type (spec §8.4).
        let mut header_body = String::new();
        for (m, text) in std::mem::take(&mut e.chunks) {
            let name = &ws.module(m).name;
            let _ =
                write!(header_body, "{}\n{text}\n{}", namespace_open(name), namespace_close(name));
        }

        let mut includes = String::from("#include \"dz_runtime.h\"\n#include \"dz_prelude.h\"\n");
        // What `std`'s `extern fn`s forward to (spec §7.2); no other module calls it.
        if module.id == ws.prelude {
            includes.push_str("#include \"dz_native.h\"\n");
        }
        for dep in module.deps.iter().filter(|d| ws.module(d.module).foreign.is_none()) {
            let _ = writeln!(includes, "#include \"{}.h\"", file_stem(&ws.module(dep.module).name));
        }
        // `rl = { cpp = "raylib" }` (spec §15.1): the header itself, exactly as the recipe's
        // `import` names it.
        let headers = module.deps.iter().filter_map(|d| ws.module(d.module).foreign.as_ref());
        for header in headers.flat_map(|f| &f.header.requested) {
            // **Angle brackets, deliberately.** A quoted include is searched from the
            // including file's own directory first, and that directory is `build/cpp` —
            // where a module named after the library it imports has just generated
            // `raylib.h`. The quoted form makes that file include *itself*, and its guard
            // is already defined, so the real header expands to nothing and every
            // declaration in it goes missing. The angle form searches only the `-I` paths,
            // which are exactly the include dirs the importer resolved the header with
            // (spec §15.1), so it finds the same file libclang read and can never find
            // generated output.
            let _ = writeln!(includes, "#include <{header}>");
        }

        let guard = format!("DZ_{}_H", stem.to_uppercase());
        let header = format!(
            "// Generated by the Dazzle compiler from module `{}`. Do not edit.\n\
             #ifndef {guard}\n#define {guard}\n\n{includes}\n{header_body}\n\
             #endif  // {guard}\n",
            module.name
        );
        let mut body = format!(
            "// Generated by the Dazzle compiler from module `{}`. Do not edit.\n\
             #include \"{stem}.h\"\n\n{ns_open}\n{}{}\n{ns_close}\n",
            module.name, e.local_protos, e.out
        );
        if module.id == ws.root {
            body.push_str(&thread_statics(ws));
        }
        // The bodies of the instances this module is the first to need, in their generics'
        // namespaces; the header has only their declarations (T-0185). They are a file of
        // their own, so an edit to one of the module's bodies does not compile them again:
        // in a large program they are most of a leaf module's C++ (T-0191). A module that
        // needs none first has no such file, rather than an empty one to compile and link.
        let mut instances = String::new();
        for (m, text) in std::mem::take(&mut e.cpp_chunks) {
            let name = &ws.module(m).name;
            let _ =
                write!(instances, "\n{}\n{text}\n{}", namespace_open(name), namespace_close(name));
        }

        // `std` is the same in every program: what each one uses of a generic in it is
        // instantiated in the module that uses it (spec §8.4), not in `std`'s own files.
        let file = if module.id == ws.prelude { GeneratedFile::shared } else { GeneratedFile::own };
        out.files.push(file(format!("{stem}.h"), header));
        out.files.push(file(format!("{stem}.cpp"), body));
        if !instances.is_empty() {
            let instances = format!(
                "// Generated by the Dazzle compiler from module `{}`: the generic instances it \
                 is the first to need. Do not edit.\n#include \"{stem}.h\"\n{instances}",
                module.name
            );
            out.files.push(file(format!("{stem}.inst.cpp"), instances));
        }
        out.diagnostics.extend(e.diags);
        out.claims.insert(module.id, std::mem::take(&mut e.placed));

        // The root module's `main` becomes the program's real entry point.
        if module.id == ws.root && mode != Mode::Program {
            out.files.push(GeneratedFile::own("dz_main.cpp", harness_entry(ws, res, table, mode)));
            out.entry = Some("dz_main.cpp".into());
        } else if module.id == ws.root {
            if res.lookup(module.id, "main").is_some() {
                let entry = format!(
                    "// Generated by the Dazzle compiler. Do not edit.\n\
                     #include \"{stem}.h\"\n#include \"dz_native.h\"\n\n\
                     int main(int argc, char** argv) {{\n    \
                     ::dz::rt::native::process_start(argc, argv);\n    \
                     {0}::dz_build_all_statics__();\n    {0}::main();\n    return 0;\n}}\n",
                    qualified_namespace(&module.name)
                );
                out.files.push(GeneratedFile::own("dz_main.cpp", entry));
                out.entry = Some("dz_main.cpp".into());
            } else {
                out.diagnostics.push(
                    Diagnostic::error(
                        codes::NO_ENTRY_POINT,
                        format!("module `{}` has no `main`", module.name),
                    )
                    .with_help(
                        "an executable needs `fn main()`; set `output = \"static-lib\"` in \
                         dazzle.toml if this is a library",
                    ),
                );
            }
        }
        for f in &mut out.files[first_file..] {
            f.module = Some(module.id);
        }
        if reflection.borrow().size() != reflected_before {
            out.reflects.insert(module.id);
        }
    }

    // The type table, when anything reads it (spec §13). Written last, since every module's
    // code has by now named the types it reflects on.
    let type_info = ws.module(ws.root).build.type_info;
    if reflection.borrow().is_needed() {
        let mut e = Emitter {
            ws,
            res,
            table,
            hir,
            map,
            module: res.prelude,
            file: FileId(0),
            diags: Diagnostics::new(),
            header: String::new(),
            out: String::new(),
            indent: 0,
            temp: 0,
            current_fn: String::new(),
            last_line: 0,
            lines_since_directive: 0,
            standard,
            body: None,
            names: Vec::new(),
            hiding: HashSet::new(),
            writing: None,
            mono,
            struct_asts: &struct_asts,
            union_asts: &union_asts,
            instance: None,
            impl_instance: None,
            method_instance: None,
            impl_method_instance: None,
            chunks: Vec::new(),
            materialized: HashMap::new(),
            kept: HashMap::new(),
            callees: Vec::new(),
            owners_made: 0,
            guards_made: 0,
            ref_starts: Vec::new(),
            hold_args: false,
            header_ns: res.prelude,
            def_prefix: "",
            inline_fns: &inline_fns,
            forced_inline: &forced_inline,
            loop_views: Default::default(),
            unguarded: HashSet::new(),
            views: Vec::new(),
            inline_defs: String::new(),
            inline_only: false,
            lifted_stmts: 0,
            lifted_params: Vec::new(),
            inline_instances: options.inline_instances,
            qualify_all: false,
            mode,
            line_directives: options.line_directives,
            reflect: &reflection,
            defined: &defined,
            claimed,
            placed: Vec::new(),
            cpp_chunks: Vec::new(),
            emitting: res.prelude,
            placements: None,
            placement: None,
            regions: Vec::new(),
            unsafe_depth: 0,
            constant_text: None,
            celled_statics: Vec::new(),
            built_statics: Vec::new(),
            file_local: HashSet::new(),
            local_protos: String::new(),
            in_place_source: None,
            moved_locals: Vec::new(),
            keep_holder: false,
            site_consts: None,
        };
        if type_info == dz_project::TypeInfo::All {
            reflect::seed_all(&mut e, files);
        }
        let headers: Vec<String> = out
            .files
            .iter()
            .map(|f| f.name.clone())
            .filter(|n| {
                n.ends_with(".h")
                    && !matches!(n.as_str(), "dz_runtime.h" | "dz_prelude.h" | "dz_native.h")
            })
            .collect();
        let contents = reflect::table_file(&mut e, &headers);
        out.files.push(GeneratedFile::own("dz_typeinfo.cpp", contents));
        out.diagnostics.extend(e.diags);
    }

    out.diagnostics.sort_by_position();
    out
}

/// `dz_native.h` for a program that runs anything at the same time, or for one that does not
/// (spec §22.4): its `Rc` and `Weak` counts are atomic in the first, plain in the second. The
/// header is one of the shared files, so the two compile into two shared copies of `std`.
fn native_h(parallel: bool) -> String {
    if parallel {
        NATIVE_H.replacen("#define DZ_PARALLEL 0\n", "#define DZ_PARALLEL 1\n", 1)
    } else {
        NATIVE_H.to_owned()
    }
}

/// The entry point of a test or benchmark binary (spec §19 M14, M15).
///
/// It runs **one** of them per invocation, named on the command line, and lists them when
/// asked. That is what lets the driver report every result even though a failing test
/// panics: a panic aborts the process (§9.8, and there are no exceptions to catch,
/// §16.5), so a runner that called them all in a row would stop at the first failure and
/// have nothing to say about the rest. One process each costs a spawn and buys a full
/// report — and isolates one that corrupts memory from the ones after it.
///
/// A benchmark additionally prints the nanoseconds it took per iteration, having chosen
/// the iteration count itself.
fn harness_entry(ws: &Workspace, res: &Resolution, table: &TypeTable, mode: Mode) -> String {
    let which: &[SymbolId] = match mode {
        Mode::Benches => &table.benches,
        _ => &table.tests,
    };
    let mut list = String::new();
    let mut dispatch = String::new();
    for &sym in which {
        let symbol = res.symbol(sym);
        let module = ws.module(symbol.module);
        // Qualified by module, so two modules may each have a `roundtrips` (spec §3.2).
        let name = format!("{}::{}", module.name, symbol.name);
        let call = format!("{}::{}", qualified_namespace(&module.name), sanitize(&symbol.name));
        let quoted = quote_cpp(&name);
        let _ = writeln!(list, "    std::puts({quoted});");
        let body = if mode == Mode::Benches {
            format!("run_one({call}); return 0;")
        } else {
            format!("{call}(); return 0;")
        };
        let _ = writeln!(dispatch, "    if (which == std::string({quoted})) {{ {body} }}");
    }

    let mut includes = String::new();
    let mut seen: Vec<String> = Vec::new();
    for &sym in which {
        let stem = file_stem(&ws.module(res.symbol(sym).module).name);
        if !seen.contains(&stem) {
            let _ = writeln!(includes, "#include \"{stem}.h\"");
            seen.push(stem);
        }
    }

    // Every static that takes code to build is built before the test or benchmark runs
    // (spec §7.7, T-0166), by the root module's hook, which the headers above may not declare.
    let root = qualified_namespace(&ws.module(ws.root).name);
    let declare = format!(
        "{}void dz_build_all_statics__();\n{}",
        namespace_open(&ws.module(ws.root).name),
        namespace_close(&ws.module(ws.root).name)
    );

    // The timing loop. Written here rather than in the shim because it is the harness,
    // not the language: a program that never runs a benchmark should not carry it.
    let timing = if mode == Mode::Benches {
        "\n\
         // Time one benchmark.\n\
         //\n\
         // Two things make a single measurement untrustworthy, and this answers both.\n\
         // A cheap body timed once measures the clock rather than the body, so the\n\
         // iteration count doubles until a batch lasts 50ms. And a machine running other\n\
         // work perturbs any one batch upward (never downward, since noise only ever\n\
         // adds time), so several batches are run and the **fastest** is reported. That is\n\
         // the closest thing to the body's own cost that a shared machine can show.\n\
         static void run_one(void (*body)()) {\n\
         \x20   const std::uint64_t target_ns = 50ull * 1000ull * 1000ull;\n\
         \x20   const int batches = 5;\n\
         \x20   // Warm up: first-call effects (cold caches, lazy page faults) belong to\n\
         \x20   // neither the language nor the benchmark.\n\
         \x20   body();\n\
         \x20   std::uint64_t iters = 1;\n\
         \x20   std::uint64_t elapsed = 0;\n\
         \x20   while (iters < (1ull << 32)) {\n\
         \x20       const std::uint64_t start = ::dz::rt::now_nanos();\n\
         \x20       for (std::uint64_t i = 0; i < iters; ++i) { body(); }\n\
         \x20       elapsed = ::dz::rt::now_nanos() - start;\n\
         \x20       if (elapsed >= target_ns) { break; }\n\
         \x20       iters *= 2;\n\
         \x20   }\n\
         \x20   double best = static_cast<double>(elapsed) / static_cast<double>(iters);\n\
         \x20   for (int b = 1; b < batches; ++b) {\n\
         \x20       const std::uint64_t start = ::dz::rt::now_nanos();\n\
         \x20       for (std::uint64_t i = 0; i < iters; ++i) { body(); }\n\
         \x20       const std::uint64_t took = ::dz::rt::now_nanos() - start;\n\
         \x20       const double per = static_cast<double>(took) /\n\
         \x20                          static_cast<double>(iters);\n\
         \x20       if (per < best) { best = per; }\n\
         \x20   }\n\
         \x20   std::printf(\"%.2f %llu\\n\", best,\n\
         \x20               static_cast<unsigned long long>(iters));\n\
         }\n"
    } else {
        ""
    };

    format!(
        "// Generated by the Dazzle compiler. Do not edit.\n\
         //\n\
         // One per invocation: a failing test panics, and a panic aborts, so running them\n\
         // in one process would lose every result after the first failure. The driver\n\
         // lists them and then runs each by name.\n\
         #include <cstdio>\n#include <cstring>\n#include <cstdint>\n#include <string>\n\
         #include \"dz_runtime.h\"\n#include \"dz_native.h\"\n{includes}\n{declare}{timing}\n\
         int main(int argc, char** argv) {{\n\
         \x20   ::dz::rt::native::process_start(argc, argv);\n\
         \x20   if (argc == 2 && std::strcmp(argv[1], \"--list\") == 0) {{\n\
         {list}\
         \x20       return 0;\n\
         \x20   }}\n\
         \x20   if (argc != 2) {{\n\
         \x20       std::fputs(\"usage: <binary> --list | <name>\\n\", stderr);\n\
         \x20       return 2;\n\
         \x20   }}\n\
         \x20   {root}::dz_build_all_statics__();\n\
         \x20   const std::string which(argv[1]);\n\
         {dispatch}\
         \x20   std::fprintf(stderr, \"nothing named %s\\n\", argv[1]);\n\
         \x20   return 2;\n\
         }}\n"
    )
}

// ---------------------------------------------------------------------------

/// A parameter's default argument: the expression, and the body whose arena holds it.
type ParamDefault<'a> = (&'a hir::Body, ExprId);

/// A call's arguments, rendered but not yet written out (spec §7.2, 18.49).
#[derive(Default)]
struct CapturedArgs {
    args: Vec<CapturedArg>,
    /// C++ already evaluates the values in order where they are used (a braced
    /// initialiser), so only hoisted statements can put one out of turn.
    sequenced: bool,
    /// Every argument is bound to a temporary before the call, whatever its order could
    /// show: the call of a `parallel` block, which runs on another thread, where only the
    /// call itself may run (spec §22.3).
    hold: bool,
}

struct CapturedArg {
    id: ExprId,
    /// Statements the argument needs before the line it is used on.
    pre: String,
    value: String,
    effects: bool,
    /// The same value wherever among the arguments it is evaluated.
    stable: bool,
    /// A place the callee works on — `construct`'s destination, an indexed container —
    /// rather than a value, so a temporary must refer to it, not copy it.
    place: bool,
    /// What it was rendered as, so it can be rendered again (`emit_args`).
    target: Option<Ty>,
    consume: bool,
}

impl CapturedArg {
    /// Everything but the rendered text, which the caller supplies.
    fn clone_shape(a: &CapturedArg) -> CapturedArg {
        CapturedArg {
            id: a.id,
            pre: String::new(),
            value: String::new(),
            effects: a.effects,
            stable: a.stable,
            place: a.place,
            target: a.target.clone(),
            consume: a.consume,
        }
    }
}

impl CapturedArgs {
    fn any_effects(&self) -> bool {
        self.args.iter().any(|a| a.effects)
    }
}

/// Where a construct that is a statement in C++ should leave the value it produces.
#[derive(Clone, Copy)]
enum Dest<'d> {
    /// Statement position: the value is discarded.
    None,
    /// Assign to this variable.
    Var(&'d str),
    /// Assign the *address* to this pointer variable. Used by `^T or …`, whose success
    /// type is a `&T`: a reference cannot be reseated, so the temporary is a pointer.
    Ptr(&'d str),
}

struct Emitter<'a> {
    ws: &'a Workspace,
    res: &'a Resolution,
    table: &'a TypeTable,
    hir: &'a Hir,
    map: &'a SourceMap,
    module: ModuleId,
    file: FileId,
    diags: Diagnostics,
    header: String,
    out: String,
    indent: usize,
    temp: u32,
    current_fn: String,
    last_line: u32,
    /// Lines written since the last `#line` directive (see [`Emitter::line`]).
    lines_since_directive: usize,
    /// The C++ standard being targeted, as a year: 17, 20, 23.
    standard: u32,
    /// The body being emitted. Every expression method reads types out of it.
    body: Option<&'a hir::Body>,
    /// One C++ name per local, by [`LocalId`]. Dazzle allows a `let` to shadow another in
    /// the same block and C++ does not, so the names are made unique once per body.
    names: Vec<String>,
    /// The C++ names that, in the body being emitted, hide a namespace-scope name of the
    /// same spelling: its locals, and the members of the class a method is in. A name of
    /// this module among them is written qualified (T-0121, [`Emitter::qualify`]).
    hiding: HashSet<String>,
    /// The place an assignment is writing, while it is emitted: an error's message written
    /// is not read, so it skips `checked_error` (T-0053).
    writing: Option<ExprId>,
    /// Which instantiations each module emits, with a concrete copy of every body
    /// (spec §8.4).
    mono: &'a dz_mono::Mono,
    /// Every struct's declaration by symbol, so an instance of a generic declared in
    /// another module can be emitted from its AST.
    struct_asts: &'a HashMap<SymbolId, (FileId, &'a StructDecl)>,
    /// The same for unions, whose instances are emitted the same way.
    union_asts: &'a HashMap<SymbolId, (FileId, &'a UnionDecl)>,
    /// The instance being emitted, if any. Its concrete bodies stand in for the template's
    /// in [`Emitter::find_body`], and its arguments are what its own fields are read with.
    instance: Option<&'a dz_mono::Instance>,
    /// The generic implementation being emitted, whose concrete bodies replace the
    /// templates' (spec §7.6, §8.4).
    impl_instance: Option<&'a dz_mono::ImplInstance>,
    /// The generic method instance being emitted: its body replaces the template's, and its
    /// receiver is a parameter named `self` rather than `*this` (spec §8.1, §8.4).
    method_instance: Option<&'a dz_mono::MethodInstance>,
    /// The instance of a trait's generic method being emitted, as one implementation has it
    /// (D-0108): its body replaces the implementation's template, or the trait's default.
    impl_method_instance: Option<&'a dz_mono::ImplMethodInstance>,
    /// Finished header text, by the namespace it belongs in.
    chunks: Vec<(ModuleId, String)>,
    /// Expressions already evaluated into a local of their own, by that local's name: the
    /// owners a hoisted view borrows from (`emit_args`).
    materialized: HashMap<ExprId, String>,
    /// Temporaries a `for`, `switch` or `if let` keeps a view of, by the `::dz::rt::Kept` slot
    /// each is built in where it stands (`keep_owners`, T-0178).
    kept: HashMap<ExprId, String>,
    /// The defaults of the calls whose arguments are being rendered, innermost last: a
    /// `DefaultArg` among them is the default of the innermost one's callee.
    callees: Vec<Vec<Option<ParamDefault<'a>>>>,
    /// How many owner locals and handle guards have been written, so a statement can tell
    /// whether it made one: an owner is scoped to its statement, a guard never is.
    owners_made: usize,
    guards_made: usize,
    /// Where in `out`, and at what indent, the reference-valued `or`s and `if`s being
    /// written began, innermost last: a `&` of a temporary on one of their branches holds
    /// its value in a slot declared there (see [`Emitter::ptr_expr`]).
    ref_starts: Vec<(usize, usize)>,
    /// Set by [`Emitter::parallel`] for the call it is about to render, and taken by
    /// [`Emitter::call`] for that call alone: every argument it evaluates is bound before it,
    /// so what is left to run on another thread is the call itself.
    hold_args: bool,
    /// The namespace `header` is currently being written for.
    header_ns: ModuleId,
    /// What an out-of-class definition's head starts with. Empty since T-0185, when an
    /// instance's definitions moved from headers, `inline`, to the one file that defines them.
    def_prefix: &'static str,
    /// The functions and methods written `#[inline]`, in every module, by file and name span,
    /// which is the span their checked body carries (spec §12.8). Every module's, not this
    /// one's: an instance of another module's generic is emitted here, and `std`'s
    /// `List::index` was compiled out of line in every program until it was.
    inline_fns: &'a HashSet<(FileId, Span)>,
    /// Those of them every call inlines in an optimised build (spec §12.8, r137): all but
    /// any that can reach itself through calls to others, which g++ refuses to force
    /// ([`forced_inline`]).
    forced_inline: &'a HashSet<(FileId, Span)>,
    /// The current body's loops that index a `List` through a view taken before them
    /// (T-0215), and the views of the loops being emitted: each list's local, and the C++
    /// name of its slice.
    loop_views: dz_flow::views::LoopViews,
    /// The current body's guards on an `Rc` that are left out, their handle bound by reference
    /// instead: nothing in their block kills it (spec §14.5, T-0002).
    unguarded: HashSet<ExprId>,
    views: Vec<(LocalId, String)>,
    /// Their definitions, and those of the module's associated constants, written into the
    /// header after everything else in it rather than into the module's own file, so every
    /// translation unit that calls them can inline them.
    inline_defs: String,
    /// Emit only the `#[inline]` bodies: set while an instance's bodies are emitted for a
    /// module after the one that defines them, which needs only those, in its header
    /// (T-0187). The rest used to be emitted again for every such module and thrown away.
    inline_only: bool,
    /// How many opening statements of the constructor about to be emitted its
    /// member-initialiser list already did, and the parameters those moved (T-0263).
    lifted_stmts: usize,
    lifted_params: Vec<LocalId>,
    /// [`Options::inline_instances`].
    inline_instances: bool,
    /// Name every type with its namespace, even this module's own. Set inside a union's
    /// methods, where the union's members — one per variant, named after the variant's
    /// struct — hide the structs of the same names (spec §7.5).
    qualify_all: bool,
    /// Program or tests (spec §19 M14). A `#[test]` function is emitted in one and left
    /// out of the other, so a program never carries its tests.
    mode: Mode,
    /// Whether `#line` directives are written (spec §16.3). Off, every place one would go
    /// is still tracked, so nothing else about the output changes.
    line_directives: bool,
    /// The types reflected on, shared by every module's emitter (spec §13).
    reflect: &'a reflect::Shared,
    /// The `_DEF` guard of every instance body some module's file already defines, across
    /// the whole program (T-0185). The first module to need a body defines it; the prelude
    /// comes first, so `std`'s own instances stay in `std.cpp`, the same for every program.
    defined: &'a std::cell::RefCell<HashSet<String>>,
    /// Instance bodies this module's file defines, each in its generic's namespace.
    cpp_chunks: Vec<(ModuleId, String)>,
    /// The module this emitter writes the files of. `module` changes while an instance is
    /// emitted in its generic's namespace; this does not.
    emitting: ModuleId,
    /// Instance bodies a module not emitted this time defines, by `_DEF` guard (T-0197).
    claimed: &'a HashMap<String, ModuleId>,
    /// Every instance body this module placed, and whether it defines it.
    placed: Vec<(String, bool)>,
    /// Where each allocation goes, when regions are on (spec §14.6, T-0117); `None` puts
    /// everything on the heap, as the program wrote it.
    placements: Option<&'a Placements>,
    /// The current body's placements, found by its owner: an instance from `dz_mono` is a
    /// copy of its generic body, with the same expression and block ids.
    placement: Option<&'a BodyPlacement>,
    /// The current body's blocks that declare a region.
    regions: Vec<BlockId>,
    /// How many `unsafe` blocks enclose what is being emitted, counting an `unsafe fn`'s
    /// body as one. Only there may `or unreachable` hand the optimiser its assumption
    /// (spec §9.4, D-0094 point 4).
    unsafe_depth: u32,
    /// While a `const`'s or a `static`'s value is written, the byte arrays its `str` literals
    /// point at, and the name they are named after. A `str` made from a `const char*` is a
    /// cast, which C++ does not evaluate while compiling: clang then built the value when
    /// the program started, behind a guard from libstdc++.
    constant_text: Option<(String, Vec<String>)>,
    /// Statics to drop in reverse declaration order, flagged if also dropped by workers.
    celled_statics: Vec<(String, bool)>,
    /// This module's statics that take code to build, in the order they were declared, for
    /// the module's `dz_build_statics__` to build before `main` (spec §7.7, T-0166).
    built_statics: Vec<(String, bool)>,
    /// This module's free functions that nothing outside its own `.cpp` can call, which
    /// are defined `static` there (T-0221); see [`Emitter::file_local_fns`].
    file_local: HashSet<SymbolId>,
    /// Their declarations, written at the top of the `.cpp` rather than in the header.
    local_protos: String,
    /// The place `or_in_place` last read a value out of, `_dz_res3.value`: a temporary of
    /// the statement's own block that nothing reads again, so a `let` it initialises can
    /// name it rather than move out of it (see `StmtKind::Let`).
    in_place_source: Option<String>,
    /// The current body's locals that are moved out before anything can leave their
    /// block, built in storage C++ never destroys ([`Emitter::moved_out_locals`]).
    moved_locals: Vec<LocalId>,
    /// Set by a `let` of such a local whose value `or_in_place` reads where it is: the
    /// result or optional holding it goes in storage C++ never destroys too.
    keep_holder: bool,
    /// While a function's body is emitted, the locations it passes, each declared once at
    /// the top of the body as a `static constexpr` constant (T-0220): the field list a
    /// location is built from, and the constant's name. `None` outside a body, where a
    /// location is the temporary it always was.
    site_consts: Option<Vec<(String, String)>>,
}

impl<'a> Emitter<'a> {
    // --- plumbing ----------------------------------------------------------

    fn unsupported(&mut self, span: Span, what: &str, owner: &str) {
        self.diags.push(
            Diagnostic::error(codes::CODEGEN_UNSUPPORTED, format!("{what} is not generated yet"))
                .at(self.file, span, "no C++ is emitted for this")
                .with_help(format!("{owner} — see the deferral register in docs/tasks/")),
        );
    }

    /// The body being emitted. Its lifetime is the arena's, not `self`'s, so reading a
    /// node does not borrow the emitter.
    fn cur(&self) -> &'a hir::Body {
        self.body.expect("no body is being emitted")
    }

    fn line(&mut self, text: &str) {
        // Every line a statement writes maps to the statement's own `.dz` line, not only
        // its first: a hoisted temporary pushes the statement itself down a line, and a
        // `#location` default reads the line C++ thinks the call is on (spec §12.7, §16.3).
        // A line of braces alone has nothing to report.
        if self.lines_since_directive > 0
            && self.last_line != 0
            && !text.trim().chars().all(|c| matches!(c, '{' | '}' | ' ' | ';'))
        {
            self.repeat_directive();
        }
        self.raw_line(text);
    }

    fn raw_line(&mut self, text: &str) {
        for _ in 0..self.indent {
            self.out.push_str("    ");
        }
        self.out.push_str(text);
        self.out.push('\n');
        self.lines_since_directive += 1;
    }

    fn repeat_directive(&mut self) {
        if !self.line_directives {
            return;
        }
        let path = self.map.get(self.file).name().replace('\\', "/");
        self.out.push_str(&format!("#line {} \"{path}\"\n", self.last_line));
        self.lines_since_directive = 0;
    }

    /// Emit a `#line` directive so this statement maps back to `.dz` (spec §16.3).
    fn line_directive(&mut self, span: Span) {
        let loc = self.map.get(self.file).location(span.start as usize);
        if loc.line == self.last_line {
            return;
        }
        self.last_line = loc.line;
        self.repeat_directive();
    }

    /// Where `span` is, as a `::dz::rt::SourceLocation`. Inside a function's body it is the
    /// name of a constant the body declares at its top: the runtime's checks (an index, a
    /// division, a panic) take it by `const&`, so a check passes the constant's address and
    /// stores nothing until it fails, where it built the location on the stack before every
    /// check, on g++ ahead of the test (T-0220). A Dazzle function's `loc: SourceLocation`
    /// stays a value, copied from the constant: taken by `const&` too, it stopped g++
    /// inlining `String::push_str` into `json`'s writer, 3% more instructions. Outside a body
    /// (a field's default, a constant) it is the temporary it always was.
    fn source_location(&mut self, span: Span) -> String {
        let f = self.map.get(self.file);
        let loc = f.location(span.start as usize);
        let fields = format!(
            "\"{}\", \"{}\", {}, {}",
            f.name().replace('\\', "/"),
            self.current_fn,
            loc.line,
            loc.column
        );
        let Some(sites) = &mut self.site_consts else {
            return format!("::dz::rt::SourceLocation{{{fields}}}");
        };
        if let Some((_, name)) = sites.iter().find(|(f, _)| *f == fields) {
            return name.clone();
        }
        let name = format!("_dz_loc{}", sites.len());
        sites.push((fields, name.clone()));
        name
    }

    /// A struct's signature, borrowed from the table. It holds every method's signature,
    /// and copying it for each struct and constructor emitted was an eighth of a large
    /// build's emitting (T-0187).
    fn struct_sig_or_empty(&self, sym: SymbolId) -> std::borrow::Cow<'a, dz_check::StructSig> {
        let table: &'a TypeTable = self.table;
        match table.struct_sig(sym) {
            Some(s) => std::borrow::Cow::Borrowed(s),
            None => std::borrow::Cow::Owned(Default::default()),
        }
    }

    fn fresh(&mut self, prefix: &str) -> String {
        self.temp += 1;
        format!("_dz_{prefix}{}", self.temp)
    }

    /// Run `f` with the output diverted, returning what it wrote and what it returned.
    ///
    /// Used where hoisted statements cannot simply precede the line being built: a `while`
    /// condition is re-evaluated every iteration, so its hoisted work has to go *inside*
    /// the loop rather than before it.
    fn capture<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> (String, R) {
        let saved = std::mem::take(&mut self.out);
        let saved_indent = std::mem::replace(&mut self.indent, 0);
        // Places in the text set aside, which the captured text cannot reach.
        let saved_starts = std::mem::take(&mut self.ref_starts);
        let value = f(self);
        self.ref_starts = saved_starts;
        self.indent = saved_indent;
        let written = std::mem::replace(&mut self.out, saved);
        (written, value)
    }

    /// A value whose hoisted statements have nowhere to go before it: a constant, a field
    /// default, a default argument. C++ allows only an expression in each, so the work
    /// becomes a lambda called on the spot — `[]() { …; return value; }()` — which is an
    /// expression and runs exactly where the value is needed.
    fn immediately_invoked(pre: &str, value: &str) -> String {
        let mut s = "[]() {\n".to_owned();
        for l in pre.lines() {
            // A `#line` directive must start its line.
            if !l.starts_with("#line ") {
                s.push_str("    ");
            }
            s.push_str(l);
            s.push('\n');
        }
        let _ = writeln!(s, "    return {value};");
        s.push_str("}()");
        s
    }

    /// Write a block captured by [`Emitter::capture`] at the current indentation.
    fn write_captured(&mut self, text: &str) {
        // The captured text already repeats its directives where it needs them.
        for l in text.lines() {
            if l.starts_with("#line ") {
                self.out.push_str(l);
                self.out.push('\n');
                self.lines_since_directive = 0;
            } else {
                self.raw_line(l);
            }
        }
    }

    // --- module ------------------------------------------------------------

    fn module(&mut self, files: &[ParsedFile]) {
        self.reject_trait_objects();
        self.file_local = self.file_local_fns(files);
        let mut own_types: Vec<(FileId, &Item, SymbolId)> = Vec::new();
        let mut functions: Vec<(FileId, &Item)> = Vec::new();
        for pf in files {
            for item in &pf.ast.items {
                match &item.kind {
                    // Removed by the driver before this phase (spec §12.10).
                    ItemKind::CfgIf(_) => {}
                    // A generic declaration is a template: only its instances are emitted,
                    // each under its own name (spec §8.4).
                    ItemKind::Struct(s) if !s.generics.is_empty() => {}
                    ItemKind::Union(u) if !u.generics.is_empty() => {}
                    ItemKind::Struct(_) | ItemKind::Enum(_) | ItemKind::Union(_) => {
                        if let Some(sym) = self.symbol_of(item) {
                            own_types.push((pf.file, item, sym));
                        }
                    }
                    // A `#[test]` or `#[bench]` belongs to its own binary and to nothing
                    // else: a program must not carry them (spec §19 M14, M15).
                    ItemKind::Fn(_) if self.excluded(item) => {}
                    ItemKind::Fn(_) | ItemKind::Const(_) | ItemKind::Static(_) => {
                        functions.push((pf.file, item))
                    }
                    // Implementations are emitted from the checker's table, below.
                    ItemKind::Trait(_)
                    | ItemKind::Impl(_)
                    | ItemKind::Macro(_)
                    | ItemKind::MacroInvocation(_)
                    | ItemKind::Error => {}
                }
            }
        }

        // Types are declared before anything stores them by value — the module's own and
        // its instances in one order, since either may hold the other.
        let mono = self.mono;
        let instances: Vec<&'a dz_mono::Instance> =
            mono.module(self.module).map(|m| m.types.iter().collect()).unwrap_or_default();
        let mut nodes: Vec<(SymbolId, Vec<Ty>)> =
            own_types.iter().map(|(_, _, s)| (*s, Vec::new())).collect();
        nodes.extend(instances.iter().map(|i| (i.sym, i.args.clone())));
        self.forward_decls(&own_types, &instances);
        // Enums store nothing and their values are folded integers, so they can come first.
        // Then every constant a struct could need — a field default names one, a `switch`
        // in a constant's own value reads an enum constant — which is any constant whose
        // type does not itself need a struct or union to be complete. In the order they
        // use each other, since Dazzle has no declaration order (spec §3).
        for &(file, item, sym) in &own_types {
            if let ItemKind::Enum(e) = &item.kind {
                self.file = file;
                self.enum_decl(e, sym);
            }
        }
        // Trait objects are handles a struct may hold by value, so they come before types.
        let traits: Vec<SymbolId> = files
            .iter()
            .flat_map(|pf| pf.ast.items.iter())
            .filter(|item| matches!(item.kind, ItemKind::Trait(_)))
            .filter_map(|item| match &item.kind {
                ItemKind::Trait(t) => self.res.lookup(self.module, &t.name.name),
                _ => None,
            })
            .filter(|t| self.object_safe(*t))
            .collect();
        self.trait_object_decls(&traits);
        let consts: Vec<(FileId, SymbolId)> = functions
            .iter()
            .filter(|(_, item)| matches!(item.kind, ItemKind::Const(_)))
            .filter_map(|(file, item)| Some((*file, self.symbol_of(item)?)))
            .collect();
        let (early, late): (Vec<_>, Vec<_>) =
            self.order_consts(consts).into_iter().partition(|(_, sym)| self.const_is_early(*sym));
        let any_early = !early.is_empty();
        for (file, sym) in early {
            self.file = file;
            self.const_decl(sym);
        }
        if any_early {
            self.header.push('\n');
        }
        self.field_default_prototypes(&own_types);
        for i in self.sort_types(&nodes) {
            match own_types.get(i) {
                Some(&(file, item, sym)) => {
                    self.file = file;
                    match &item.kind {
                        ItemKind::Struct(s) => self.struct_decl(s, sym, &[]),
                        ItemKind::Union(u) => self.union_decl(u, sym, &[]),
                        _ => {}
                    }
                }
                None => self.instance_decl(instances[i - own_types.len()]),
            }
        }
        for (file, sym) in late {
            self.file = file;
            self.const_decl(sym);
        }
        for (file, item) in &functions {
            self.file = *file;
            let Some(sym) = self.symbol_of(item) else { continue };
            match &item.kind {
                // A template; its instances are emitted below.
                ItemKind::Fn(f) if !f.generics.is_empty() => {}
                // The checker allows a module-level function without a body only as `std`'s
                // `extern fn` (spec §7.2).
                ItemKind::Fn(f) if f.is_extern => self.extern_fn(sym, &f.name.name),
                ItemKind::Fn(f) => self.free_fn(sym, &f.name.name),
                _ => {}
            }
        }
        self.impl_prototypes();
        self.impl_vtables();
        // Statics after the vtables: every type they hold is complete by now, their
        // initialisers are constants, and an allocator's hidden vtable member is one only
        // once its `constexpr` vtable is defined, so `HEAP` needs no code run to set it
        // (spec §7.7, D-0103).
        for (file, item) in &functions {
            if let ItemKind::Static(_) = &item.kind {
                self.file = *file;
                let thread_local = item.attrs.iter().any(|a| a.name.name == "thread_local");
                if let Some(sym) = self.symbol_of(item) {
                    self.static_decl(sym, thread_local);
                }
            }
        }
        self.trait_object_bodies(&traits);
        // Member bodies come last so they can call anything in the module.
        for &(file, item, sym) in &own_types {
            self.file = file;
            match &item.kind {
                ItemKind::Struct(s) => self.struct_bodies(s, sym, &[]),
                ItemKind::Union(u) => self.union_bodies(u, sym, &[]),
                _ => {}
            }
        }
        self.impl_definitions();
        self.instance_definitions();
        // Last, so every type is complete and every function declared (spec §12.8).
        let defs = std::mem::take(&mut self.inline_defs);
        if !defs.is_empty() {
            self.switch_ns(self.module);
            self.header.push_str(&defs);
        }
    }

    /// Can this constant be defined before the module's structs and unions? Only if its type
    /// needs none of them complete: a primitive, a string, an enum, or a pointer.
    fn const_is_early(&self, sym: SymbolId) -> bool {
        fn early(table: &TypeTable, ty: &Ty) -> bool {
            match ty {
                Ty::Bool
                | Ty::Char
                | Ty::Int(_)
                | Ty::Float(_)
                | Ty::Str
                | Ty::ConstStr
                | Ty::CStr
                | Ty::ConstCStr
                | Ty::RawCStr
                | Ty::Ptr { .. }
                | Ty::Fn { .. } => true,
                Ty::Array { elem, .. } => early(table, elem),
                Ty::Named { sym, .. } => matches!(table.get(*sym), Some(ItemSig::Enum { .. })),
                _ => false,
            }
        }
        matches!(self.table.get(sym), Some(ItemSig::Const(t)) if early(self.table, t))
    }

    /// Constants in an order where each follows the constants its value names.
    fn order_consts(&self, consts: Vec<(FileId, SymbolId)>) -> Vec<(FileId, SymbolId)> {
        fn visit(
            e: &Emitter<'_>,
            i: usize,
            consts: &[(FileId, SymbolId)],
            state: &mut [u8],
            out: &mut Vec<(FileId, SymbolId)>,
        ) {
            // 1: on the stack. A cycle between constants was reported by the checker.
            if state[i] != 0 {
                return;
            }
            state[i] = 1;
            if let Some(body) = e.find_body(&BodyOwner::Const(consts[i].1)) {
                for x in &body.exprs {
                    if let hir::ExprKind::Const(used) = x.kind {
                        if let Some(j) = consts.iter().position(|(_, s)| *s == used) {
                            visit(e, j, consts, state, out);
                        }
                    }
                }
            }
            state[i] = 2;
            out.push(consts[i]);
        }
        let mut state = vec![0u8; consts.len()];
        let mut out = Vec::with_capacity(consts.len());
        for i in 0..consts.len() {
            visit(self, i, &consts, &mut state, &mut out);
        }
        out
    }

    /// Declare every type before defining any. `sort_types` orders definitions by what they
    /// store by value, but a type may also *mention* one declared after it — `List<T>`'s
    /// `iter()` returns a `ListIterator<T>`, which points back at the `List<T>` — and a
    /// member's signature only needs the name. Dazzle has no declaration order (spec §3),
    /// so every name is made visible up front rather than chasing the cycles.
    fn forward_decls(
        &mut self,
        own_types: &[(FileId, &Item, SymbolId)],
        instances: &[&'a dz_mono::Instance],
    ) {
        let mut any = false;
        for &(_, item, sym) in own_types {
            let line = match &item.kind {
                ItemKind::Struct(s) => format!("struct {};", self.struct_cpp_name(s, sym, &[])),
                ItemKind::Union(u) => format!("struct {};", sanitize(&u.name.name)),
                ItemKind::Enum(e) => {
                    let backing = match self.table.get(sym) {
                        Some(ItemSig::Enum { backing, .. }) => int_name(*backing),
                        _ => "int32_t",
                    };
                    format!("enum class {} : {backing};", sanitize(&e.name.name))
                }
                _ => continue,
            };
            let _ = writeln!(self.header, "{line}");
            any = true;
        }
        for &inst in instances {
            if !self.struct_asts.contains_key(&inst.sym) && !self.union_asts.contains_key(&inst.sym)
            {
                continue;
            }
            // In the generic's own namespace, where its definition will go. Repeating a
            // declaration is harmless, so unlike the definition this needs no guard.
            self.with_instance(inst, |e| {
                let name = e.instance_name(inst.sym, &inst.args);
                let _ = writeln!(e.header, "struct {name};");
            });
            any = true;
        }
        if any {
            self.header.push('\n');
        }
    }

    // --- implementations (spec §7.6) -------------------------------------------
    //
    // An implementation's methods are free functions taking the receiver first. They
    // cannot be C++ members: the type may be declared in another module's header, which
    // C++ cannot reopen, or be `float`, which has no members at all. `Drop` and `Copy` are
    // the exception — they are the struct's destructor and copy constructor, and the rule
    // that they live with the struct is what makes that possible.

    /// The module's own non-generic implementations, each with its method names: those
    /// the `impl` writes, then the trait defaults it inherits.
    fn own_impls(&self) -> Vec<(usize, Vec<String>)> {
        let mono = self.mono;
        let defaults: Vec<&hir::Body> =
            mono.module(self.module).map(|m| m.defaults.iter().collect()).unwrap_or_default();
        self.table
            .impls()
            .iter()
            .enumerate()
            .filter(|(_, imp)| {
                imp.module == self.module && imp.generics.is_empty() && !self.is_special_impl(imp)
            })
            .map(|(idx, imp)| {
                // A method with type parameters of its own is an instance per call (D-0108).
                let mut names: Vec<String> = imp
                    .method_order
                    .iter()
                    .filter(|n| !imp.methods.get(*n).is_some_and(|m| m.is_generic()))
                    .cloned()
                    .collect();
                for b in &defaults {
                    if let BodyOwner::ImplMethod { imp: i, name } = &b.owner {
                        if *i as usize == idx {
                            names.push(name.clone());
                        }
                    }
                }
                (idx, names)
            })
            .collect()
    }

    fn is_special_impl(&self, imp: &dz_check::ImplSig) -> bool {
        let t = Some(imp.trait_ref.trait_sym);
        t == self.table.prelude_trait_named("Drop") || t == self.table.prelude_trait_named("Clone")
    }

    fn impl_prototypes(&mut self) {
        let empty = HashMap::new();
        for (idx, names) in self.own_impls() {
            for name in names {
                let owner = BodyOwner::ImplMethod { imp: idx as u32, name: name.clone() };
                let fname = self.impl_fn_name(idx, &empty, &name);
                if let Some(head) = self.impl_fn_head(&owner, &fname) {
                    let _ = writeln!(self.header, "{head};");
                }
            }
        }
    }

    fn impl_definitions(&mut self) {
        let empty = HashMap::new();
        for (idx, names) in self.own_impls() {
            for name in names {
                let owner = BodyOwner::ImplMethod { imp: idx as u32, name: name.clone() };
                let fname = self.impl_fn_name(idx, &empty, &name);
                let Some(body) = self.find_body(&owner) else { continue };
                self.file = body.file;
                let Some(head) = self.impl_fn_head(&owner, &fname) else { continue };
                self.current_fn = fname;
                self.emit_body(&owner, &format!("{}{head} {{", self.def_prefix));
            }
        }
    }

    /// `Mul_f32__generics_Vec2__mul`: the trait with its arguments, the type, the method —
    /// readable, since it is what a debugger and a profiler show (spec §16.2).
    fn impl_fn_name(&self, idx: usize, map: &HashMap<u32, Ty>, method: &str) -> String {
        let imp = &self.table.impls()[idx];
        let self_ty = self.table.subst(&imp.self_ty, map);
        let trait_name = &self.res.symbol(imp.trait_ref.trait_sym).name;
        let args: Vec<String> = imp
            .trait_ref
            .args
            .iter()
            .map(|a| self.mangle(&self.table.subst_with(a, map, Some(&self_ty))))
            .collect();
        let tr = if args.is_empty() {
            trait_name.clone()
        } else {
            format!("{trait_name}_{}", args.join("_"))
        };
        format!("{tr}__{}__{method}", self.mangle(&self_ty))
    }

    /// An implementation's function, qualified relative to the namespace being written.
    fn qualify_impl_fn(&self, idx: usize, map: &HashMap<u32, Ty>, method: &str) -> String {
        let name = self.impl_fn_name(idx, map, method);
        let home = self.table.impls()[idx].module;
        if home == self.module {
            name
        } else {
            format!("{}::{name}", qualified_namespace(&self.ws.module(home).name))
        }
    }

    /// `Ret name(const T& self, params…)`: the receiver is an ordinary first parameter,
    /// `const` unless the method takes `&mut self`.
    fn impl_fn_head(&mut self, owner: &BodyOwner, name: &str) -> Option<String> {
        let body = self.find_body(owner)?;
        // A function with no receiver, `fn zero() -> Self`, takes only its parameters
        // (spec §7.6).
        let takes_self = body.params.first().is_some_and(|p| body.local(*p).name == "self");
        if !takes_self {
            let ret = self.body_ret_ty(owner);
            let params = self.decl_params(owner);
            return Some(format!("{ret} {name}({params})"));
        }
        let recv = body.params.first().map(|p| body.local(*p))?;
        let recv_ty = self.cpp_ty(&recv.ty);
        let recv_ty = if recv.mutable { recv_ty } else { const_of(&recv_ty) };
        let ret = self.body_ret_ty(owner);
        let rest = self.decl_params(owner);
        // A member function's `this` is implicit and never "unused"; this parameter is not,
        // and a method that ignores its receiver must not warn (invariant 7).
        let recv = format!("[[maybe_unused]] {recv_ty}& self");
        let params = if rest.is_empty() { recv } else { format!("{recv}, {rest}") };
        Some(format!("{ret} {name}({params})"))
    }

    /// The function a trait method call reaches (spec §7.6), or `None` for a type's own
    /// method, which is a C++ member. Decided here rather than by the checker because a
    /// call written against a bound (`T: Mul<f32>`) has a concrete receiver only once it is
    /// an instance — and this body is one.
    fn impl_target(
        &self,
        recv: ExprId,
        owner: SymbolId,
        name: &str,
        args: &[ExprId],
        ret: &Ty,
    ) -> Option<String> {
        if self.res.symbol(owner).kind != dz_resolve::SymbolKind::Trait {
            return None;
        }
        let body = self.cur();
        let recv_ty = body.ty(recv).peeled().clone();
        let arg = args.first().map(|a| body.ty(*a).clone());
        let (idx, map) = self.table.resolve_impl(owner, &recv_ty, name, arg.as_ref(), Some(ret))?;
        Some(self.qualify_impl_fn(idx, &map, name))
    }

    fn with_impl_instance(&mut self, inst: &'a dz_mono::ImplInstance, f: impl FnOnce(&mut Self)) {
        let home = self.table.impls()[inst.imp].module;
        let saved = (self.module, self.impl_instance, self.file);
        self.switch_ns(home);
        self.module = home;
        self.impl_instance = Some(inst);
        self.file = self.table.impls()[inst.imp].file;
        f(self);
        (self.module, self.impl_instance, self.file) = saved;
        self.switch_ns(saved.0);
    }

    /// A generic implementation's functions for one set of arguments: prototypes, then
    /// `inline` definitions, each behind its own include guard like any instance (§8.4).
    fn impl_instance_fns(&mut self, inst: &dz_mono::ImplInstance, bodies: bool) {
        let imp = &self.table.impls()[inst.imp];
        let map: HashMap<u32, Ty> =
            imp.generics.iter().map(|g| g.param.id).zip(inst.args.iter().cloned()).collect();
        let stem = file_stem(&self.ws.module(imp.module).name);
        let names: Vec<String> = inst
            .bodies
            .iter()
            .filter_map(|b| match &b.owner {
                BodyOwner::ImplMethod { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect();
        for name in names {
            let owner = BodyOwner::ImplMethod { imp: inst.imp as u32, name: name.clone() };
            let fname = self.impl_fn_name(inst.imp, &map, &name);
            if !bodies {
                let Some(head) = self.impl_fn_head(&owner, &fname) else { continue };
                let guard = format!("DZ_INST_{stem}_{fname}_DECL");
                let _ = writeln!(
                    self.header,
                    "#ifndef {guard}\n#define {guard}\n{head};\n#endif  // {guard}\n"
                );
                continue;
            }
            let Some(head) = self.impl_fn_head(&owner, &fname) else { continue };
            self.current_fn = fname.clone();
            let guard = format!("DZ_INST_{stem}_{fname}_DEF");
            self.place_instance_body(guard, |e| e.emit_body(&owner, &format!("{head} {{")));
        }
    }

    // --- trait objects (spec §7.6, §18.6) ---------------------------------------

    /// Can a `^Trait` of this trait exist? Its methods must be callable knowing nothing
    /// but the vtable: no parameters of the trait's own, no associated types, every method
    /// taking a receiver, and `Self` nowhere but the receiver. A method with type parameters
    /// of its own has no slot and is not called through a handle (D-0108), so it does not
    /// count.
    fn object_safe(&self, sym: SymbolId) -> bool {
        if !self.table.type_params(sym).is_empty() {
            return false;
        }
        let Some(ItemSig::Trait(t)) = self.table.get(sym) else { return false };
        t.assoc_types.is_empty()
            && t.methods.values().filter(|m| m.generics.is_empty()).all(|m| {
                m.takes_self.is_some()
                    && !mentions_self(&m.ret)
                    && !m.params.iter().any(|p| mentions_self(&p.ty))
            })
    }

    /// The trait `inner` names, when a pointer or reference to it is a trait object.
    fn trait_object(&self, inner: &Ty) -> Option<SymbolId> {
        match inner {
            Ty::Named { sym, args }
                if args.is_empty()
                    && self.res.symbol(*sym).kind == dz_resolve::SymbolKind::Trait =>
            {
                Some(*sym)
            }
            _ => None,
        }
    }

    /// `Shape__dyn`, qualified from where it is written.
    fn dyn_name(&self, sym: SymbolId) -> String {
        format!("{}__dyn", self.qualify(sym))
    }

    /// A trait's methods in declaration order, with the name each is called by: the slots of
    /// its vtable, so not a method with type parameters of its own, which has none (D-0108).
    fn trait_methods(&self, sym: SymbolId) -> Vec<(String, dz_check::FnSig)> {
        let Some(ItemSig::Trait(t)) = self.table.get(sym) else { return Vec::new() };
        t.method_keys
            .iter()
            .filter_map(|k| {
                let sig = t.methods.get(k)?.clone();
                if sig.is_generic() {
                    return None;
                }
                let name = t
                    .overloads
                    .iter()
                    .find(|(_, keys)| keys.contains(k))
                    .map_or_else(|| k.clone(), |(n, _)| n.clone());
                Some((name, sig))
            })
            .collect()
    }

    /// The C++ return type and parameter list of a trait method as the vtable calls it.
    fn dyn_signature(&mut self, sig: &dz_check::FnSig) -> (String, Vec<String>) {
        let ret = self.cpp_ty(&sig.ret);
        let ret = if sig.fallible { format!("::dz::rt::Res<{ret}>") } else { ret };
        let mut params: Vec<String> = sig.params.iter().map(|p| self.cpp_ty(&p.ty)).collect();
        // The slot takes where its result goes, as every implementation does: both are
        // decided by the trait's signature (spec §14.6, T-0117 stage 2).
        if self.passes_result(&sig.ret) {
            params.push(self.allocator_ty());
        }
        (ret, params)
    }

    /// The vtable and handle of each object-safe trait this module declares, before any
    /// type that might hold a handle by value. Members are declared here and defined by
    /// [`Emitter::trait_object_bodies`], once every type they mention is complete.
    fn trait_object_decls(&mut self, traits: &[SymbolId]) {
        for &sym in traits {
            let name = sanitize(&self.res.symbol(sym).name);
            let methods = self.trait_methods(sym);
            // A method may take or return the trait's own handle, `fn parent(&self) -> ^mut
            // Node`, which a function pointer's signature may name while it is incomplete.
            let _ = writeln!(self.header, "struct {name}__dyn;");
            let _ = writeln!(self.header, "struct {name}__vtable {{");
            for (m, sig) in &methods {
                let (ret, params) = self.dyn_signature(sig);
                let recv = if sig.takes_self == Some(true) { "void*" } else { "const void*" };
                let mut all = vec![recv.to_owned()];
                all.extend(params);
                let _ = writeln!(self.header, "    {ret} (*{})({});", sanitize(m), all.join(", "));
            }
            self.header.push_str("};\n\n");
            // `Allocator`'s handle is one word; every other trait's is two (D-0103).
            let base = if self.thin_trait(sym) { "ThinDyn" } else { "Dyn" };
            let _ =
                writeln!(self.header, "struct {name}__dyn : ::dz::rt::{base}<{name}__vtable> {{");
            let _ = writeln!(self.header, "    using {base}::{base};");
            // `&(handle)` where a handle is wanted: the same object, not a pointer to one.
            let _ = writeln!(
                self.header,
                "    {name}__dyn(const {name}__dyn* h) : {base}(*h) {{}}\n    \
                 {name}__dyn(const {name}__dyn& h) = default;\n    \
                 {name}__dyn& operator=(const {name}__dyn& h) = default;\n    \
                 const {name}__dyn& operator*() const {{ return *this; }}"
            );
            // No defaults here either: `a.alloc(8)` through a handle writes the trait's
            // default for each argument it leaves out, as any call does (spec §7.6).
            for (m, sig) in &methods {
                let (ret, params) = self.dyn_signature(sig);
                let list: Vec<String> =
                    params.iter().enumerate().map(|(i, t)| format!("{t} a{i}")).collect();
                let _ =
                    writeln!(self.header, "    {ret} {}({}) const;", sanitize(m), list.join(", "));
            }
            self.header.push_str("};\n\n");
        }
    }

    /// Written after [`Emitter::impl_vtables`], since a region's direct call names its
    /// vtable and its implementation.
    fn trait_object_bodies(&mut self, traits: &[SymbolId]) {
        let empty = HashMap::new();
        for &sym in traits {
            let name = sanitize(&self.res.symbol(sym).name);
            let region = self.region_allocator(sym);
            // A thin handle reads its vtable from the object's first word (D-0103).
            let vt_of = if self.thin_trait(sym) { "vt()" } else { "vt" };
            for (m, sig) in self.trait_methods(sym) {
                let (ret, params) = self.dyn_signature(&sig);
                let list: Vec<String> =
                    params.iter().enumerate().map(|(i, t)| format!("{t} a{i}")).collect();
                let rest: Vec<String> = (0..params.len()).map(|i| format!("a{i}")).collect();
                let mut args = vec!["data".to_owned()];
                args.extend(rest.iter().cloned());
                let call = format!("return {vt_of}->{}({});", sanitize(&m), args.join(", "));
                let body = match &region {
                    Some((idx, arena)) => {
                        let vt = format!("{}__vtable", self.qualify(sym));
                        let ptr = if sig.takes_self == Some(true) {
                            format!("{arena}*")
                        } else {
                            format!("{}*", const_of(arena))
                        };
                        let f = self.qualify_impl_fn(*idx, &empty, &m);
                        let mut direct = vec![format!("*static_cast<{ptr}>(data)")];
                        direct.extend(rest);
                        format!(
                            "\n    if ({vt_of} == dz_vtable(static_cast<const {vt}*>(nullptr), \
                             static_cast<const {arena}*>(nullptr))) {{\n        \
                             return {f}({});\n    }}\n    {call}\n",
                            direct.join(", ")
                        )
                    }
                    None => format!(" {call} "),
                };
                let _ = writeln!(
                    self.header,
                    "inline {ret} {name}__dyn::{}({}) const {{{body}}}",
                    sanitize(&m),
                    list.join(", ")
                );
            }
        }
    }

    /// The region arena's implementation of `Allocator`, when regions are on and `trait_sym`
    /// is `Allocator`. An allocation in a region is then a direct call rather than one
    /// through the vtable, so the C++ compiler can inline its pointer bump wherever it sees
    /// the arena's body: in `std`, where the containers are (spec §14.6, T-0151). Other
    /// allocators still go through the vtable.
    fn region_allocator(&mut self, trait_sym: SymbolId) -> Option<(usize, String)> {
        self.placements?;
        if self.res.lookup(self.res.prelude, "Allocator") != Some(trait_sym) {
            return None;
        }
        let arena = self.res.lookup(self.res.prelude, "ScopeArena")?;
        let idx = self.own_impls().into_iter().map(|(idx, _)| idx).find(|&idx| {
            let imp = &self.table.impls()[idx];
            imp.trait_ref.trait_sym == trait_sym
                && matches!(&imp.self_ty, Ty::Named { sym, .. } if *sym == arena)
        })?;
        let self_ty = self.table.impls()[idx].self_ty.clone();
        Some((idx, self.cpp_ty(&self_ty)))
    }

    /// Whether a `^Trait` of this trait is one word, the object's address, with the vtable
    /// the object's first member: `Allocator`'s is, which is what makes a container's
    /// allocator, and every placed call's hidden result, one word (D-0103).
    fn thin_trait(&self, sym: SymbolId) -> bool {
        self.res.lookup(self.res.prelude, "Allocator") == Some(sym)
    }

    /// The thin trait the struct `sym` implements, whose vtable it then holds as its first
    /// member. The checker allows only a plain struct of the implementation's own module to
    /// implement one (`DZ0587`), so it is never generic and has no base or `virtual`.
    fn thin_impl(&self, sym: SymbolId) -> Option<SymbolId> {
        // [`Self::thin_trait`]'s one trait, looked up once rather than for every
        // implementation: by name, that was a tenth of a 100-module front end.
        let thin = self.res.lookup(self.res.prelude, "Allocator")?;
        self.table
            .impls()
            .iter()
            .find(|imp| {
                imp.trait_ref.trait_sym == thin
                    && matches!(&imp.self_ty, Ty::Named { sym: s, args } if *s == sym && args.is_empty())
            })
            .map(|imp| imp.trait_ref.trait_sym)
    }

    /// Each implementation of an object-safe trait gives its vtable, found by the handle
    /// through argument-dependent lookup (spec §7.6). `+[]` makes each entry a plain
    /// function pointer; it calls the implementation's own function with the receiver cast
    /// back to the type it is.
    fn impl_vtables(&mut self) {
        let empty = HashMap::new();
        for (idx, _) in self.own_impls() {
            let imp = self.table.impls()[idx].clone();
            let tsym = imp.trait_ref.trait_sym;
            if !self.object_safe(tsym) || imp.self_ty.has_params() {
                continue;
            }
            let vt = format!("{}__vtable", self.qualify(tsym));
            let self_cpp = self.cpp_ty(&imp.self_ty);
            let mut entries = Vec::new();
            for (m, sig) in self.trait_methods(tsym) {
                let (ret, params) = self.dyn_signature(&sig);
                let mutable = sig.takes_self == Some(true);
                let (recv, cast) = if mutable {
                    ("void* s".to_owned(), format!("*static_cast<{self_cpp}*>(s)"))
                } else {
                    let c = const_of(&self_cpp);
                    ("const void* s".to_owned(), format!("*static_cast<{c}*>(s)"))
                };
                let mut list = vec![recv];
                list.extend(params.iter().enumerate().map(|(i, t)| format!("{t} a{i}")));
                let mut args = vec![cast];
                args.extend((0..params.len()).map(|i| format!("a{i}")));
                let f = self.qualify_impl_fn(idx, &empty, &m);
                entries.push(format!(
                    "        +[]({}) -> {ret} {{ return {f}({}); }},",
                    list.join(", "),
                    args.join(", ")
                ));
            }
            // `isize` and `usize` are `intptr_t` and `size_t`, which are the same C++ type
            // as `int64_t` and `uint64_t` on some platforms and not on others. Where the
            // trait has both, the pointer-sized one's vtable is a template that stands down
            // when C++ sees one type, which then has one vtable, rather than two that clash.
            let twins: Vec<&str> = match &imp.self_ty {
                Ty::Int(i @ (IntTy::Isize | IntTy::Usize)) => self
                    .table
                    .impls()
                    .iter()
                    .filter(|o| o.trait_ref.trait_sym == tsym)
                    .filter_map(|o| match o.self_ty {
                        Ty::Int(j) if j != *i && j.is_signed() == i.is_signed() => {
                            Some(int_name(j))
                        }
                        _ => None,
                    })
                    .collect(),
                _ => Vec::new(),
            };
            // A thin trait's table is a `constexpr` variable, so the hidden member that points
            // at it is a constant, and `HEAP` and `TEMP` are initialised before any code
            // runs rather than in whatever order C++ starts the program's statics (D-0103).
            // The struct declared this function before its own definition.
            if let (true, Ty::Named { sym: own, .. }) = (self.thin_trait(tsym), &imp.self_ty) {
                let var = format!(
                    "{}__{}__vt",
                    sanitize(&self.res.symbol(*own).name),
                    sanitize(&self.res.symbol(tsym).name)
                );
                let _ = writeln!(
                    self.header,
                    "inline constexpr {vt} {var}{{\n{}\n}};\n\
                     constexpr const {vt}* dz_vtable(const {vt}*, const {self_cpp}*) {{ return &{var}; }}\n",
                    entries.join("\n")
                );
                continue;
            }
            let (head, pointee) = if twins.is_empty() {
                (String::new(), const_of(&self_cpp))
            } else {
                let unlike: String = twins
                    .iter()
                    .map(|t| format!(" && !::dz::rt::is_same<T, {t}>::value"))
                    .collect();
                (
                    format!(
                        "template <class T, typename ::dz::rt::enable_if_c<::dz::rt::is_same<T, \
                         {self_cpp}>::value{unlike}>::type = 0>\n"
                    ),
                    "const T".to_owned(),
                )
            };
            let _ = writeln!(
                self.header,
                "{head}inline const {vt}* dz_vtable(const {vt}*, {pointee}*) {{\n    \
                 static const {vt} v{{\n{}\n    }};\n    return &v;\n}}\n",
                entries.join("\n")
            );
        }
    }

    /// A trait object of a trait that cannot have one — generic, with associated types, or
    /// with a method that mentions `Self` — is refused rather than reaching C++ as a type
    /// that was never declared (invariant 7). Reported once per body or type.
    fn reject_trait_objects(&mut self) {
        let mut found: Vec<(FileId, Span)> = Vec::new();
        for (_, b) in self.hir.bodies() {
            if dz_mono::owner_module(self.res, self.table, &b.owner) != self.module {
                continue;
            }
            // A trait's own default body reads `self` — and `Self` — as the trait itself,
            // which is not a trait object: implementers get it rewritten to their own type.
            let own_trait = dz_mono::owner_sym(&b.owner)
                .filter(|o| self.res.symbol(*o).kind == dz_resolve::SymbolKind::Trait);
            let is_object = |t: &Ty| self.mentions_trait_other_than(t, own_trait);
            // Parameters are locals, so a signature is covered as well as a body.
            let at = b
                .locals
                .iter()
                .find(|l| is_object(&l.ty))
                .map(|l| l.span)
                .or_else(|| is_object(&b.ret).then_some(b.span));
            if let Some(span) = at {
                found.push((b.file, span));
            }
        }
        for (i, s) in self.res.symbols.iter().enumerate() {
            let sym = SymbolId(i as u32);
            if s.module != self.module {
                continue;
            }
            let fields: Vec<&dz_check::FieldSig> = match self.table.get(sym) {
                Some(ItemSig::Struct(sig)) => sig.fields.iter().collect(),
                Some(ItemSig::Union { variants, .. }) => {
                    variants.iter().flat_map(|v| v.fields.iter()).collect()
                }
                _ => Vec::new(),
            };
            if let Some(f) = fields.iter().find(|f| self.mentions_trait(&f.ty)) {
                found.push((s.file, f.span));
            }
        }
        for (file, span) in found {
            self.file = file;
            self.unsupported(
                span,
                "a trait object (`^Trait`) of a generic trait, one with associated types, or one \
                 whose methods mention `Self`",
                "owed by M12",
            );
        }
    }

    fn mentions_trait(&self, t: &Ty) -> bool {
        self.mentions_trait_other_than(t, None)
    }

    /// Does `t` name a trait as a type anywhere inside it, other than `except`?
    fn mentions_trait_other_than(&self, t: &Ty, except: Option<SymbolId>) -> bool {
        let m = |x: &Ty| self.mentions_trait_other_than(x, except);
        match t {
            Ty::Named { sym, args } => {
                (self.res.symbol(*sym).kind == dz_resolve::SymbolKind::Trait
                    && Some(*sym) != except
                    && !self.object_safe(*sym))
                    || args.iter().any(m)
            }
            Ty::Optional(i) | Ty::Fallible(i) | Ty::Range(i) => m(i),
            Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => m(inner),
            Ty::Array { elem, .. } | Ty::Slice { elem, .. } => m(elem),
            Ty::Tuple(parts) => parts.iter().any(m),
            Ty::Fn { params, ret, .. } => params.iter().any(m) || m(ret),
            _ => false,
        }
    }

    // --- instances (spec §8.4) ---------------------------------------------

    /// Run `f` with an instance's code being emitted: in its generic's own namespace, with
    /// names qualified relative to that namespace, and with its concrete bodies in place of
    /// the template's.
    fn with_instance(&mut self, inst: &'a dz_mono::Instance, f: impl FnOnce(&mut Self)) {
        let home = self.res.symbol(inst.sym).module;
        let saved = (self.module, self.instance, self.file);
        self.switch_ns(home);
        self.module = home;
        self.instance = Some(inst);
        self.file = self.res.symbol(inst.sym).file;
        f(self);
        (self.module, self.instance, self.file) = saved;
        self.switch_ns(saved.0);
    }

    /// An instance's struct definition, behind an include guard so several headers can
    /// each carry it and a translation unit sees it once.
    fn instance_decl(&mut self, inst: &'a dz_mono::Instance) {
        let decl = match (self.struct_asts.get(&inst.sym), self.union_asts.get(&inst.sym)) {
            (Some(&(file, s)), _) => (file, Some(s), None),
            (None, Some(&(file, u))) => (file, None, Some(u)),
            (None, None) => return,
        };
        self.with_instance(inst, |e| {
            e.file = decl.0;
            let guard = e.instance_guard(inst.sym, &inst.args, "");
            let shown = e.instance_shown(inst);
            let _ = writeln!(e.header, "// dazzle: {shown}\n#ifndef {guard}\n#define {guard}");
            match decl {
                (_, Some(s), _) => e.struct_decl(s, inst.sym, &inst.args),
                (_, _, Some(u)) => e.union_decl(u, inst.sym, &inst.args),
                _ => {}
            }
            let _ = writeln!(e.header, "#endif  // {guard}\n");
        });
    }

    /// Instance functions' prototypes, then every instance body, as `inline` definitions in
    /// the header. Prototypes first so instance bodies may call each other in any order.
    fn instance_definitions(&mut self) {
        let mono = self.mono;
        let Some(mi) = mono.module(self.module) else { return };
        // The instances' temporaries are numbered from zero, not on from the module's own
        // code: their bodies go to a file of their own, `<module>.inst.cpp`, which an edit to
        // one of the module's own bodies must leave byte for byte as it was, or its object
        // is compiled again for nothing.
        let own_temp = std::mem::replace(&mut self.temp, 0);
        self.instance_definitions_of(mi);
        self.temp = own_temp;
    }

    fn instance_definitions_of(&mut self, mi: &'a dz_mono::ModuleInstances) {
        for inst in &mi.impls {
            self.with_impl_instance(inst, |e| e.impl_instance_fns(inst, false));
        }
        for inst in &mi.fns {
            self.with_instance(inst, |e| e.instance_fn_prototype(inst));
        }
        for inst in &mi.methods {
            self.with_method_instance(inst, |e| e.method_instance_fn(inst, false));
        }
        for inst in &mi.impl_methods {
            self.with_impl_method_instance(inst, |e| e.impl_method_instance_fn(inst, false));
        }
        for inst in &mi.fns {
            self.with_instance(inst, |e| e.instance_fn_body(inst));
        }
        for inst in &mi.types {
            self.with_instance(inst, |e| e.instance_struct_bodies(inst));
        }
        for inst in &mi.impls {
            self.with_impl_instance(inst, |e| e.impl_instance_fns(inst, true));
        }
        for inst in &mi.methods {
            self.with_method_instance(inst, |e| e.method_instance_fn(inst, true));
        }
        for inst in &mi.impl_methods {
            self.with_impl_method_instance(inst, |e| e.impl_method_instance_fn(inst, true));
        }
    }

    fn with_impl_method_instance(
        &mut self,
        inst: &'a dz_mono::ImplMethodInstance,
        f: impl FnOnce(&mut Self),
    ) {
        let home = self.table.impls()[inst.imp].module;
        let saved = (self.module, self.impl_method_instance, self.file);
        self.switch_ns(home);
        self.module = home;
        self.impl_method_instance = Some(inst);
        self.file = inst.body.file;
        f(self);
        (self.module, self.impl_method_instance, self.file) = saved;
        self.switch_ns(saved.0);
    }

    /// `Writer__app_Log__write__i32`: the implementation's function, as [`Emitter::impl_fn_name`]
    /// names it, and the method's own arguments (D-0108).
    fn impl_method_instance_name(
        &self,
        idx: usize,
        map: &HashMap<u32, Ty>,
        name: &str,
        args: &[Ty],
    ) -> String {
        let parts: Vec<String> = args.iter().map(|a| self.mangle(a)).collect();
        format!("{}__{}", self.impl_fn_name(idx, map, name), parts.join("__"))
    }

    /// One implementation's instance of a trait's generic method, a free function taking
    /// the receiver first, as the implementation's other methods are: its prototype, or its
    /// definition, each behind its own include guard (D-0108, spec §8.4).
    fn impl_method_instance_fn(&mut self, inst: &'a dz_mono::ImplMethodInstance, bodies: bool) {
        let imp = &self.table.impls()[inst.imp];
        let map: HashMap<u32, Ty> =
            imp.generics.iter().map(|g| g.param.id).zip(inst.impl_args.iter().cloned()).collect();
        let owner = BodyOwner::ImplMethod { imp: inst.imp as u32, name: inst.name.clone() };
        let fname = self.impl_method_instance_name(inst.imp, &map, &inst.name, &inst.args);
        let Some(head) = self.impl_fn_head(&owner, &fname) else { return };
        let stem = file_stem(&self.ws.module(imp.module).name);
        if !bodies {
            let guard = format!("DZ_INST_{stem}_{fname}_DECL");
            let _ = writeln!(
                self.header,
                "#ifndef {guard}
#define {guard}
{head};
#endif  // {guard}
"
            );
            return;
        }
        let shown_args: Vec<String> =
            inst.args.iter().map(|a| dz_check::type_name(self.res, a)).collect();
        let trait_name = &self.res.symbol(imp.trait_ref.trait_sym).name;
        self.current_fn = format!("{trait_name}::{}<{}>", inst.name, shown_args.join(", "));
        let guard = format!("DZ_INST_{stem}_{fname}_DEF");
        self.place_instance_body(guard, |e| e.emit_body(&owner, &format!("{head} {{")));
    }

    fn with_method_instance(
        &mut self,
        inst: &'a dz_mono::MethodInstance,
        f: impl FnOnce(&mut Self),
    ) {
        let home = self.res.symbol(inst.owner).module;
        let saved = (self.module, self.method_instance, self.file);
        self.switch_ns(home);
        self.module = home;
        self.method_instance = Some(inst);
        self.file = inst.body.file;
        f(self);
        (self.module, self.method_instance, self.file) = saved;
        self.switch_ns(saved.0);
    }

    /// `Holder<i32>::pair<bool>` → `Holder__i32__pair__bool`: the type as an instance names
    /// it, the method, and the method's own arguments (spec §8.4, §16.2).
    fn method_instance_name(
        &self,
        owner: SymbolId,
        owner_args: &[Ty],
        name: &str,
        args: &[Ty],
    ) -> String {
        let ty = if owner_args.is_empty() {
            self.res.symbol(owner).name.clone()
        } else {
            self.instance_name(owner, owner_args)
        };
        let parts: Vec<String> = args.iter().map(|a| self.mangle(a)).collect();
        format!("{ty}__{name}__{}", parts.join("__"))
    }

    fn qualify_method_instance(
        &self,
        owner: SymbolId,
        owner_args: &[Ty],
        name: &str,
        args: &[Ty],
    ) -> String {
        let fname = self.method_instance_name(owner, owner_args, name, args);
        let home = self.res.symbol(owner).module;
        if home == self.module {
            fname
        } else {
            format!("{}::{fname}", qualified_namespace(&self.ws.module(home).name))
        }
    }

    /// One generic method instance as an `inline` free function, taking the receiver as its
    /// first parameter the way an implementation's method does: a C++ member cannot be added
    /// to a type per call site, and an instance is needed wherever it is called (spec §8.4).
    /// `bodies` picks the prototype or the definition, each behind its own include guard.
    fn method_instance_fn(&mut self, inst: &'a dz_mono::MethodInstance, bodies: bool) {
        let owner = BodyOwner::Method { owner: inst.owner, name: inst.name.clone() };
        let fname = self.method_instance_name(inst.owner, &inst.owner_args, &inst.name, &inst.args);
        let has_self = inst.body.params.first().is_some_and(|p| inst.body.local(*p).name == "self");
        let head = if has_self {
            let Some(head) = self.impl_fn_head(&owner, &fname) else { return };
            head
        } else {
            let ret = self.body_ret_ty(&owner);
            let params = self.decl_params(&owner);
            format!("{ret} {fname}({params})")
        };
        let stem = file_stem(&self.ws.module(self.res.symbol(inst.owner).module).name);
        if !bodies {
            let guard = format!("DZ_INST_{stem}_{fname}_DECL");
            let _ = writeln!(
                self.header,
                "#ifndef {guard}\n#define {guard}\n{head};\n#endif  // {guard}\n"
            );
            return;
        }
        let shown_args: Vec<String> =
            inst.args.iter().map(|a| dz_check::type_name(self.res, a)).collect();
        self.current_fn = format!(
            "{}::{}<{}>",
            self.res.symbol(inst.owner).name,
            inst.name,
            shown_args.join(", ")
        );
        let guard = format!("DZ_INST_{stem}_{fname}_DEF");
        self.place_instance_body(guard, |e| e.emit_body(&owner, &format!("{head} {{")));
    }

    fn instance_fn_prototype(&mut self, inst: &dz_mono::Instance) {
        let owner = BodyOwner::Fn(inst.sym);
        let name = self.instance_name(inst.sym, &inst.args);
        let ret = self.body_ret_ty(&owner);
        let decl = self.decl_params(&owner);
        let guard = self.instance_guard(inst.sym, &inst.args, "_DECL");
        let shown = self.instance_shown(inst);
        let _ = writeln!(
            self.header,
            "// dazzle: {shown}\n#ifndef {guard}\n#define {guard}\n{ret} {name}({decl});\n\
             #endif  // {guard}\n"
        );
    }

    fn instance_fn_body(&mut self, inst: &dz_mono::Instance) {
        let owner = BodyOwner::Fn(inst.sym);
        let name = self.instance_name(inst.sym, &inst.args);
        let ret = self.body_ret_ty(&owner);
        let params = self.decl_params(&owner);
        self.current_fn = self.instance_shown(inst);
        let head = format!("{ret} {name}({params}) {{");
        let guard = self.instance_guard(inst.sym, &inst.args, "_DEF");
        self.place_instance_body(guard, |e| e.emit_body(&owner, &head));
    }

    fn instance_struct_bodies(&mut self, inst: &dz_mono::Instance) {
        let guard = self.instance_guard(inst.sym, &inst.args, "_DEF");
        if let Some(&(file, s)) = self.struct_asts.get(&inst.sym) {
            self.file = file;
            self.place_instance_body(guard, |e| e.struct_bodies(s, inst.sym, &inst.args));
        } else if let Some(&(file, u)) = self.union_asts.get(&inst.sym) {
            self.file = file;
            self.place_instance_body(guard, |e| e.union_bodies(u, inst.sym, &inst.args));
        }
    }

    /// Where an instance's bodies go (T-0185). `emit` writes them as it would a plain
    /// module's: each definition into this module's file, and the ones written `#[inline]`,
    /// with associated constants, into the header. Each module that needs the instance gets
    /// those in its header, behind a guard, since one that calls them must be able to inline
    /// them. The rest are defined once in the whole program, in the file of the first module
    /// that needs them, and declared in every needing module's header.
    ///
    /// They used to be in every needing module's header, `inline`, which made a header carry
    /// every method of every instance it needed: 1 100 lines for each `List<T>`, parsed again
    /// by every module above it. In a 100-module project that was most of the build.
    fn place_instance_body(&mut self, guard: String, emit: impl FnOnce(&mut Self)) {
        // Defined by a module not emitted this time, which comes before this one: its file
        // still holds the body. Otherwise the first module emitted to need it defines it.
        let elsewhere = self.claimed.get(&guard).is_some_and(|m| *m < self.emitting);
        let first = !elsewhere && self.defined.borrow_mut().insert(guard.clone());
        self.placed.push((guard.clone(), first));
        let saved = std::mem::take(&mut self.inline_defs);
        let saved_only = std::mem::replace(&mut self.inline_only, !first);
        let (text, ()) = self.capture(emit);
        self.inline_only = saved_only;
        let inline = std::mem::replace(&mut self.inline_defs, saved);
        if !inline.trim().is_empty() {
            let guard = format!("{guard}_INLINE");
            let _ = writeln!(self.header, "#ifndef {guard}\n#define {guard}");
            self.header.push_str(&inline);
            let _ = writeln!(self.header, "#endif  // {guard}\n");
        }
        if first && !text.trim().is_empty() {
            self.cpp_chunks.push((self.header_ns, text));
        }
    }

    /// Direct header text to `m`'s namespace from here on.
    fn switch_ns(&mut self, m: ModuleId) {
        if m == self.header_ns {
            return;
        }
        let text = std::mem::take(&mut self.header);
        if !text.is_empty() {
            self.chunks.push((self.header_ns, text));
        }
        self.header_ns = m;
    }

    /// Close off the last namespace block. A module with no declarations at all still gets
    /// its own (empty) block, which keeps a trivial header's shape unchanged.
    fn finish_header(&mut self) {
        let text = std::mem::take(&mut self.header);
        if !text.is_empty() || self.chunks.is_empty() {
            self.chunks.push((self.header_ns, text));
        }
    }

    /// `Buffer<f32>` → `Buffer__f32`: the declaration's own name and its arguments, each
    /// spelled as part of an identifier. Readable on purpose — this is what a user sees in a
    /// debugger and a profiler (spec §8.6).
    fn instance_name(&self, sym: SymbolId, args: &[Ty]) -> String {
        let parts: Vec<String> = args.iter().map(|a| self.mangle(a)).collect();
        format!("{}__{}", self.res.symbol(sym).name, parts.join("__"))
    }

    /// An instance's name qualified relative to the namespace being written.
    fn qualify_instance(&self, sym: SymbolId, args: &[Ty]) -> String {
        let name = self.instance_name(sym, args);
        let home = self.res.symbol(sym).module;
        if home == self.module && !self.qualify_all {
            name
        } else {
            format!("{}::{name}", qualified_namespace(&self.ws.module(home).name))
        }
    }

    fn instance_guard(&self, sym: SymbolId, args: &[Ty], suffix: &str) -> String {
        let home = self.res.symbol(sym).module;
        let stem = file_stem(&self.ws.module(home).name);
        format!("DZ_INST_{stem}_{}{suffix}", self.instance_name(sym, args))
    }

    /// `Buffer<f32>`, as written, for the `// dazzle:` comment and `#function`.
    fn instance_shown(&self, inst: &dz_mono::Instance) -> String {
        let args: Vec<String> =
            inst.args.iter().map(|a| dz_check::type_name(self.res, a)).collect();
        format!("{}<{}>", self.res.symbol(inst.sym).name, args.join(", "))
    }

    /// One type argument spelled as part of an identifier. A named type carries its module,
    /// as §8.4 writes it (`Buffer__engine_Entity`), and a nested argument list is bracketed
    /// with `_L_`…`_R` so `Pair<Buffer<f32>, i32>` stays distinct from its neighbours.
    fn mangle(&self, t: &Ty) -> String {
        let m = |t: &Ty| self.mangle(t);
        match t {
            Ty::Int(i) => i.name().to_owned(),
            Ty::Float(f) => f.name().to_owned(),
            Ty::Bool => "bool".to_owned(),
            Ty::Char => "char".to_owned(),
            Ty::Str => "str".to_owned(),
            Ty::ConstStr => "const_str".to_owned(),
            Ty::CStr => "cstr".to_owned(),
            Ty::ConstCStr => "const_cstr".to_owned(),
            Ty::RawCStr => "raw_cstr".to_owned(),
            Ty::Void => "void".to_owned(),
            Ty::Ptr { mutable, inner } => {
                format!("{}_{}", if *mutable { "pm" } else { "p" }, m(inner))
            }
            Ty::OwnPtr { mutable, inner } => {
                format!("{}_{}", if *mutable { "opm" } else { "op" }, m(inner))
            }
            Ty::Ref { mutable, inner } => {
                format!("{}_{}", if *mutable { "rm" } else { "r" }, m(inner))
            }
            Ty::Optional(i) => format!("opt_{}", m(i)),
            Ty::Array { len, elem } => format!("a{len}_{}", m(elem)),
            Ty::Slice { mutable, elem } => {
                format!("{}_{}", if *mutable { "sm" } else { "s" }, m(elem))
            }
            Ty::ConstSlice(elem) => format!("cs_{}", m(elem)),
            Ty::Tuple(parts) => {
                let ps: Vec<String> = parts.iter().map(m).collect();
                format!("t{}_{}", parts.len(), ps.join("_"))
            }
            // Spelled out like a tuple: two function types as arguments — `HashMap`'s and
            // `HashSet`'s `retain_with` — once shared the fallback name and so one instance.
            Ty::Fn { params, ret, .. } => {
                let ps: Vec<String> = params.iter().map(m).collect();
                format!("f{}_{}_{}", params.len(), ps.join("_"), m(ret))
            }
            Ty::Range(elem) => format!("rg_{}", m(elem)),
            Ty::Named { sym, args } => {
                let s = self.res.symbol(*sym);
                // An imported type is named by its C++ path, which is unique across the
                // header however its namespaces are arranged (spec §15.2).
                let head = if let Some(cpp) = self.res.cpp_path(*sym) {
                    cpp.trim_start_matches("::").replace("::", "_")
                } else {
                    format!("{}_{}", file_stem(&self.ws.module(s.module).name), s.name)
                };
                if args.is_empty() {
                    head
                } else {
                    let ps: Vec<String> = args.iter().map(m).collect();
                    format!("{head}_L_{}_R", ps.join("_"))
                }
            }
            Ty::Builtin(b) => b.name().to_owned(),
            // Only reached for a declared signature, never for an instance's arguments.
            Ty::Param(p) => p.name.to_string(),
            _ => "x".to_owned(),
        }
    }

    /// Order type declarations so that everything a type stores **by value** is declared
    /// before it, across the module's own types and its instances alike. Pointers and
    /// references do not constrain the order; a forward declaration would do.
    fn sort_types(&self, nodes: &[(SymbolId, Vec<Ty>)]) -> Vec<usize> {
        let deps: Vec<Vec<usize>> = nodes
            .iter()
            .map(|(sym, args)| {
                let fields: Vec<Ty> = match self.table.get(*sym) {
                    Some(ItemSig::Struct(s)) => self.table.field_types(*sym, args, &s.fields),
                    // A variant carrying a struct holds it by value (spec §7.5, 18.45).
                    Some(ItemSig::Union { variants, .. }) => variants
                        .iter()
                        .flat_map(|v| {
                            let mut types = self.table.field_types(*sym, args, &v.fields);
                            types.extend(v.carries.map(Ty::plain));
                            types
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                let mut stored = Vec::new();
                for t in &fields {
                    by_value_named(t, &mut stored);
                }
                // A base is a subobject, so C++ needs it complete before the derived type
                // is defined — exactly as a field held by value does (spec §7.3, 18.32).
                if let Some(ItemSig::Struct(s)) = self.table.get(*sym) {
                    if let Some(base) = s.base {
                        stored.push((base, self.table.args_as(*sym, args, base)));
                    }
                }
                stored
                    .iter()
                    .filter_map(|(s, a)| nodes.iter().position(|(ns, na)| ns == s && na == a))
                    .collect()
            })
            .collect();

        fn visit(i: usize, deps: &[Vec<usize>], state: &mut [u8], order: &mut Vec<usize>) {
            // A cycle means two types contain each other by value, which cannot be laid
            // out; the checker will have said so, so just stop recursing.
            if state[i] != 0 {
                return;
            }
            state[i] = 1;
            for &d in &deps[i] {
                visit(d, deps, state, order);
            }
            state[i] = 2;
            order.push(i);
        }
        let mut state = vec![0u8; nodes.len()];
        let mut order = Vec::new();
        // A struct with no fields and no base first. Nothing needs its layout, but a default
        // or a call elsewhere may name one of its constants — `Allocators::Global`, the heap
        // a placement falls back to — and C++ wants the type complete there. Such types
        // exist to hold functions and constants (`Allocators`, `Random`, `Directory`), which
        // is exactly what defaults reach for; before `Path` held a `String`, declaration
        // order hid this.
        let fieldless = |i: usize| match self.table.get(nodes[i].0) {
            Some(ItemSig::Struct(s)) => s.fields.is_empty() && s.base.is_none(),
            _ => false,
        };
        for i in (0..nodes.len()).filter(|&i| fieldless(i)) {
            visit(i, &deps, &mut state, &mut order);
        }
        for i in 0..nodes.len() {
            visit(i, &deps, &mut state, &mut order);
        }
        order
    }

    /// Whether a constructor of this instance takes an abstract type by value:
    /// `Box<Shape>`'s `Box(value: Shape)`, which nothing can call, since no `Shape` can be
    /// built (spec §7.3), and which C++ refuses to declare. A `Box<Shape>` is only ever
    /// made from a `Box` of a derived type (§14.5), so the instance leaves it out.
    fn ctor_takes_abstract(&self, owner: &BodyOwner) -> bool {
        let Some(body) = self.find_body(owner) else { return false };
        body.params.iter().any(|p| {
            matches!(&body.local(*p).ty, Ty::Named { sym, .. }
                if self.table.abstract_method(*sym).is_some())
        })
    }

    /// A body by owner, preferring the concrete copy of the instance being emitted, then a
    /// default an implementation of the module's inherits (spec §7.6).
    fn find_body(&self, owner: &BodyOwner) -> Option<&'a hir::Body> {
        if let Some(inst) = self.method_instance {
            if &inst.body.owner == owner {
                return Some(&inst.body);
            }
        }
        if let Some(inst) = self.impl_method_instance {
            if &inst.body.owner == owner {
                return Some(&inst.body);
            }
        }
        if let Some(inst) = self.impl_instance {
            if let Some(b) = inst.find(owner) {
                return Some(b);
            }
        }
        if let Some(inst) = self.instance {
            if let Some(b) = inst.find(owner) {
                return Some(b);
            }
        }
        let mono = self.mono;
        if let Some(b) =
            mono.module(self.module).and_then(|m| m.defaults.iter().find(|b| &b.owner == owner))
        {
            return Some(b);
        }
        self.hir.find(owner)
    }

    /// The instance's arguments when `sym` is the type being emitted, and none otherwise.
    fn args_for(&self, sym: SymbolId) -> Vec<Ty> {
        match self.instance {
            Some(i) if i.sym == sym => i.args.clone(),
            _ => Vec::new(),
        }
    }

    /// `Self` for the struct being emitted: the instance's type, or the plain declaration.
    fn self_type(&self, sym: SymbolId) -> Ty {
        Ty::Named { sym, args: self.args_for(sym) }
    }

    /// How a value of `ty` is copied into a placement, when it can be (T-0140): its type's
    /// C++ then has `T(::dz::rt::copy_tag, const T&, ^mut Allocator)`. Regions off, never.
    fn placed_copy(&self, ty: &Ty) -> Option<PlacedCopy> {
        self.placements?;
        let Ty::Named { sym, .. } = ty else { return None };
        let kind = dz_flow::placement::placed_copy_kind(self.table, self.res, *sym)?;
        dz_flow::placement::placed_copy(self.table, self.res, ty).then_some(kind)
    }

    fn struct_cpp_name(&self, s: &StructDecl, sym: SymbolId, args: &[Ty]) -> String {
        if args.is_empty() {
            sanitize(&s.name.name)
        } else {
            self.instance_name(sym, args)
        }
    }

    fn symbol_of(&self, item: &Item) -> Option<SymbolId> {
        let name = match &item.kind {
            ItemKind::Fn(f) => &f.name.name,
            ItemKind::Struct(s) => &s.name.name,
            ItemKind::Enum(e) => &e.name.name,
            ItemKind::Union(u) => &u.name.name,
            ItemKind::Const(c) => &c.name.name,
            ItemKind::Static(s) => &s.name.name,
            _ => return None,
        };
        self.res.lookup(self.module, name)
    }

    fn const_decl(&mut self, sym: SymbolId) {
        let Some(body) = self.find_body(&BodyOwner::Const(sym)) else { return };
        let name = self.res.symbol(sym).name.clone();
        // A `str` anywhere in the value, `[4]str` included, is what keeps it from `constexpr`.
        fn holds_str(t: &Ty) -> bool {
            match t {
                Ty::Str | Ty::ConstStr => true,
                Ty::Array { elem, .. } => holds_str(elem),
                Ty::Optional(inner) => holds_str(inner),
                Ty::Tuple(elems) => elems.iter().any(holds_str),
                _ => false,
            }
        }
        let (ty, is_str) = match self.table.get(sym) {
            Some(ItemSig::Const(t)) => (self.cpp_ty(t), holds_str(t)),
            _ => ("auto".to_owned(), false),
        };
        self.constant_text = Some((sanitize(&name).to_string(), Vec::new()));
        let (pre, value) = self.in_body(body, |e| {
            let root = body.block(body.root);
            match root.stmts.first().map(|s| body.stmt(*s)) {
                Some(hir::Stmt { kind: hir::StmtKind::Expr(v), .. }) => e.expr(*v),
                _ => "0".to_owned(),
            }
        });
        self.write_constant_text();
        // `constexpr` wherever C++ can evaluate the value while compiling, which is what
        // lets an integer constant size an array. A `str` cannot be — its constructor
        // casts a `const char*` — and neither can a value built by statements: an `or`
        // clause, a block-valued `if` or `switch`. Those are `inline const`, one object
        // for the whole program all the same.
        let (keyword, value) = if pre.trim().is_empty() {
            (if is_str { "const" } else { "constexpr" }, value)
        } else {
            ("const", Self::immediately_invoked(&pre, &value))
        };
        let _ = writeln!(self.header, "inline {keyword} {ty} {} = {value};", sanitize(&name));
    }

    /// The byte arrays the value just written points at, ahead of it in the header.
    fn write_constant_text(&mut self) {
        for array in self.constant_text.take().into_iter().flat_map(|(_, arrays)| arrays) {
            let _ = writeln!(self.header, "{array}");
        }
    }

    /// `inline T NAME = value;` — one object for the whole program however many translation
    /// units include the header, and `thread_local` gives each thread its own (spec §7.7).
    fn static_decl(&mut self, sym: SymbolId, thread_local: bool) {
        let Some(body) = self.find_body(&BodyOwner::Static(sym)) else { return };
        let name = self.res.symbol(sym).name.clone();
        let ty = match self.table.get(sym) {
            Some(ItemSig::Static(t)) => self.cpp_ty(t),
            _ => "auto".to_owned(),
        };
        self.constant_text = Some((sanitize(&name).to_string(), Vec::new()));
        let (pre, value) = self.in_body(body, |e| {
            let root = body.block(body.root);
            match root.stmts.first().map(|s| body.stmt(*s)) {
                Some(hir::Stmt { kind: hir::StmtKind::Expr(v), .. }) => e.expr(*v),
                _ => "{}".to_owned(),
            }
        });
        self.write_constant_text();
        // The checker allows only constants, which never hoist; a lambda keeps a struct
        // literal's C++17 spelling working all the same.
        let value =
            if pre.trim().is_empty() { value } else { Self::immediately_invoked(&pre, &value) };
        // A struct literal is built in a `[&]` lambda, which C++ allows only inside a
        // function. At namespace scope there is nothing to capture — the value is made of
        // constants — so the capture-default is dropped.
        let value = value.replace("[&]", "[]");
        let name = sanitize(&name);
        // A static with something to drop lives in a cell C++ never destroys, and its
        // module's `dz_drop_statics__` drops it at exit (spec §7.7).
        // One whose value takes code to build is built from `main` instead (T-0166): its
        // uses read `.get()`, and its value comes from a function the cell calls.
        let in_cell = self.in_cell(sym);
        if in_cell {
            self.celled_statics.push((name.clone(), thread_local));
        }
        let (ty, init) = if self.static_runs_code(sym) || thread_local && in_cell {
            self.built_statics.push((name.clone(), thread_local));
            let value = if value == "{}" { format!("{ty}{{}}") } else { value };
            let make = format!("dz_make__{name}");
            let _ = writeln!(self.header, "inline {ty} {make}() {{ return {value}; }}");
            // Its name, for the panic when its value reads it while being built.
            let label =
                format!("{}::{}", self.ws.module(self.module).name, self.res.symbol(sym).name);
            let _ = writeln!(
                self.header,
                "inline constexpr char dz_name__{name}[] = {};",
                quote_cpp(&label)
            );
            let per_thread = if thread_local { ", true" } else { "" };
            (
                format!("::dz::rt::BuiltStatic<{ty}, &{make}, dz_name__{name}{per_thread}>"),
                String::new(),
            )
        } else if in_cell {
            let value = if value == "{}" { format!("{ty}{{}}") } else { value };
            (format!("::dz::rt::StaticCell<{ty}>"), format!("{{[] {{ return {value}; }}}}"))
        } else {
            (ty, format!(" = {value}"))
        };
        if thread_local {
            // Declared in the header and defined once in the module's own file. An `inline
            // thread_local` with a destructor links twice on mingw g++, which emits its
            // per-thread initialiser in every translation unit that includes the header.
            let _ = writeln!(self.header, "extern thread_local {ty} {name};");
            let _ = writeln!(self.out, "thread_local {ty} {name}{init};\n");
        } else {
            let _ = writeln!(self.header, "inline {ty} {name}{init};");
        }
    }

    /// Does building the static `sym` run code (spec §7.7, T-0166)? Its initialiser is made
    /// of constants (DZ0553), but a struct literal leaves fields to their defaults, and a
    /// default may call a constructor, which may read another static. Such a static is a
    /// `BuiltStatic`, built from `main` in a fixed order rather than by C++ before it. One
    /// of constants only stays a plain C++ static, which C++ sets up with no code and
    /// which costs nothing to read. When unsure, it runs code: that is only slower.
    fn static_runs_code(&self, sym: SymbolId) -> bool {
        match self.find_body(&BodyOwner::Static(sym)) {
            Some(body) => body_value(body).map_or(true, |v| self.runs_code(body, v)),
            // No initialiser of Dazzle's: an imported C or C++ global, which C builds.
            None => false,
        }
    }

    /// Whether evaluating `e` can run code: anything but literals, constants, and
    /// aggregates and arithmetic on numbers made of them.
    fn runs_code(&self, body: &hir::Body, e: ExprId) -> bool {
        let number = |t: &Ty| matches!(t, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char);
        match &body.expr(e).kind {
            hir::ExprKind::Int(_)
            | hir::ExprKind::Float(_)
            | hir::ExprKind::Bool(_)
            | hir::ExprKind::Char(_)
            | hir::ExprKind::Str(_)
            | hir::ExprKind::Null
            | hir::ExprKind::NoneOpt
            | hir::ExprKind::Const(_)
            | hir::ExprKind::EnumVariant { .. } => false,
            // An operator on a struct is a call of its implementation.
            hir::ExprKind::Unary { operand, .. } => {
                !number(body.ty(e)) || self.runs_code(body, *operand)
            }
            hir::ExprKind::Binary { lhs, rhs, .. } => {
                !number(body.ty(e)) || self.runs_code(body, *lhs) || self.runs_code(body, *rhs)
            }
            hir::ExprKind::Cast { operand, .. } | hir::ExprKind::Spread { base: operand, .. } => {
                self.runs_code(body, *operand)
            }
            hir::ExprKind::Tuple(parts)
            | hir::ExprKind::ArrayLit(parts)
            | hir::ExprKind::Expanded(parts) => parts.iter().any(|p| self.runs_code(body, *p)),
            hir::ExprKind::StructLit { ty, fields } => {
                fields.iter().enumerate().any(|(i, f)| match f {
                    Some(v) => self.runs_code(body, *v),
                    None => self.default_runs_code(*ty, i),
                })
            }
            // A payload field left to its default is not looked into.
            hir::ExprKind::UnionVariant { payload, .. } => {
                payload.iter().any(|f| f.map_or(true, |v| self.runs_code(body, v)))
            }
            _ => true,
        }
    }

    /// Whether field `index` of `owner`, left out of a literal, runs code to get its value.
    fn default_runs_code(&self, owner: SymbolId, index: usize) -> bool {
        let Some(field) = self.table.struct_sig(owner).and_then(|s| s.fields.get(index)) else {
            return true;
        };
        if !field.has_default {
            return self.value_init_runs_code(&field.ty);
        }
        // An inherited field's default is its base's, at the same index (bases come first).
        let decl = field.declared_in.unwrap_or(owner);
        match self.find_body(&BodyOwner::FieldDefault { owner: decl, index }) {
            Some(body) => body_value(body).map_or(true, |v| self.runs_code(body, v)),
            None => true,
        }
    }

    /// Whether a field with no default, value-initialised (`{}`), runs code: a struct with a
    /// constructor runs it, and one without is its fields.
    fn value_init_runs_code(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char | Ty::Ptr { .. } => false,
            Ty::Array { elem, .. } => self.value_init_runs_code(elem),
            Ty::Named { sym, .. } => match self.table.get(*sym) {
                Some(ItemSig::Enum { .. }) => false,
                Some(ItemSig::Struct(s)) if s.ctors.is_empty() && s.base.is_none() => {
                    (0..s.fields.len()).any(|i| self.default_runs_code(*sym, i))
                }
                _ => true,
            },
            _ => true,
        }
    }

    /// Is the static `sym` kept in a `StaticCell` (spec §7.7)? One with nothing to drop
    /// needs none, and an imported C++ class is destroyed by C++, as C++ code expects.
    fn in_cell(&self, sym: SymbolId) -> bool {
        // An optional that may hold an owner is dropped as the owner is: a `static KEPT:
        // List<String>? = none` left to C++ was destroyed after `std`'s statics, the memory
        // tracker among them (T-0210).
        fn owns(table: &TypeTable, ty: &Ty) -> bool {
            match ty {
                Ty::Optional(inner) | Ty::Fallible(inner) => owns(table, inner),
                _ => table.needs_drop(ty),
            }
        }
        match self.table.get(sym) {
            Some(ItemSig::Static(ty)) => {
                owns(self.table, ty)
                    && !matches!(ty, Ty::Named { sym, .. } if self.is_foreign(*sym))
            }
            _ => false,
        }
    }

    /// Build and drop a module's statics in declaration and reverse declaration order
    /// respectively. Workers do the same for only the thread-local subset (spec §7.7, §22.5).
    fn drop_statics_fn(&mut self) {
        self.switch_ns(self.module);
        for (suffix, worker) in [("statics", false), ("thread_statics", true)] {
            let _ = writeln!(self.header, "void dz_drop_{suffix}__();");
            let _ = writeln!(self.out, "void dz_drop_{suffix}__() {{");
            for (name, thread_local) in self.celled_statics.iter().rev() {
                if !worker || *thread_local {
                    let _ = writeln!(self.out, "    ::dz::rt::drop_static({name});");
                }
            }
            let _ = writeln!(self.out, "}}\n");
            let _ = writeln!(self.header, "void dz_build_{suffix}__();");
            let _ = writeln!(self.out, "void dz_build_{suffix}__() {{");
            for (name, thread_local) in &self.built_statics {
                if !worker || *thread_local {
                    let _ = writeln!(self.out, "    (void){name}.get();");
                }
            }
            let _ = writeln!(self.out, "}}\n");
        }
    }

    fn enum_decl(&mut self, e: &EnumDecl, sym: SymbolId) {
        let backing = match self.table.get(sym) {
            Some(ItemSig::Enum { backing, .. }) => int_name(*backing).to_owned(),
            _ => "int32_t".to_owned(),
        };
        let _ = writeln!(self.header, "enum class {} : {backing} {{", sanitize(&e.name.name));
        for v in &e.variants {
            match &v.value {
                // Enum values are integer constants (checked in `check_enum`), so they
                // never need the statement hoisting an ordinary expression might.
                Some(_) => {
                    let value = self.enum_value(sym, &v.name.name);
                    let _ = writeln!(self.header, "    {} = {value},", sanitize(&v.name.name));
                }
                None => {
                    let _ = writeln!(self.header, "    {},", sanitize(&v.name.name));
                }
            }
        }
        self.header.push_str("};\n\n");
        self.enum_functions(e);
    }

    /// What every enum has as `std`'s `Enum`, with no `impl` (D-0130): the way back from a
    /// value and from a name, its variants, and a variant's name. A C++ `enum class` holds no
    /// functions, so each is a free function after it, found by argument-dependent lookup:
    /// the type functions by a null pointer to the enum, which picks the overload and costs
    /// nothing. Each tests the variants in order, so where two share a value the first wins,
    /// and a `switch` could not have both.
    fn enum_functions(&mut self, e: &EnumDecl) {
        let name = sanitize(&e.name.name);
        let variants: Vec<(String, String)> =
            e.variants.iter().map(|v| (sanitize(&v.name.name), v.name.name.clone())).collect();
        let h = &mut self.header;
        let _ = writeln!(
            h,
            "[[maybe_unused]] inline ::dz::rt::Opt<{name}> dz_enum_from_value(const {name}*, [[maybe_unused]] \
             int64_t v) {{"
        );
        for (v, _) in &variants {
            let _ = writeln!(
                h,
                "    if (v == static_cast<int64_t>({name}::{v})) {{ return {name}::{v}; }}"
            );
        }
        h.push_str("    return {};\n}\n");
        let _ = writeln!(
            h,
            "[[maybe_unused]] inline ::dz::rt::Opt<{name}> dz_enum_from_name(const {name}*, [[maybe_unused]] \
             ::dz::rt::str s) {{"
        );
        for (v, text) in &variants {
            let _ = writeln!(
                h,
                "    if (s == ::dz::rt::str({}, {})) {{ return {name}::{v}; }}",
                quote_cpp(text),
                text.len()
            );
        }
        h.push_str("    return {};\n}\n");
        let all: Vec<String> = variants.iter().map(|(v, _)| format!("{name}::{v}")).collect();
        let _ = writeln!(
            h,
            "[[maybe_unused]] inline ::dz::rt::Slice<const {name}> dz_enum_variants(const \
             {name}*) {{"
        );
        // C++ has no array of no elements.
        if all.is_empty() {
            let _ = writeln!(h, "    return ::dz::rt::Slice<const {name}>();");
        } else {
            let _ = writeln!(h, "    static const {name} all[] = {{{}}};", all.join(", "));
            let _ = writeln!(h, "    return ::dz::rt::Slice<const {name}>(all, {});", all.len());
        }
        h.push_str("}\n");
        let _ = writeln!(
            h,
            "[[maybe_unused]] inline ::dz::rt::str dz_enum_name([[maybe_unused]] {name} k) {{"
        );
        for (v, text) in &variants {
            let _ = writeln!(
                h,
                "    if (k == {name}::{v}) {{ return ::dz::rt::str({}, {}); }}",
                quote_cpp(text),
                text.len()
            );
        }
        h.push_str("    return ::dz::rt::str();\n}\n\n");
    }

    /// The declared value of one enum variant, read back out of the AST-free signature.
    fn enum_value(&mut self, sym: SymbolId, variant: &str) -> String {
        match self.table.get(sym) {
            Some(ItemSig::Enum { values, variants, .. }) => variants
                .iter()
                .position(|v| v.name == variant)
                .and_then(|i| values.get(i).copied().flatten())
                .map(|v| v.to_string())
                .unwrap_or_else(|| "0".to_owned()),
            _ => "0".to_owned(),
        }
    }

    // --- structs -----------------------------------------------------------

    /// A struct's C++ definition. `args` is empty for an ordinary struct, and holds the type
    /// arguments of an instance of a generic one (spec §8.4), which is emitted from the same
    /// declaration under its mangled name with every type substituted.
    /// Does this instance of `sym` (`args`, empty for a plain struct) have its method `key`?
    /// An instance outside `std` has only the methods the program calls, so its class is
    /// cheaper for every file that includes it to parse (T-0199, `dz_mono::Called`); `std`'s
    /// files are shared by every program, so its instances have them all.
    fn has_method(&self, sym: SymbolId, args: &[Ty], key: &str) -> bool {
        args.is_empty() || self.emitting == self.res.prelude || self.mono.called.keeps(sym, key)
    }

    fn struct_decl(&mut self, s: &StructDecl, sym: SymbolId, args: &[Ty]) {
        let name = self.struct_cpp_name(s, sym, args);
        // `struct Button : UiElement` lowers to C++ single inheritance, which is what puts
        // the base's fields first and makes `&Derived` → `&Base` free (spec §7.3, 18.32).
        let base = match self.table.struct_sig(sym) {
            Some(sig) => sig.base,
            None => None,
        };
        let inherited = self.table.struct_sig(sym).map_or(0, |s| s.inherited);
        let thin_vt = self
            .thin_impl(sym)
            .filter(|_| args.is_empty())
            .map(|t| format!("{}__vtable", self.qualify(t)));
        if let Some(vt) = &thin_vt {
            let _ = writeln!(
                self.header,
                "constexpr const {vt}* dz_vtable(const {vt}*, const {name}*);\n"
            );
        }
        match base {
            Some(b) => {
                // A generic base is the instance this one inherits, `Panel<i32>` (T-0035).
                let base_args = self.table.args_as(sym, args, b);
                let b = if base_args.is_empty() {
                    self.qualify(b)
                } else {
                    self.qualify_instance(b, &base_args)
                };
                let _ = writeln!(self.header, "struct {name} : {b} {{");
            }
            None => {
                let _ = writeln!(self.header, "struct {name} {{");
            }
        }

        // An allocator's vtable is its first member, so a `^mut Allocator` is its address
        // alone (D-0103). The function giving the vtable was declared above the struct and is
        // defined with the vtable, after the implementation's functions; it is `constexpr`, so
        // the member is a constant and a static allocator needs no code run to set it.
        if let Some(vt) = &thin_vt {
            let _ = writeln!(
                self.header,
                "    const {vt}* _dz_vt = dz_vtable(static_cast<const {vt}*>(nullptr), \
                 static_cast<const {name}*>(nullptr));"
            );
        }

        // Fields, in declaration order, each with its default (spec §6.2). A field with
        // no `= expr` is value-initialised, which is what makes "every value is always
        // initialised" true without writing a default constructor.
        //
        // `field_list` is the base's fields and then this type's own, because that is the
        // one index space the HIR uses; the first `inherited` of them are the base's and
        // it declared them already, so only the rest are written here.
        let fields = self.field_list(sym);
        let declared_in = self.declaring_types(sym);
        let arenas = self.arena_fields(sym);
        let owner_arena = self.res.lookup(self.res.prelude, "OwnerArena").map(|a| self.qualify(a));
        let mut defaults: Vec<String> = Vec::new();
        for (index, (fname, fty)) in fields.iter().enumerate() {
            // A field emptied only all at once has its owner arena just before it, so the
            // arena is destroyed after the elements, which free into it (T-0120).
            if let (true, Some(a)) = (arenas.contains(&index), &owner_arena) {
                let slot = arena_slot_name(fname);
                let _ = writeln!(self.header, "    ::dz::rt::ArenaSlot<{a}> {slot}{{}};");
            }
            if index < inherited {
                // The base declared this one, with its own `= expr`. `defaults` still
                // needs it, because the move constructor resets every field it stole and
                // the inherited ones are stolen too — and flattening is base-first and
                // order-preserving, so the index means the same thing in the type that
                // declared the field as it does here.
                let owner = declared_in.get(index).copied().flatten().unwrap_or(sym);
                let d = self.field_default(owner, index).unwrap_or_else(|| "{}".to_owned());
                defaults.push(d);
                continue;
            }
            let ty = self.member_ty(fty);
            match self.field_default(sym, index) {
                // A default that is one braced literal of the field's own type is written
                // `x{…}`, which means what `x = T{…}` does. MSVC 14.50 crashes (C1001) on
                // `Array<Vec4, 4> cols = Array<Vec4, 4>{{Vec4{}, …}}` once such a struct is
                // built as a temporary, `Mat4{}.inverse()`, where 14.38 and every other
                // compiler accept it (T-0253).
                Some(d) => {
                    let is_array_literal = self
                        .find_body(&BodyOwner::FieldDefault { owner: sym, index })
                        .is_some_and(|body| {
                            body_value(body).is_some_and(|e| {
                                matches!(body.expr(e).kind, hir::ExprKind::ArrayLit(_))
                            })
                        });
                    if let Some(braces) = d
                        .strip_prefix(&ty)
                        .filter(|rest| is_array_literal && rest.starts_with("{{"))
                    {
                        let _ = writeln!(self.header, "    {ty} {fname}{braces};");
                    } else {
                        let _ = writeln!(self.header, "    {ty} {fname} = {d};");
                    }
                    defaults.push(d);
                }
                None => {
                    let _ = writeln!(self.header, "    {ty} {fname}{{}};");
                    // `x = {}` is value-initialisation for anything assignable, pointers
                    // included; `T{}` is not — `int32_t*{}` does not parse.
                    defaults.push("{}".to_owned());
                }
            }
        }

        let sig = self.struct_sig_or_empty(sym);
        let mut ctors = 0usize;
        let mut fns = 0usize;
        for m in &s.members {
            match &m.kind {
                // `Allocators::Global` is a function evaluated where it is named, so the
                // address of a `thread_local` static is each thread's own (spec §7.3).
                MemberKind::Const(c) => {
                    let ty = sig
                        .consts
                        .iter()
                        .find(|x| x.name == c.name.name)
                        .map(|x| x.ty.clone())
                        .unwrap_or(Ty::Error);
                    let ty = self.cpp_ty(&ty);
                    let _ = writeln!(self.header, "    static {ty} {}();", sanitize(&c.name.name));
                }
                MemberKind::Ctor(_) => {
                    let owner = BodyOwner::Ctor { owner: sym, index: ctors };
                    ctors += 1;
                    if self.ctor_takes_abstract(&owner) {
                        continue;
                    }
                    let params = self.decl_params(&owner);
                    match self.heap_ctor(&owner, &name) {
                        Some((list, _)) => {
                            // Taking only a placement, it must not convert one to a value.
                            let explicit = if list.is_empty() { "explicit " } else { "" };
                            let _ = writeln!(self.header, "    {explicit}{name}({params});");
                            let _ = writeln!(self.header, "    {name}({list});");
                        }
                        None => {
                            let _ = writeln!(self.header, "    {name}({params});");
                        }
                    }
                }
                MemberKind::Fn(f) => {
                    let key =
                        sig.method_keys.get(fns).cloned().unwrap_or_else(|| f.name.name.clone());
                    fns += 1;
                    // A method with parameters of its own is not a member: each instance is
                    // a free function of its own (`method_instance_fn`, spec §8.4).
                    if !f.generics.is_empty() || !self.has_method(sym, args, &key) {
                        continue;
                    }
                    let method = f.name.name.clone();
                    let owner = BodyOwner::Method { owner: sym, name: key };
                    let params = self.decl_params(&owner);
                    let ret = self.body_ret_ty(&owner);
                    // A function with no receiver is C++'s `static` member, and has no
                    // `this` to be `const` about (spec §7.3).
                    let cst = match f.self_param {
                        None => "",
                        Some(s) if s.is_mut => "",
                        Some(_) => " const",
                    };
                    let stat = if f.self_param.is_none() { "static " } else { "" };
                    // `virtual` / `override`, both spelled in the output because both were
                    // spelled in the source; a body-less `virtual` is C++'s `= 0`
                    // (spec §7.3, 18.32).
                    let (pre, post) = match f.dispatch {
                        Dispatch::Static => ("", ""),
                        Dispatch::Virtual if f.body.is_none() => ("virtual ", " = 0"),
                        Dispatch::Virtual => ("virtual ", ""),
                        Dispatch::Override => ("", " override"),
                    };
                    let _ = writeln!(
                        self.header,
                        "    {pre}{stat}{ret} {}({params}){cst}{post};",
                        sanitize(&method)
                    );
                }
                _ => {}
            }
        }

        // The special members of spec §6.6. Everything C++ needs is synthesised from the
        // at-most-three Dazzle declares, and a move-only type has its copy operations
        // deleted so that a hole in flow analysis is still caught by the C++ compiler.
        let copyable = self.table.copyable(&self.self_type(sym));
        let has_drop = sig.drop.is_some();
        // An instance whose arguments are not copyable has no `copy`, written or not
        // (spec §8.2, §18.26): its copy operations are deleted like any move-only type's.
        let has_copy = sig.copy.is_some() && copyable;
        // A type with a `virtual` method — its own or a base's — has its `drop` made
        // virtual too (spec §7.3, 18.32).
        let polymorphic = sig.polymorphic;
        // A copy built into a placement is one more constructor (T-0140), so a type copied
        // field by field spells out the special members C++ would otherwise give it.
        let placed_copy = self.placed_copy(&self.self_type(sym));
        let needs_special = has_drop
            || has_copy
            || !copyable
            || ctors > 0
            || polymorphic
            || placed_copy == Some(PlacedCopy::Memberwise);
        if needs_special {
            self.header.push('\n');
            // A user constructor suppresses C++'s implicit default one, and `let v: T`
            // has to keep working (spec §6.2) — unless a user constructor can already be
            // called with no arguments, which is then what `let v: T` runs, and a defaulted
            // one beside it would be a redeclaration.
            // C++ gets no defaults, so a constructor that takes arguments but needs none is
            // given a default constructor of its own, defined beside it (`nullary_ctor`).
            match nullary_ctor(&sig) {
                None => {
                    let _ = writeln!(self.header, "    {name}() = default;");
                }
                Some(i) if !sig.ctors[i].params.is_empty() => {
                    let _ = writeln!(self.header, "    {name}();");
                }
                Some(_) => {}
            }
        }
        // A polymorphic type with no `drop` of its own still needs the virtual destructor,
        // so that destroying a derived value through this type does the right thing. The
        // derived type's own `~T()` overrides it. The first polymorphic type of a chain
        // declares it, which need not be the root: a base with no `virtual` method has none.
        let base_polymorphic =
            base.and_then(|b| self.table.struct_sig(b)).is_some_and(|b| b.polymorphic);
        if polymorphic && !has_drop && !base_polymorphic {
            let _ = writeln!(self.header, "    virtual ~{name}() = default;");
        }
        // A virtual destructor has a form that also frees, through `operator delete`, which
        // is libstdc++'s. Nothing Dazzle writes uses `delete` (its allocators free), so the
        // chain's first polymorphic type gives one of its own, and the library is not needed.
        if polymorphic && !base_polymorphic {
            let _ = writeln!(self.header, "    static void operator delete(void*) {{}}");
        }
        // What a `Box` of a base frees, as this type: its size and alignment, read through
        // the vtable by `std`'s `dyn_sizeof` and `dyn_alignof` (spec §14.5, D-0104).
        if polymorphic {
            let (pre, post) = if base_polymorphic { ("", " override") } else { ("virtual ", "") };
            let _ = writeln!(
                self.header,
                "    {pre}size_t _dz_size() const{post} {{ return sizeof({name}); }}\n    \
                 {pre}size_t _dz_align() const{post} {{ return alignof({name}); }}"
            );
        }
        if has_drop {
            // `drop` is virtual once the type or a base has a `virtual` method, so a
            // value destroyed through a base reference runs the right one (spec §7.3).
            let v = if polymorphic { "virtual " } else { "" };
            let _ = writeln!(self.header, "    {v}~{name}();");
        }
        if placed_copy.is_some() {
            let alloc = self.allocator_ty();
            let _ = writeln!(
                self.header,
                "    {name}(::dz::rt::copy_tag, const {name}& other, {alloc} {RESULT_PLACEMENT});"
            );
        }
        if has_copy {
            let _ = writeln!(self.header, "    {name}(const {name}& other);");
            let _ = writeln!(self.header, "    {name}& operator=(const {name}& other);");
        } else if !copyable {
            let _ = writeln!(self.header, "    {name}(const {name}&) = delete;");
            let _ = writeln!(self.header, "    {name}& operator=(const {name}&) = delete;");
        } else if needs_special {
            let _ = writeln!(self.header, "    {name}(const {name}&) = default;");
            let _ = writeln!(self.header, "    {name}& operator=(const {name}&) = default;");
        }
        // The same types `struct_bodies` gives move members to: a `copy` of its own counts,
        // since a C++ default move would leave its plain fields unreset (§6.4).
        if has_drop || has_copy || !copyable {
            // A moved-from value is reset, never unspecified (§6.4), so the steal is
            // followed by a reset rather than by whatever C++ would leave.
            let _ = writeln!(self.header, "    {name}({name}&& other);");
            let _ = writeln!(self.header, "    {name}& operator=({name}&& other);");
            self.header.push_str(
                "\n    // Spec §6.4: the source of a move is reset, running no code of the\n\
                 \x20   // program's, so running its `drop` afterwards is safe and does nothing.\n\
                 \x20   void reset_to_defaults__() {\n",
            );
            // A base with a move constructor of its own reset its fields as it was moved.
            let base_resets = base.is_some_and(|b| {
                let base_args = self.table.args_as(sym, args, b);
                self.moves_itself(b, &base_args)
            });
            let first = if base_resets { inherited } else { 0 };
            let lines = self.reset_lines(sym, &fields, &defaults, first);
            self.header.push_str(&lines);
            self.header.push_str("    }\n");
        } else {
            if needs_special {
                let _ = writeln!(self.header, "    {name}({name}&&) = default;");
                let _ = writeln!(self.header, "    {name}& operator=({name}&&) = default;");
            }
            // C++'s own move leaves this type's source as it was, and building a default to
            // assign over it would run the code a move must not (spec §6.4, D-0116).
            if self.zero_value_is_seen(&Ty::Named { sym, args: args.to_vec() }) {
                let lines = self.reset_lines(sym, &fields, &defaults, 0);
                let _ = write!(self.header, "    void empty_fields__() {{\n{lines}    }}\n");
            }
        }
        let literal_ctor = self.literal_ctor(sym, args);
        let self_ty = Ty::Named { sym, args: args.to_vec() };
        if !self.literal_is_aggregate(sym, &self_ty) {
            // Declaring it takes away the default constructor C++ would otherwise give.
            if !needs_special && !literal_ctor {
                let _ = writeln!(self.header, "    {name}() = default;");
            }
            let _ = writeln!(self.header, "{}", build_ctor(&name));
        }
        if literal_ctor {
            let mut params = Vec::new();
            let mut list = Vec::new();
            let mut inits = Vec::new();
            // Declaring it takes away the default constructor C++ would otherwise give.
            if !needs_special {
                let _ = writeln!(self.header, "    {name}() = default;");
            }
            for (i, (fname, fty)) in fields.iter().enumerate().skip(inherited) {
                let ty = self.member_ty(fty);
                let default = match defaults[i].as_str() {
                    "{}" => format!("::dz::rt::value_init<{ty}>()"),
                    d => d.to_owned(),
                };
                params.push(format!("class _dz_F{i}"));
                list.push(format!("_dz_F{i} _dz_f{i}"));
                inits.push(format!(
                    "{fname}(::dz::rt::field_value<{ty}>(_dz_f{i}, [&]() -> {ty} {{ return {default}; }}))"
                ));
            }
            let _ = writeln!(
                self.header,
                "    template <{}>\n    {name}(::dz::rt::fields_tag, {})\n        : {} {{}}",
                params.join(", "),
                list.join(", "),
                inits.join(",\n          ")
            );
        }
        self.handle_upcast_ctor(sym, args, &name);

        self.header.push_str("};\n\n");
        self.assert_trivially_copyable(&name, sym, args);
    }

    /// Where Dazzle says a type is trivially copyable, C++ must agree (spec §5.5, T-0133).
    /// `List` and `HashMap` move such a type with `memcpy` and `memmove`, which C++ defines
    /// only on a type it calls trivially copyable; one it does not would be outside its
    /// object model, however the bytes come out. Checked by the C++ compiler, so a type
    /// that drifts apart fails the build rather than going unnoticed.
    fn assert_trivially_copyable(&mut self, name: &str, sym: SymbolId, args: &[Ty]) {
        if self.table.trivially_copyable(&Ty::Named { sym, args: args.to_vec() }) {
            let _ = writeln!(
                self.header,
                "static_assert(__is_trivially_copyable({name}), \"Dazzle calls `{name}` \
                 trivially copyable, so C++ must too (spec \\u00a75.5)\");\n"
            );
        }
    }

    /// `Rc<Button>` → `Rc<UiElement>` (spec §14.5, 18.64): the checker allowed it, and this
    /// is the conversion, as a constructor template on the instance. It accepts another
    /// instance only when its value pointer converts *implicitly* to this one's — a derived
    /// type to its base, never the other way — and a lvalue `Box` never, since `O*` of a
    /// reference type does not exist, so a move-only box is not silently stolen from.
    fn handle_upcast_ctor(&mut self, sym: SymbolId, args: &[Ty], name: &str) {
        let symbol = self.res.symbol(sym);
        if symbol.module != self.res.prelude || args.len() != 1 {
            return;
        }
        let kind = symbol.name.clone();
        let base = self.cpp_ty(&args[0]);
        let h = &mut self.header;
        h.push_str(
            "\n    // Spec §14.5, 18.64: a handle to a derived struct is one to its base.\n",
        );
        match kind.as_str() {
            "Rc" | "Weak" => {
                let count = if kind == "Rc" { "strong" } else { "weak" };
                let _ = writeln!(
                    h,
                    "    template <class O, class = decltype(::dz::rt::implicit_ptr<{base}>(static_cast<O*>(nullptr)->m_value))>\n    \
                     {name}(const O& o) : m_header(o.m_header), m_value(o.m_value) {{\n        \
                     if (m_header != nullptr) {{ ::dz::rt::native::rc_count_add(&m_header->{count}); }}\n    }}"
                );
            }
            // The checker allows it only to a base with a vtable (DZ0588), which in single
            // inheritance is at the derived value's own address, so the allocator just
            // before the value is still found from the base's pointer (D-0104).
            "Box" => {
                let _ = writeln!(
                    h,
                    "    template <class O, class = decltype(::dz::rt::implicit_ptr<{base}>(static_cast<O*>(nullptr)->m_ptr))>\n    \
                     {name}(O&& o) : m_ptr(o.m_ptr) {{ o.m_ptr = nullptr; }}"
                );
            }
            _ => {}
        }
    }

    fn struct_bodies(&mut self, s: &StructDecl, sym: SymbolId, args: &[Ty]) {
        let name = self.struct_cpp_name(s, sym, args);
        let inline = self.def_prefix;
        let mut ctors = 0usize;
        let keys = self.table.struct_sig(sym).map(|s| s.method_keys.clone()).unwrap_or_default();
        let mut fns = 0usize;
        for m in &s.members {
            match &m.kind {
                MemberKind::Const(c) => {
                    let owner = BodyOwner::AssocConst { owner: sym, name: c.name.name.clone() };
                    let Some(body) = self.find_body(&owner) else { continue };
                    let ty = self
                        .table
                        .struct_sig(sym)
                        .and_then(|st| st.consts.iter().find(|x| x.name == c.name.name))
                        .map(|x| x.ty.clone())
                        .unwrap_or(Ty::Error);
                    let cpp_ty = self.cpp_ty(&ty);
                    let (pre, value) = self.in_body(body, |e| {
                        let root = body.block(body.root);
                        match root.stmts.first().map(|st| body.stmt(*st)) {
                            Some(hir::Stmt { kind: hir::StmtKind::Expr(v), .. }) => {
                                e.stored(&ty, *v)
                            }
                            _ => "{}".to_owned(),
                        }
                    });
                    let cname = sanitize(&c.name.name);
                    self.current_fn = format!("{name}::{cname}");
                    // A constant is a value, so its function is always in the header, where
                    // a use in another module inlines to the value: `Allocators::Global`
                    // runs on every move of a `String` (T-0153).
                    let mut def = format!("inline {cpp_ty} {name}::{cname}() {{\n");
                    for l in pre.lines() {
                        let _ = writeln!(def, "    {l}");
                    }
                    let _ = writeln!(def, "    return {value};\n}}\n");
                    self.inline_defs.push_str(&def);
                }
                MemberKind::Ctor(_) => {
                    let owner = BodyOwner::Ctor { owner: sym, index: ctors };
                    ctors += 1;
                    if self.ctor_takes_abstract(&owner) {
                        continue;
                    }
                    let params = self.decl_params(&owner);
                    self.current_fn = format!("{name}::{name}");
                    // `: UiElement(w)` is a C++ member-initialiser list, which is the only
                    // place a base can be constructed (spec §7.3, 18.32).
                    let mut init = self.base_init(&owner);
                    let opening = self.ctor_opening_inits(&owner, sym);
                    if !opening.is_empty() {
                        init.push_str(if init.is_empty() { " : " } else { ", " });
                        init.push_str(&opening.join(", "));
                    }
                    let head = format!("{inline}{name}::{name}({params}){init} {{");
                    self.emit_body(&owner, &head);
                    // `emit_body` writes nothing in some passes, and leaves these set.
                    self.lifted_stmts = 0;
                    self.lifted_params.clear();
                    if let Some((_, def)) = self.heap_ctor(&owner, &name) {
                        let _ = writeln!(self.out, "{inline}{name}::{def}\n");
                    }
                    // `let v: T` runs a constructor every argument of which has a default
                    // (spec §6.2), so C++'s default constructor delegates to it with them.
                    let sig = self.struct_sig_or_empty(sym);
                    let index = ctors - 1;
                    if nullary_ctor(&sig) == Some(index) && !sig.ctors[index].params.is_empty() {
                        if let Some(body) = self.find_body(&owner) {
                            let defaults: Vec<String> = body
                                .param_defaults
                                .iter()
                                .flatten()
                                .map(|d| self.render_default(body, *d, body.span))
                                .collect();
                            let _ = writeln!(
                                self.out,
                                "{inline}{name}::{name}() : {name}({}) {{}}\n",
                                defaults.join(", ")
                            );
                        }
                    }
                }
                MemberKind::Fn(f) => {
                    let key = keys.get(fns).cloned().unwrap_or_else(|| f.name.name.clone());
                    fns += 1;
                    if !f.generics.is_empty() || !self.has_method(sym, args, &key) {
                        continue;
                    }
                    let method = f.name.name.clone();
                    let owner = BodyOwner::Method { owner: sym, name: key };
                    // A body-less `virtual fn` is `= 0` in the declaration and has no
                    // definition at all — there is nothing to define (spec §7.3, 18.32).
                    if f.dispatch == Dispatch::Virtual && f.body.is_none() {
                        continue;
                    }
                    let params = self.decl_params(&owner);
                    let ret = self.body_ret_ty(&owner);
                    let cst = match f.self_param {
                        Some(s) if !s.is_mut => " const",
                        _ => "",
                    };
                    self.current_fn = format!("{name}::{method}");
                    let head =
                        format!("{inline}{ret} {name}::{}({params}){cst} {{", sanitize(&method));
                    self.emit_body(&owner, &head);
                }
                _ => {}
            }
        }
        // `impl Drop` and `impl Copy` are the destructor and the copy constructor (spec
        // §6.1, §6.6). Their bodies live with the implementation; they are emitted here,
        // as members, because that is what they are in C++.
        let sig = self.struct_sig_or_empty(sym);
        if sig.drop.is_some() {
            self.current_fn = format!("{name}::drop");
            let head = format!("{inline}{name}::~{name}() {{");
            self.emit_body(&BodyOwner::Drop(sym), &head);
        }
        if sig.copy.is_some() && self.table.copyable(&self.self_type(sym)) {
            // §6.6: the copy constructor's body runs on a defaults-initialised `*this`,
            // which is exactly what the member initialisers give it.
            let owner = BodyOwner::Copy(sym);
            let param = match self.find_body(&owner) {
                Some(b) => match b.params.get(1) {
                    Some(p) => param_names(b)[p.index()].clone(),
                    None => "other".to_owned(),
                },
                None => "other".to_owned(),
            };
            self.current_fn = format!("{name}::copy");
            if self.placed_copy(&self.self_type(sym)) == Some(PlacedCopy::Written) {
                // The `copy` builds into the placement it is given (T-0140); the plain
                // copy constructor, which every C++ copy runs, gives it the heap.
                let alloc = self.allocator_ty();
                let head = format!(
                    "{inline}{name}::{name}(::dz::rt::copy_tag, const {name}& {param}, \
                     [[maybe_unused]] {alloc} {RESULT_PLACEMENT}) {{"
                );
                self.emit_body(&owner, &head);
                let heap = self.heap_placement();
                self.line(&format!(
                    "{inline}{name}::{name}(const {name}& {param}) : {name}(::dz::rt::copy_tag{{}}, \
                     {param}, {heap}) {{}}"
                ));
                self.out.push('\n');
            } else {
                let head = format!("{inline}{name}::{name}(const {name}& {param}) {{");
                self.emit_body(&owner, &head);
            }
            self.copy_assignment(&name, &param);
        }
        if self.placed_copy(&self.self_type(sym)) == Some(PlacedCopy::Memberwise) {
            self.memberwise_copy(&name, sym);
        }
        if self.table.struct_sig(sym).is_some_and(|s| s.drop.is_some() || s.copy.is_some())
            || !self.table.copyable(&self.self_type(sym))
        {
            self.move_members(&name, sym, args);
        }
    }

    /// Whether `sym` has a move constructor of its own, which resets its source (spec §6.6).
    fn moves_itself(&self, sym: SymbolId, args: &[Ty]) -> bool {
        self.table.struct_sig(sym).is_some_and(|s| s.drop.is_some() || s.copy.is_some())
            || !self.table.copyable(&Ty::Named { sym, args: args.to_vec() })
    }

    /// Whether a field's default runs code of the program's when it is built: a `= expr`
    /// with a call in it, or a zero value that reaches a zero-argument constructor. Such a
    /// default must not be built just to be overwritten (T-0263). `std`'s types count as
    /// not, since what they build at their defaults owns nothing and says nothing.
    fn default_is_seen(&self, owner: SymbolId, index: usize, ty: &Ty) -> bool {
        match self.find_body(&BodyOwner::FieldDefault { owner, index }) {
            Some(body) => body_value(body).map_or(true, |v| self.runs_code(body, v)),
            None => self.zero_value_is_seen(ty),
        }
    }

    /// [`Self::default_is_seen`] for a field of a union variant's payload.
    fn payload_default_is_seen(
        &self,
        owner: SymbolId,
        variant: usize,
        index: usize,
        ty: &Ty,
    ) -> bool {
        match self.find_body(&BodyOwner::PayloadDefault { owner, variant, index }) {
            Some(body) => body_value(body).map_or(true, |v| self.runs_code(body, v)),
            None => self.zero_value_is_seen(ty),
        }
    }

    /// Whether a literal of this union builds its payload straight into place (T-0263): a
    /// default of its first variant, which the literal would otherwise build first, or of
    /// any variant's payload, runs code of the program's.
    fn union_builds_in_place(&self, sym: SymbolId, args: &[Ty]) -> bool {
        if self.res.symbol(sym).module == self.res.prelude {
            return false;
        }
        let Some(ItemSig::Union { variants, .. }) = self.table.get(sym) else { return false };
        variants.iter().enumerate().any(|(vi, v)| match v.carries {
            Some(c) => self.zero_value_is_seen(&Ty::Named { sym: c, args: Vec::new() }),
            None => self
                .table
                .payload_types(sym, args, v)
                .iter()
                .enumerate()
                .any(|(i, t)| self.payload_default_is_seen(sym, vi, i, t)),
        })
    }

    /// The statements that reset a moved-from value's fields from index `first` on (spec
    /// §6.4, D-0116): a default that is a constant is written, and a field whose default
    /// runs code is left empty, so a move runs none of the program's code.
    fn reset_lines(
        &self,
        sym: SymbolId,
        fields: &[(String, Ty)],
        defaults: &[String],
        first: usize,
    ) -> String {
        let declared_in = self.declaring_types(sym);
        let mut out = String::new();
        for (i, (fname, fty)) in fields.iter().enumerate().skip(first) {
            // A move-only member was reset by its own move constructor, and its
            // assignment is deleted, so touching it again would not even compile.
            if !self.table.copyable(fty) && !matches!(fty, Ty::OwnPtr { .. }) {
                continue;
            }
            let owner = declared_in.get(i).copied().flatten().unwrap_or(sym);
            if self.default_is_seen(owner, i, fty) {
                let _ = writeln!(out, "        ::dz::rt::leave_empty({fname});");
            } else {
                let _ = writeln!(out, "        {fname} = {};", defaults[i]);
            }
        }
        out
    }

    fn zero_value_is_seen(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Named { sym, args } => {
                if self.res.symbol(*sym).module == self.res.prelude {
                    return false;
                }
                // A union's default is its first variant, at its defaults (spec §6.2).
                if let Some(ItemSig::Union { variants, .. }) = self.table.get(*sym) {
                    let Some(v) = variants.first() else { return false };
                    if let Some(c) = v.carries {
                        return self.zero_value_is_seen(&Ty::Named { sym: c, args: Vec::new() });
                    }
                    let tys = self.table.payload_types(*sym, args, v);
                    return tys
                        .iter()
                        .enumerate()
                        .any(|(i, t)| self.payload_default_is_seen(*sym, 0, i, t));
                }
                let Some(s) = self.table.struct_sig(*sym) else { return false };
                nullary_ctor(s).is_some()
                    || self.table.field_types(*sym, args, &s.fields).iter().enumerate().any(
                        |(i, t)| {
                            let owner = s.fields[i].declared_in.unwrap_or(*sym);
                            self.default_is_seen(owner, i, t)
                        },
                    )
            }
            Ty::Optional(inner) | Ty::Fallible(inner) | Ty::Array { elem: inner, .. } => {
                self.zero_value_is_seen(inner)
            }
            Ty::Tuple(parts) => parts.iter().any(|t| self.zero_value_is_seen(t)),
            _ => false,
        }
    }

    /// Whether a literal of this type is a C++ aggregate, built by listing its fields.
    fn literal_is_aggregate(&self, sym: SymbolId, ty: &Ty) -> bool {
        self.table.struct_sig(sym).is_some_and(|s| {
            s.ctors.is_empty()
                && s.copy.is_none()
                && s.drop.is_none()
                && s.base.is_none()
                && !s.polymorphic
        }) && self.table.copyable(ty)
            // A copy into a placement is a constructor of its own (T-0140).
            && self.placed_copy(ty).is_none()
    }

    /// Whether this type's literals go through its `fields_tag` constructor (T-0263): it is
    /// not an aggregate, so a literal would build every field at its default and assign
    /// over it, and a default here runs code the program can see. Every other type keeps
    /// the cheaper literal it has. It takes the type's own fields: a base is built at its
    /// defaults, and a member-initialiser list cannot name a base's fields.
    fn literal_ctor(&self, sym: SymbolId, args: &[Ty]) -> bool {
        let Some(s) = self.table.struct_sig(sym) else { return false };
        if !s.ctors.is_empty()
            || self.is_foreign(sym)
            || self.thin_impl(sym).is_some()
            || self.literal_is_aggregate(sym, &Ty::Named { sym, args: args.to_vec() })
        {
            return false;
        }
        let tys = self.table.field_types(sym, args, &s.fields);
        tys.iter().enumerate().skip(s.inherited).any(|(i, t)| self.default_is_seen(sym, i, t))
    }

    /// The text of each field up to the last one written, for an aggregate literal that
    /// leaves out a field ahead of one it writes, whose default would otherwise be built
    /// and overwritten (T-0263). `None` where that is not needed, or a default left out
    /// cannot be written at the literal: it reads the object, or names a type parameter.
    fn aggregate_gap_defaults(
        &mut self,
        sym: SymbolId,
        args: &[Ty],
        values: &[(usize, String)],
    ) -> Option<Vec<(usize, String)>> {
        let s = self.table.struct_sig(sym)?;
        let tys = self.table.field_types(sym, args, &s.fields);
        let has_default: Vec<bool> = s.fields.iter().map(|f| f.has_default).collect();
        // Also any aggregate with something to drop: the lambda it is built in otherwise
        // assigns a field over its default and returns a named value, each a `drop` on a
        // value the program never had, the second only where the C++ compiler does not elide
        // the copy (T-0260).
        let drops = self.table.needs_drop(&Ty::Named { sym, args: args.to_vec() });
        if !drops && !values.iter().any(|(i, _)| self.default_is_seen(sym, *i, &tys[*i])) {
            return None;
        }
        let last = values.iter().map(|v| v.0).max()?;
        let mut out = Vec::new();
        for i in 0..=last {
            if values.iter().any(|v| v.0 == i) {
                continue;
            }
            let t = self.member_ty(&tys[i]);
            if !has_default[i] {
                out.push((i, format!("::dz::rt::value_init<{t}>()")));
                continue;
            }
            let body = self.find_body(&BodyOwner::FieldDefault { owner: sym, index: i })?;
            let reads_self = body
                .exprs
                .iter()
                .any(|x| matches!(x.kind, hir::ExprKind::Local(l) if body.local(l).name == "self"));
            if reads_self || !args.is_empty() {
                return None;
            }
            let d = self.field_default(sym, i)?;
            out.push((i, format!("static_cast<{t}>({d})")));
        }
        Some(out)
    }

    /// Whether a constructor's opening assignment can read `e` from a member-initialiser
    /// list, before the body's own bindings exist: a literal, a parameter, or a call of
    /// those. A value that keeps an allocator may be placed in a region of the body's.
    fn liftable_value(&self, body: &hir::Body, e: ExprId, consumed: &[LocalId], top: bool) -> bool {
        use hir::ExprKind as K;
        let param = |l: LocalId| body.params.contains(&l) && body.local(l).name != "self";
        match &body.expr(e).kind {
            K::Int(_) | K::Float(_) | K::Bool(_) | K::Char(_) | K::Str(_) => true,
            K::Local(l) => param(*l) && !self.table.needs_drop(&body.local(*l).ty),
            K::Move(inner) => match body.expr(*inner).kind {
                K::Local(l) if param(l) => {
                    !self.table.needs_drop(&body.local(l).ty) || (top && consumed.contains(&l))
                }
                _ => false,
            },
            K::Call { callee: hir::Callee::Ctor { .. } | hir::Callee::Fn { .. }, args } => {
                !dz_flow::placement::keeps_allocator(self.table, self.res, body.ty(e))
                    && args.iter().all(|a| self.liftable_value(body, *a, consumed, false))
            }
            _ => false,
        }
    }

    /// A constructor's opening `field = value` statements, as member initialisers, so the
    /// field is built from its value and its default never runs (T-0263). Sets
    /// `lifted_stmts` to how many statements these replace.
    ///
    /// Only where a default would have run code the program can see, so every other
    /// constructor is emitted as it was. C++ builds fields in declaration order, so the
    /// statements must be in it, and a value with effects must not run ahead of a later
    /// field's default that also has them.
    fn ctor_opening_inits(&mut self, owner: &BodyOwner, sym: SymbolId) -> Vec<String> {
        use hir::ExprKind as K;
        let Some(body) = self.find_body(owner) else { return Vec::new() };
        let Some(s) = self.table.struct_sig(sym) else { return Vec::new() };
        let tys = self.table.field_types(sym, &self.args_for(sym), &s.fields);
        let names: Vec<String> = s.fields.iter().map(|f| sanitize(&f.name)).collect();
        let inherited = s.inherited;
        let consumed = consumed_params(body, self.table);
        let mut picked: Vec<(usize, ExprId)> = Vec::new();
        for st in &body.block(body.root).stmts {
            let hir::StmtKind::Assign { target, op: AssignOp::Assign, value, bind: false } =
                body.stmt(*st).kind
            else {
                break;
            };
            let K::Field { base, index } = body.expr(target).kind else { break };
            if !is_self_expr(body, base)
                || index < inherited
                || picked.last().is_some_and(|p| p.0 >= index)
                || !self.liftable_value(body, value, &consumed, true)
            {
                break;
            }
            picked.push((index, value));
        }
        loop {
            let lifted: Vec<usize> = picked.iter().map(|p| p.0).collect();
            let early = picked.iter().position(|&(i, v)| {
                expr_effects(body, v)
                    && (i + 1..tys.len())
                        .any(|j| !lifted.contains(&j) && self.default_is_seen(sym, j, &tys[j]))
            });
            match early {
                Some(p) => picked.truncate(p),
                None => break,
            }
        }
        let Some(last) = picked.iter().rposition(|&(i, _)| self.default_is_seen(sym, i, &tys[i]))
        else {
            return Vec::new();
        };
        picked.truncate(last + 1);

        let param_names = param_names(body);
        let mut inits = Vec::new();
        let mut params = Vec::new();
        for &(index, value) in &picked {
            let moved_param = match body.expr(value).kind {
                K::Move(inner) => match body.expr(inner).kind {
                    K::Local(l) if consumed.contains(&l) => Some(l),
                    _ => None,
                },
                _ => None,
            };
            let text = if let Some(l) = moved_param {
                params.push(l);
                let arg = incoming_name(&param_names[l.index()], self.table, &body.local(l).ty);
                format!("::dz::rt::mv({arg})")
            } else {
                let target = tys[index].clone();
                let (pre, v) = self.in_body(body, |e| e.stored(&target, value));
                if !pre.trim().is_empty() {
                    return Vec::new();
                }
                if self.table.copyable(body.ty(value))
                    || !matches!(body.expr(value).kind, K::Move(_))
                {
                    v
                } else {
                    format!("::dz::rt::mv({v})")
                }
            };
            inits.push(format!("{}({text})", names[index]));
        }
        self.lifted_stmts = picked.len();
        self.lifted_params = params;
        inits
    }

    /// The copy into a placement of a type with no `copy` of its own (T-0140): each field
    /// that keeps an allocator is copied into the placement by its own placed copy, and
    /// every other field as C++ copies it.
    fn memberwise_copy(&mut self, name: &str, sym: SymbolId) {
        let alloc = self.allocator_ty();
        let mut inits = Vec::new();
        for (f, ty) in self.field_list(sym) {
            if self.placed_copy(&ty).is_some() {
                let t = self.cpp_ty(&ty);
                inits.push(format!(
                    "{f}({t}(::dz::rt::copy_tag{{}}, other.{f}, {RESULT_PLACEMENT}))"
                ));
            } else {
                inits.push(format!("{f}(other.{f})"));
            }
        }
        let inits =
            if inits.is_empty() { String::new() } else { format!(" : {}", inits.join(", ")) };
        self.line(&format!(
            "{}{name}::{name}(::dz::rt::copy_tag, const {name}& other, [[maybe_unused]] {alloc} \
             {RESULT_PLACEMENT}){inits} {{}}",
            self.def_prefix
        ));
        self.out.push('\n');
    }

    /// Copy assignment, lowered exactly as spec §6.6 writes it: destroy, put the object
    /// back at its defaults, then run the user's `copy`. The self-assignment guard is what
    /// keeps `x = x` from destroying `x` before reading it.
    fn copy_assignment(&mut self, name: &str, param: &str) {
        self.line(&format!(
            "{}{name}& {name}::operator=(const {name}& {param}) {{",
            self.def_prefix
        ));
        self.indent += 1;
        self.line(&format!("if (this == &{param}) {{ return *this; }}"));
        self.line(&format!("this->~{name}();"));
        self.line(&format!("new (static_cast<void*>(this)) {name}();"));
        self.line(&format!("new (static_cast<void*>(this)) {name}({param});"));
        self.line("return *this;");
        self.indent -= 1;
        self.line("}");
        self.out.push('\n');
    }

    /// The move constructor and move assignment of spec §6.6: steal each field, then put
    /// the source back as §6.4 says, so running its `drop` is safe and does nothing.
    fn move_members(&mut self, name: &str, sym: SymbolId, args: &[Ty]) {
        let fields = self.field_list(sym);
        let arenas = self.arena_fields(sym);
        let inherited = self.table.struct_sig(sym).map_or(0, |s| s.inherited);
        // Built from the source in the member-initialiser list, so no field is first built
        // at its default, which may run a constructor of the program's (T-0263). Every field
        // is moved, never copied: a copyable field such as a `String` or a `List` would
        // otherwise be copied in full and then reset, on every move. Moving a plain value is
        // copying it, so this is the same for a number or a pointer. An owner arena goes
        // with its field's elements, which are in it (T-0120). `decltype(other.f)` rather
        // than `decltype(f)`, since a field may be called `other`.
        let mut inits = Vec::new();
        if let Some(b) = self.table.struct_sig(sym).and_then(|s| s.base) {
            let base_args = self.table.args_as(sym, args, b);
            let b = if base_args.is_empty() {
                self.qualify(b)
            } else {
                self.qualify_instance(b, &base_args)
            };
            inits.push(format!("{b}(static_cast<{b}&&>(other))"));
        }
        for (index, (f, _)) in fields.iter().enumerate() {
            if arenas.contains(&index) {
                let slot = arena_slot_name(f);
                inits.push(format!("{slot}(static_cast<decltype(other.{slot})&&>(other.{slot}))"));
            }
            if index >= inherited {
                inits.push(format!("{f}(static_cast<decltype(other.{f})&&>(other.{f}))"));
            }
        }
        let inits =
            if inits.is_empty() { String::new() } else { format!(" : {}", inits.join(", ")) };
        self.line(&format!("{}{name}::{name}({name}&& other){inits} {{", self.def_prefix));
        self.indent += 1;
        self.line("other.reset_to_defaults__();");
        self.indent -= 1;
        self.line("}");
        self.out.push('\n');

        self.line(&format!("{}{name}& {name}::operator=({name}&& other) {{", self.def_prefix));
        self.indent += 1;
        self.line("if (this == &other) { return *this; }");
        self.line(&format!("this->~{name}();"));
        self.line(&format!("new (static_cast<void*>(this)) {name}(static_cast<{name}&&>(other));"));
        self.line("return *this;");
        self.indent -= 1;
        self.line("}");
        self.out.push('\n');
    }

    /// The C++ name and type of each field, in declaration order — read through the
    /// instance being emitted, so `Buffer<f32>`'s `m_data` is a `float*` (spec §8.4).
    fn field_list(&self, sym: SymbolId) -> Vec<(String, Ty)> {
        let Some(s) = self.table.struct_sig(sym) else { return Vec::new() };
        let tys = self.table.field_types(sym, &self.args_for(sym), &s.fields);
        s.fields.iter().zip(tys).map(|(f, t)| (sanitize(&f.name), t)).collect()
    }

    /// For each of `sym`'s fields, the type that declared it — `None` for its own, the
    /// base (or the base's base) for one it inherited (spec §7.3, 18.32).
    fn declaring_types(&self, sym: SymbolId) -> Vec<Option<SymbolId>> {
        match self.table.struct_sig(sym) {
            Some(s) => s.fields.iter().map(|f| f.declared_in).collect(),
            None => Vec::new(),
        }
    }

    /// A field's `= expr` default, rendered. Field defaults are ordinary expressions but
    /// live in a member initialiser, where nothing can be hoisted — so one that needs
    /// statements is built by a lambda called in place.
    fn field_default(&mut self, sym: SymbolId, index: usize) -> Option<String> {
        self.default_value(&BodyOwner::FieldDefault { owner: sym, index })
    }

    /// The value of a default's body, a struct field's or a union payload field's, rendered.
    fn default_value(&mut self, owner: &BodyOwner) -> Option<String> {
        let body = self.find_body(owner)?;
        let (pre, text) = self.in_body(body, |e| {
            let root = body.block(body.root);
            match root.stmts.first().map(|s| body.stmt(*s)) {
                Some(hir::Stmt { kind: hir::StmtKind::Expr(v), .. }) => e.expr(*v),
                _ => "0".to_owned(),
            }
        });
        if !pre.trim().is_empty() {
            return Some(Self::immediately_invoked(&pre, &text));
        }
        Some(text)
    }

    // --- unions (spec §7.5) ------------------------------------------------

    /// A tagged union, or with `args` one instance of a generic one (spec §7.5, §8.4).
    /// A union's methods, declared inside it as a struct's are (spec §7.5).
    fn union_method_decls(&mut self, u: &UnionDecl, sym: SymbolId) {
        let keys = self.table.methods_sig(sym).map(|s| s.method_keys.clone()).unwrap_or_default();
        let fns = u.methods.iter().filter_map(|m| match &m.kind {
            MemberKind::Fn(f) => Some(f),
            _ => None,
        });
        for (f, key) in fns.zip(keys) {
            // One with parameters of its own is a free function per instance (§8.4).
            if !f.generics.is_empty() {
                continue;
            }
            let owner = BodyOwner::Method { owner: sym, name: key };
            self.qualify_all = true;
            let params = self.decl_params(&owner);
            let ret = self.body_ret_ty(&owner);
            self.qualify_all = false;
            let (stat, cst) = match f.self_param {
                None => ("static ", ""),
                Some(s) if s.is_mut => ("", ""),
                Some(_) => ("", " const"),
            };
            let _ =
                writeln!(self.header, "    {stat}{ret} {}({params}){cst};", sanitize(&f.name.name));
        }
    }

    /// The definitions of a union's methods (spec §7.5).
    fn union_bodies(&mut self, u: &UnionDecl, sym: SymbolId, args: &[Ty]) {
        let name =
            if args.is_empty() { sanitize(&u.name.name) } else { self.instance_name(sym, args) };
        let inline = self.def_prefix;
        let keys = self.table.methods_sig(sym).map(|s| s.method_keys.clone()).unwrap_or_default();
        let fns = u.methods.iter().filter_map(|m| match &m.kind {
            MemberKind::Fn(f) => Some(f),
            _ => None,
        });
        for (f, key) in fns.zip(keys) {
            if !f.generics.is_empty() {
                continue;
            }
            let method = f.name.name.clone();
            let owner = BodyOwner::Method { owner: sym, name: key };
            self.qualify_all = true;
            let params = self.decl_params(&owner);
            let ret = self.body_ret_ty(&owner);
            let cst = match f.self_param {
                Some(s) if !s.is_mut => " const",
                _ => "",
            };
            self.current_fn = format!("{name}::{method}");
            let head = format!("{inline}{ret} {name}::{}({params}){cst} {{", sanitize(&method));
            self.emit_body(&owner, &head);
            self.qualify_all = false;
        }
    }

    fn union_decl(&mut self, u: &UnionDecl, sym: SymbolId, args: &[Ty]) {
        let Some(ItemSig::Union { variants, .. }) = self.table.get(sym) else { return };
        // Each variant's fields as this instance sees them: `value: T` is `value: i32` in
        // `Maybe<i32>`.
        let variants: Vec<dz_check::VariantSig> = variants
            .iter()
            .map(|v| {
                let types = self.table.field_types(sym, args, &v.fields);
                let fields = v
                    .fields
                    .iter()
                    .zip(types)
                    .map(|(f, ty)| dz_check::FieldSig { ty, ..f.clone() })
                    .collect();
                dz_check::VariantSig { fields, ..v.clone() }
            })
            .collect();
        // A union owns its active payload (spec §7.5, 18.52). When every payload is plain
        // data the C++ union needs nothing written; otherwise its special members switch on
        // the tag, so the payload that is there is the one copied, moved and destroyed.
        let trivial = self.table.union_is_trivial(sym, args);

        let name =
            if args.is_empty() { sanitize(&u.name.name) } else { self.instance_name(sym, args) };
        let _ = writeln!(self.header, "struct {name} {{");
        let _ = writeln!(self.header, "    enum class Kind : uint32_t {{");
        for v in &variants {
            let _ = writeln!(self.header, "        {},", sanitize(&v.name));
        }
        self.header.push_str("    };\n\n");

        // A payload's types by their namespaces too: inside the union, `Kind` is the tag
        // above, so a field whose type is the program's own `Kind` would be the tag (T-0138's
        // quests, `Slay { kind: Kind }`), and a variant's struct hides a type of its name.
        self.qualify_all = true;
        for (vi, v) in variants.iter().enumerate().filter(|(_, v)| v.carries.is_none()) {
            let _ = writeln!(self.header, "    struct {}_t {{", sanitize(&v.name));
            for (fi, f) in v.fields.iter().enumerate() {
                let ty = self.cpp_ty(&f.ty);
                let name = sanitize(&f.name);
                // A field's default is its member initialiser, as a struct field's is: what a
                // literal that leaves it out, and the union's own default, build (T-0237).
                let owner = BodyOwner::PayloadDefault { owner: sym, variant: vi, index: fi };
                match self.default_value(&owner) {
                    Some(d) => {
                        let _ = writeln!(self.header, "        {ty} {name} = {d};");
                    }
                    None => {
                        let _ = writeln!(self.header, "        {ty} {name}{{}};");
                    }
                }
            }
            self.header.push_str("    };\n");
        }
        self.qualify_all = false;

        let first = variants.first().map(|v| sanitize(&v.name)).unwrap_or_default();
        let _ = writeln!(self.header, "\n    Kind kind{{Kind::{first}}};");
        self.header.push_str("    union {\n");
        for v in &variants {
            let n = sanitize(&v.name);
            // A carried struct by its *fully* qualified name, even from its own module: the
            // member has the struct's own name, and g++ 14 rejects a class member whose
            // declaration changes what an unqualified name used inside it meant
            // (`-Wchanges-meaning`, an error by default). g++ 13 and clang accept it.
            let ty = match v.carries {
                Some(c) => match self.res.cpp_path(c) {
                    Some(cpp) => cpp.to_owned(),
                    None => format!(
                        "{}::{}",
                        qualified_namespace(&self.ws.module(self.res.symbol(c).module).name),
                        sanitize(&self.res.symbol(c).name)
                    ),
                },
                None => format!("{n}_t"),
            };
            let _ = writeln!(self.header, "        {ty} {n};");
        }
        self.header.push_str("    };\n\n");
        // The first variant, at its defaults, is what `let s: Shape` holds (spec §6.2).
        let _ = writeln!(self.header, "    {name}() : {first}() {{}}");
        // A default that runs code cannot be built for a moved-from union, since a move runs
        // none of the program's code (spec §6.4, D-0116): it keeps its variant, emptied.
        let default_seen = self.zero_value_is_seen(&Ty::Named { sym, args: args.to_vec() });
        if default_seen {
            let mut empty = String::from("    void empty_fields__() {\n        switch (kind) {\n");
            for (vi, v) in variants.iter().enumerate() {
                let n = sanitize(&v.name);
                let mut stmts = String::new();
                if v.carries.is_some() {
                    let _ = write!(stmts, "::dz::rt::leave_empty({n}); ");
                }
                for (fi, f) in v.fields.iter().enumerate().filter(|_| v.carries.is_none()) {
                    if !self.table.copyable(&f.ty) && !matches!(f.ty, Ty::OwnPtr { .. }) {
                        continue;
                    }
                    let field = sanitize(&f.name);
                    if self.payload_default_is_seen(sym, vi, fi, &f.ty) {
                        let _ = write!(stmts, "::dz::rt::leave_empty({n}.{field}); ");
                    } else {
                        let owner =
                            BodyOwner::PayloadDefault { owner: sym, variant: vi, index: fi };
                        let d = self.default_value(&owner).unwrap_or_else(|| "{}".to_owned());
                        let _ = write!(stmts, "{n}.{field} = {d}; ");
                    }
                }
                let _ = writeln!(empty, "            case Kind::{n}: {stmts}break;");
            }
            empty.push_str("        }\n    }\n");
            self.header.push_str(&empty);
        }
        self.union_method_decls(u, sym);
        let _ = writeln!(self.header, "{}", build_ctor(&name));
        if trivial {
            // The tag alone, for a literal to build a payload whose defaults run code.
            if self.union_builds_in_place(sym, args) {
                let _ = writeln!(
                    self.header,
                    "    {name}(::dz::rt::no_payload, Kind k) : kind(k) {{}}"
                );
            }
            self.header.push_str("};\n\n");
            self.assert_trivially_copyable(&name, sym, args);
            return;
        }

        let copyable = self.table.copyable(&Ty::Named { sym, args: args.to_vec() });
        let reset_moved = !default_seen
            && self.drops_silently(&Ty::Named { sym, args: args.to_vec() })
            && variants.first().is_some_and(|v| {
                v.carries.is_none() && v.fields.iter().all(|f| self.table.plain(&f.ty))
            });
        // One variant's tag with its payload not built yet, for a variant literal to build the
        // payload in place (`union_literal`).
        let _ = writeln!(self.header, "    {name}(::dz::rt::no_payload, Kind k) : kind(k) {{}}");
        // Plain data that only takes code to build — a carried struct with a constructor —
        // is still trivially copyable (spec §5.5), and `List` moves it with `memmove`. Its
        // copy, move and destruction are then C++'s own, so that C++ agrees (T-0133).
        let bits = self.table.trivially_copyable(&Ty::Named { sym, args: args.to_vec() });
        let names: Vec<String> = variants.iter().map(|v| sanitize(&v.name)).collect();
        let each = |body: &dyn Fn(&str) -> String| -> String {
            let mut s = String::from("        switch (kind) {\n");
            for n in &names {
                let _ = writeln!(s, "            case Kind::{n}: {} break;", body(n));
            }
            s.push_str("        }\n");
            s
        };
        let h = &mut self.header;
        if bits {
            for member in [
                format!("~{name}()"),
                format!("{name}(const {name}&)"),
                format!("{name}& operator=(const {name}&)"),
                format!("{name}({name}&&)"),
                format!("{name}& operator=({name}&&)"),
            ] {
                let _ = writeln!(h, "    {member} = default;");
            }
        } else {
            // Destroying runs the active payload's destructor, and only that one.
            let _ = writeln!(h, "    ~{name}() {{ drop_active(); }}");
            if copyable {
                let _ =
                    writeln!(h, "    {name}(const {name}& o) : kind(o.kind) {{ copy_from(o); }}");
                let _ = writeln!(
                    h,
                    "    {name}& operator=(const {name}& o) {{ if (this != &o) {{ drop_active(); \
                     kind = o.kind; copy_from(o); }} return *this; }}"
                );
            } else {
                let _ = writeln!(h, "    {name}(const {name}&) = delete;");
                let _ = writeln!(h, "    {name}& operator=(const {name}&) = delete;");
            }
            // A move takes the active payload. A source a program can still read, a field or
            // an element, is moved with `take`, which resets it as §6.4 says; a local is never
            // read after its move, and a temporary never at all, so only its drop is left to
            // run. Resetting it by dropping its payload and building the first variant's cost
            // a switch, a drop and a construct on every move (T-0097); see `move_from`.
            let _ = writeln!(h, "    {name}({name}&& o) : kind(o.kind) {{ move_from(o); }}");
            let _ = writeln!(
                h,
                "    {name}& operator=({name}&& o) {{ if (this != &o) {{ drop_active(); \
                 kind = o.kind; move_from(o); }} return *this; }}"
            );
        }
        // Switching variant drops the old payload before the new one is built (18.52).
        h.push_str("    void become(Kind k) {\n        drop_active();\n        kind = k;\n");
        let construct = each(&|n| format!("::dz::rt::construct({n});"));
        h.push_str(&construct);
        h.push_str("    }\n");
        let drop_body = each(&|n| format!("::dz::rt::destroy({n});"));
        let _ = write!(h, "    void drop_active() {{\n{drop_body}    }}\n");
        if copyable {
            let copy_body = each(&|n| format!("::dz::rt::construct({n}, o.{n});"));
            let _ = write!(h, "    void copy_from(const {name}& o) {{\n{copy_body}    }}\n");
        }
        let move_body = each(&|n| format!("::dz::rt::construct({n}, ::dz::rt::mv(o.{n}));"));
        // The source is left holding the first variant, built over the payload just moved
        // out of without dropping it: a moved-from payload's drop does nothing (§6.4), so its
        // storage can be reused, and the source's own drop is then the first variant's, which
        // is plain data and has none. Left as it was, a moved-from `Expr::Binary` dropped its
        // two empty boxes, a call each that no compiler inlines (T-0231). Only where no `drop`
        // of the program's own could see one skipped (`drops_silently`).
        let reset = if reset_moved {
            format!("        o.kind = Kind::{first};\n        ::dz::rt::construct(o.{first});\n")
        } else {
            String::new()
        };
        let _ = write!(h, "    void move_from({name}& o) {{\n{move_body}{reset}    }}\n");
        h.push_str("};\n\n");
        self.assert_trivially_copyable(&name, sym, args);
    }

    // --- function shells ---------------------------------------------------

    /// A free function's declaration, `size_t peek();`, or `None` for one with no body.
    fn free_fn_prototype(&mut self, sym: SymbolId, name: &str) -> Option<String> {
        let owner = BodyOwner::Fn(sym);
        self.find_body(&owner)?;
        let ret = self.body_ret_ty(&owner);
        let decl = self.decl_params(&owner);
        let cpp = sanitize(name);
        let inline = if self.is_inline(&owner) { self.inline_keyword(&owner) } else { "" };
        let noreturn = self.noreturn_attr(&owner);
        Some(format!("{noreturn}{inline}{ret} {cpp}({decl});"))
    }

    /// `[[noreturn]] ` for a function whose body can never return ([`never_returns`]):
    /// `List`'s `list_index_out_of_bounds`, which every checked index calls on failure.
    /// Without it the C++ compiler must assume the call returns, having changed any memory,
    /// so after each check it reloads the list and cannot merge one check into the next:
    /// g++ ran `ecs` 18% slower for it (T-0240). clang++ works it out itself under LTO.
    fn noreturn_attr(&self, owner: &BodyOwner) -> &'static str {
        if self.find_body(owner).is_some_and(never_returns) {
            "[[noreturn]] "
        } else {
            ""
        }
    }

    /// Declare, before any struct is defined, the module's free functions a field default
    /// calls: a default is written in the class, so C++ must see the function before it,
    /// where Dazzle has no declaration order (spec §3, §6.2, T-0167). A declaration needs no
    /// type complete, and every one is declared by now. `free_fn` declares each again later,
    /// which C++ allows.
    fn field_default_prototypes(&mut self, own_types: &[(FileId, &Item, SymbolId)]) {
        let mut called: Vec<SymbolId> = Vec::new();
        for &(_, item, sym) in own_types {
            // A struct's field defaults, and a union's payload defaults (T-0237).
            let owners: Vec<BodyOwner> = match (&item.kind, self.table.get(sym)) {
                (ItemKind::Struct(_), _) => match self.table.struct_sig(sym) {
                    Some(sig) => (0..sig.fields.len())
                        .map(|index| BodyOwner::FieldDefault { owner: sym, index })
                        .collect(),
                    None => continue,
                },
                (ItemKind::Union(_), Some(ItemSig::Union { variants, .. })) => variants
                    .iter()
                    .enumerate()
                    .flat_map(|(variant, v)| {
                        (0..v.fields.len()).map(move |index| BodyOwner::PayloadDefault {
                            owner: sym,
                            variant,
                            index,
                        })
                    })
                    .collect(),
                _ => continue,
            };
            for owner in owners {
                let Some(body) = self.find_body(&owner) else {
                    continue;
                };
                for x in &body.exprs {
                    let f = match &x.kind {
                        hir::ExprKind::Call {
                            callee: hir::Callee::Fn { sym, type_args }, ..
                        } if type_args.is_empty() => *sym,
                        hir::ExprKind::FnItem { sym, type_args } if type_args.is_empty() => *sym,
                        _ => continue,
                    };
                    if self.res.symbol(f).module == self.module && !called.contains(&f) {
                        called.push(f);
                    }
                }
            }
        }
        let mut any = false;
        for f in called {
            let name = self.res.symbol(f).name.clone();
            if let Some(line) = self.free_fn_prototype(f, &name) {
                let _ = writeln!(self.header, "{line}");
                any = true;
            }
        }
        if any {
            self.header.push('\n');
        }
    }

    fn free_fn(&mut self, sym: SymbolId, name: &str) {
        let owner = BodyOwner::Fn(sym);
        let Some(proto) = self.free_fn_prototype(sym, name) else { return };
        // `[[maybe_unused]]`: a private function nothing calls is a Dazzle warning already,
        // and must not be a second one from the C++ compiler (invariant 7).
        let local = self.file_local.contains(&sym);
        if local {
            // Attributes before `static`: after it, C++ reads one as the type's.
            let (attrs, rest) = match proto.strip_prefix("[[noreturn]] ") {
                Some(rest) => ("[[maybe_unused]] [[noreturn]]", rest),
                None => ("[[maybe_unused]]", proto.as_str()),
            };
            let _ = writeln!(self.local_protos, "{attrs} static {rest}");
        } else {
            let _ = writeln!(self.header, "{proto}");
        }
        let ret = self.body_ret_ty(&owner);
        // `current_fn` feeds `#function`, which names the Dazzle function, not the C++ one.
        let cpp = sanitize(name);

        let params = self.decl_params(&owner);
        self.current_fn = name.to_owned();
        let stat = if local { "static " } else { "" };
        let noreturn = self.noreturn_attr(&owner);
        let head = format!("{noreturn}{stat}{ret} {cpp}({params}) {{");
        self.emit_body(&owner, &head);
    }

    /// The module's free functions that only its own `.cpp` can call, and so can have
    /// internal linkage (T-0221). That is what lets the C++ compiler inline one with a single
    /// caller, as it does a C++ function in an anonymous namespace: clang++ left `raytrace`'s
    /// `intersect` out of line while it had external linkage, for 9% of the program's run
    /// time, and link-time optimisation did not make up for it.
    ///
    /// A function qualifies when it is not `pub`, not generic, not `extern`, not `#[inline]`,
    /// carries no attribute (`#[test]` and `#[bench]` are called from a generated entry
    /// point), is not `main`, and every body that names it is one emitted into this `.cpp`:
    /// a non-generic function or method of a non-generic type, not `#[inline]`, with no
    /// default arguments, since those are written out at each call site (spec §7.2). A
    /// generic's body is instantiated where it is used, a field default and an `#[inline]`
    /// body are in the header, and a constant's or a static's value is left out to be safe.
    ///
    /// It is decided from the module's own code alone: an incremental build emits only the
    /// modules an edit can reach (T-0197), so nothing in another module may change it. Hence
    /// a module that declares a macro is left as it was, since an expansion in another
    /// module might name one of its functions, and `std` too, whose C++ every program shares
    /// (T-0182).
    fn file_local_fns(&self, files: &[ParsedFile]) -> HashSet<SymbolId> {
        let mut local = HashSet::new();
        let items = || files.iter().flat_map(|pf| &pf.ast.items);
        if self.module == self.res.prelude || items().any(|i| matches!(i.kind, ItemKind::Macro(_)))
        {
            return local;
        }
        for item in items() {
            let ItemKind::Fn(f) = &item.kind else { continue };
            if !f.generics.is_empty()
                || f.is_extern
                || !item.attrs.is_empty()
                || f.name.name == "main"
            {
                continue;
            }
            let Some(sym) = self.symbol_of(item) else { continue };
            let Some(ItemSig::Fn(sig)) = self.table.get(sym) else { continue };
            if sig.vis != dz_ast::Vis::Public && !self.is_inline(&BodyOwner::Fn(sym)) {
                local.insert(sym);
            }
        }
        let mut escapes = HashSet::new();
        for (_, b) in self.hir.bodies() {
            if dz_mono::owner_module(self.res, self.table, &b.owner) != self.module
                || self.stays_in_cpp(b)
            {
                continue;
            }
            for x in &b.exprs {
                match &x.kind {
                    hir::ExprKind::Call { callee: hir::Callee::Fn { sym, .. }, .. }
                    | hir::ExprKind::FnItem { sym, .. } => {
                        escapes.insert(*sym);
                    }
                    _ => {}
                }
            }
        }
        local.retain(|f| !escapes.contains(f));
        local
    }

    /// Is `b` emitted into this module's `.cpp` and nowhere else? See
    /// [`Emitter::file_local_fns`].
    fn stays_in_cpp(&self, b: &hir::Body) -> bool {
        if b.param_defaults.iter().any(Option::is_some) || self.is_inline(&b.owner) {
            return false;
        }
        match &b.owner {
            BodyOwner::Fn(sym) => !self.table.is_generic(*sym),
            BodyOwner::Method { owner, name } => {
                !self.table.is_generic(*owner)
                    && self
                        .table
                        .methods_sig(*owner)
                        .and_then(|s| s.methods.get(name))
                        .is_some_and(|m| !m.is_generic())
            }
            BodyOwner::Ctor { owner, .. } | BodyOwner::Copy(owner) | BodyOwner::Drop(owner) => {
                !self.table.is_generic(*owner)
            }
            _ => false,
        }
    }

    /// An `extern fn` of `std`: a forwarding shell to `::dz::rt::native::<name>` in the
    /// runtime, which the C++ compiler inlines away (spec §7.2, §16.4). The shell keeps a
    /// call to it an ordinary call as far as the rest of codegen is concerned. It is defined
    /// `inline` in `std`'s header, which includes the runtime's, so it inlines without
    /// link-time optimisation too: `Rc`'s counts are inline native functions, a plain `+= 1`
    /// in a program that runs nothing at the same time (spec §22.4).
    fn extern_fn(&mut self, sym: SymbolId, name: &str) {
        let owner = BodyOwner::Fn(sym);
        let Some(body) = self.find_body(&owner) else { return };
        let ret = self.body_ret_ty(&owner);
        let cpp = sanitize(name);
        let names = param_names(body);
        let mut params = Vec::new();
        let mut args = Vec::new();
        for p in &body.params {
            let local = body.local(*p);
            let ty = self.cpp_ty(&local.ty);
            params.push(format!("{ty} {}", names[p.index()]));
            args.push(names[p.index()].clone());
        }
        let ret_kw = if matches!(body.ret, Ty::Void) { "" } else { "return " };
        let _ = writeln!(
            self.header,
            "inline {ret} {cpp}({}) {{\n    {ret_kw}::dz::rt::native::{name}({});\n}}\n",
            params.join(", "),
            args.join(", ")
        );
    }

    /// The C++ return type of a body. A `!->` signature returns `dz::Res<T>`, since the
    /// success type alone cannot carry the failure (spec §9.3).
    fn body_ret_ty(&mut self, owner: &BodyOwner) -> String {
        let Some(body) = self.find_body(owner) else { return "void".to_owned() };
        let ret = self.cpp_ty(&body.ret);
        if body.fallible {
            format!("::dz::rt::Res<{ret}>")
        } else {
            ret
        }
    }

    /// Parameters as C++ writes them. Never with a default: every call writes out each
    /// argument it leaves out (see [`Emitter::callee_defaults`]).
    fn decl_params(&mut self, owner: &BodyOwner) -> String {
        let Some(body) = self.find_body(owner) else { return String::new() };
        let names = param_names(body);
        let uses = hir::local_uses(body);
        let has_self = body.params.first().is_some_and(|p| body.local(*p).name == "self");
        let start = usize::from(has_self);

        let consumed = consumed_params(body, self.table);
        let mut parts: Vec<String> = Vec::new();
        for p in body.params.iter().skip(start) {
            let local = body.local(*p);
            // A pack parameter is one C++ parameter per element; the body builds the tuple
            // from them (`take_ownership_of_params`, spec §8.7).
            if body.pack_param == Some(*p) {
                if let Ty::Tuple(elems) = &local.ty {
                    for (i, t) in elems.iter().enumerate() {
                        let ty = self.cpp_ty(t);
                        parts.push(format!("{ty} {}__{i}", names[p.index()]));
                    }
                }
                continue;
            }
            let ty = self.cpp_ty(&local.ty);
            let unused = if uses[p.index()].read { "" } else { "[[maybe_unused]] " };
            let by = if consumed.contains(p) { "&&" } else { "" };
            parts.push(format!(
                "{unused}{ty}{by} {}",
                incoming_name(&names[p.index()], self.table, &local.ty)
            ));
        }
        // Where the result is built, chosen by each caller (spec §14.6, T-0117 stage 2).
        // Unused where nothing the body returns is built by it.
        if self.placements.is_some_and(|p| p.takes_result(owner)) {
            let ty = self.allocator_ty();
            parts.push(format!("[[maybe_unused]] {ty} {RESULT_PLACEMENT}"));
        }
        parts.join(", ")
    }

    /// A constructor that takes a placement for the value it makes (T-0117 stage 2, round
    /// 3) also gets one that does not, building on the heap, for every C++ construction
    /// that passes none: `let v: T`'s default constructor, a derived type's base
    /// initialiser. Its declaration's parameters, and its definition, which delegates.
    fn heap_ctor(&mut self, owner: &BodyOwner, name: &str) -> Option<(String, String)> {
        if !self.placements.is_some_and(|p| p.takes_result(owner)) {
            return None;
        }
        let body = self.find_body(owner)?;
        let has_self = body.params.first().is_some_and(|p| body.local(*p).name == "self");
        let consumed = consumed_params(body, self.table);
        let mut list = Vec::new();
        let mut args = Vec::new();
        for (i, p) in body.params.iter().skip(usize::from(has_self)).enumerate() {
            let t = self.cpp_ty(&body.local(*p).ty);
            args.push(forward(&t, i));
            let by = if consumed.contains(p) { "&&" } else { "" };
            list.push(format!("{t}{by} a{i}"));
        }
        args.push(self.heap_placement());
        let list = list.join(", ");
        Some((list.clone(), format!("{name}({list}) : {name}({}) {{}}", args.join(", "))))
    }

    /// Whether a function returning `ret` takes a result placement, by its type alone: a
    /// function type, a trait object's method. The same rule as `result_functions`.
    fn passes_result(&self, ret: &Ty) -> bool {
        self.placements.is_some() && dz_flow::placement::keeps_allocator(self.table, self.res, ret)
    }

    /// Whether a call passes a result placement: what it calls takes one.
    fn call_takes_result(&self, callee: &hir::Callee) -> bool {
        let Some(p) = self.placements else { return false };
        match callee {
            hir::Callee::Value(v) => match self.cur().ty(*v).peeled() {
                Ty::Fn { ret, .. } => self.passes_result(ret),
                _ => false,
            },
            _ => dz_flow::placement::callee_owner(self.res, callee)
                .is_some_and(|(_, owner)| p.takes_result(&owner)),
        }
    }

    /// A function named as a value, `e`, whose type passes a result placement while the
    /// function takes none — a generic `fn id<T>(x: T) -> T` as a `fn(String) -> String`, a
    /// function with an allocator of its own — becomes a function that takes one and builds
    /// on the heap, as the function always did: `+[](P0 a0, Allocator__dyn) -> R { … }`.
    fn result_adapter(&mut self, e: ExprId, sym: SymbolId, name: &str) -> Option<String> {
        let Ty::Fn { params, ret, .. } = self.cur().ty(e).peeled().clone() else { return None };
        let takes = self.placements.is_some_and(|p| p.takes_result(&BodyOwner::Fn(sym)));
        if takes || !self.passes_result(&ret) {
            return None;
        }
        let ret = self.cpp_ty(&ret);
        let mut list = Vec::new();
        let mut args = Vec::new();
        for (i, p) in params.iter().enumerate() {
            let t = self.cpp_ty(p);
            args.push(forward(&t, i));
            list.push(format!("{t} a{i}"));
        }
        list.push(self.allocator_ty());
        Some(format!("+[]({}) -> {ret} {{ return {name}({}); }}", list.join(", "), args.join(", ")))
    }

    /// A method named as a value, `e` (spec §8.1, T-0261): a function taking the receiver
    /// first, as a captureless lambda a C++ function pointer converts from, `+[](Counter& a0,
    /// int32_t a1) -> void { return ::dz::rt::obj(a0).add(a1); }`. A generic method's instance
    /// is a free function taking the receiver first already (spec §8.4). A method that takes
    /// a result placement is given the one the function type passes, or the heap, as
    /// [`Self::result_adapter`] does for a function.
    fn method_value(
        &mut self,
        e: ExprId,
        owner: SymbolId,
        owner_args: &[Ty],
        name: &str,
        method_args: &[Ty],
    ) -> String {
        let Ty::Fn { params, ret, .. } = self.cur().ty(e).peeled().clone() else {
            return "nullptr".to_owned();
        };
        let takes_self = self
            .table
            .methods_sig(owner)
            .and_then(|s| s.methods.get(name))
            .is_some_and(|m| m.takes_self.is_some());
        let ret_t = self.cpp_ty(&ret);
        let mut list = Vec::new();
        let mut args = Vec::new();
        for (i, p) in params.iter().enumerate() {
            let t = self.cpp_ty(p);
            args.push(forward(&t, i));
            list.push(format!("{t} a{i}"));
        }
        let passes = self.passes_result(&ret);
        if passes {
            list.push(format!("{} a_result", self.allocator_ty()));
        }
        let method = BodyOwner::Method { owner, name: name.to_owned() };
        let takes = self.placements.is_some_and(|p| p.takes_result(&method));
        let (recv, mut rest) = match (takes_self, args.split_first()) {
            (true, Some((r, rest))) => (Some(format!("::dz::rt::obj({r})")), rest.to_vec()),
            _ => (None, args),
        };
        if takes {
            rest.push(if passes { "a_result".to_owned() } else { self.heap_placement() });
        }
        let call = if !method_args.is_empty() {
            let f = self.qualify_method_instance(owner, owner_args, name, method_args);
            let all: Vec<String> = recv.into_iter().chain(rest).collect();
            format!("{f}({})", all.join(", "))
        } else if let Some(r) = recv {
            format!("{r}.{}({})", sanitize(name), rest.join(", "))
        } else {
            let ty = if owner_args.is_empty() {
                self.qualify(owner)
            } else {
                self.qualify_instance(owner, owner_args)
            };
            format!("{ty}::{}({})", sanitize(name), rest.join(", "))
        };
        format!("+[]({}) -> {ret_t} {{ return {call}; }}", list.join(", "))
    }

    /// `^mut Allocator` in C++: the trait object handle every placement is passed as.
    fn allocator_ty(&mut self) -> String {
        match self.res.lookup(self.res.prelude, "Allocator") {
            Some(sym) => self.ptr_ty(true, &Ty::Named { sym, args: Vec::new() }),
            None => "void*".to_owned(),
        }
    }

    /// The heap, as an allocator argument: `Allocators::Global`.
    fn heap_placement(&self) -> String {
        match self.res.lookup(self.res.prelude, "Allocators") {
            Some(sym) => format!("{}::Global()", self.qualify(sym)),
            None => "nullptr".to_owned(),
        }
    }

    /// What a placed call passes as its allocator: its region, the body's own result
    /// placement, or the allocator a container the body was lent keeps, reached through
    /// its fields (D-0097): `::dz::rt::obj(::dz::rt::obj(events).m_list).m_allocator`.
    fn placement_arg(&mut self, placed: Placed) -> String {
        match placed {
            Placed::Region(block) => format!("::dz::rt::addr({})", region_name(block)),
            Placed::Result => RESULT_PLACEMENT.to_owned(),
            Placed::Home(container) => {
                let ty = self.cur().ty(container).clone();
                let Some(path) = dz_flow::placement::home_path(self.table, &ty) else {
                    return self.heap_placement();
                };
                let mut out = self.expr(container);
                for field in path {
                    out = format!("::dz::rt::obj({out}).{field}");
                }
                out
            }
            // The arena `owner` keeps for the field, made the first time from the allocator
            // the field's own list keeps: where the owner lives (T-0120).
            Placed::Arena { owner, field } => {
                let Ty::Named { sym, .. } = self.cur().ty(owner).peeled_refs().clone() else {
                    return self.heap_placement();
                };
                let Some((fname, _)) = self.field_list(sym).get(field).cloned() else {
                    return self.heap_placement();
                };
                let o = self.expr(owner);
                format!(
                    "::dz::rt::obj({o}).{}.get(::dz::rt::obj(::dz::rt::obj({o}).{fname}).m_allocator)",
                    arena_slot_name(&fname)
                )
            }
        }
    }

    /// When `recv`, the receiver of a `clear`, is a field of `self` that its struct keeps
    /// an owner arena for (T-0120): that arena's slot, as C++, to reset.
    fn arena_cleared(&mut self, recv: ExprId) -> Option<String> {
        let placements = self.placements?;
        let body = self.cur();
        let field = placements.arenas().field_of_self(body, recv)?;
        let hir::ExprKind::Field { base, .. } = body.expr(recv).kind else { return None };
        let base = self.expr(base);
        Some(format!("::dz::rt::obj({base}).{}", arena_slot_name(&sanitize(&field.name))))
    }

    /// The fields of `sym` its owner keeps an arena for (T-0120), by index.
    fn arena_fields(&self, sym: SymbolId) -> Vec<usize> {
        self.placements
            .map(|p| p.arenas().of(sym).iter().map(|f| f.index).collect())
            .unwrap_or_default()
    }

    /// A default argument, written at a call. `span` is the call's: a `#location` default,
    /// or `#line` and the rest, is the *caller's* position (spec §12.7), and only the call
    /// knows it — column and Dazzle function name included, which C++'s builtins never gave.
    fn render_default(&mut self, body: &'a hir::Body, default: ExprId, span: Span) -> String {
        if let hir::ExprKind::Intrinsic { name, args } = &body.expr(default).kind {
            if args.is_empty() {
                return self.intrinsic(name, span, None);
            }
        }
        let (pre, value) = self.in_body(body, |e| e.expr(default));
        if pre.trim().is_empty() {
            value
        } else {
            Self::immediately_invoked(&pre, &value)
        }
    }

    /// The callee's own default for its parameter `index`, where a later parameter was
    /// passed by name and this one was left out (spec §7.2).
    fn default_arg(&mut self, index: usize, span: Span) -> String {
        let found = self.callees.last().and_then(|d| d.get(index).copied().flatten());
        if let Some((body, default)) = found {
            return self.render_default(body, default, span);
        }
        self.diags.push(
            Diagnostic::error(codes::INTERNAL_ERROR, "the compiler lost a default argument")
                .at(self.file, span, "no C++ can be generated for this call")
                .with_help("this is a bug in the Dazzle compiler, not in your code"),
        );
        "{}".to_owned()
    }

    /// The default of each parameter a call's callee declares, after the receiver: what the
    /// call writes for an argument it leaves out. Empty for a function value, which has no
    /// defaults, and for an imported function, whose defaults its own header supplies.
    ///
    /// Taken from the instance being called where there is one, so a default that mentions
    /// a type parameter is written at its argument, and from the declaration otherwise.
    fn callee_defaults(
        &self,
        callee: &hir::Callee,
        args: &[ExprId],
        node_ty: &Ty,
    ) -> Vec<Option<ParamDefault<'a>>> {
        let hir = self.hir;
        let of = |body: Option<&'a hir::Body>| -> Vec<Option<ParamDefault<'a>>> {
            body.map(|b| b.param_defaults.iter().map(|d| d.map(|d| (b, d))).collect())
                .unwrap_or_default()
        };
        match callee {
            hir::Callee::Value(_) => Vec::new(),
            hir::Callee::Fn { sym, type_args } => {
                let owner = BodyOwner::Fn(*sym);
                of(self.instance_body(*sym, type_args, &owner).or_else(|| hir.find(&owner)))
            }
            hir::Callee::Ctor { owner, index } => {
                let type_args = match node_ty {
                    Ty::Named { args, .. } => args.as_slice(),
                    _ => &[],
                };
                let o = BodyOwner::Ctor { owner: *owner, index: *index };
                of(self.instance_body(*owner, type_args, &o).or_else(|| hir.find(&o)))
            }
            hir::Callee::Assoc { owner, type_args, name, method_args } => {
                of(self.method_body(*owner, type_args, name, method_args))
            }
            hir::Callee::BaseMethod { owner, name, .. } => {
                of(hir.find(&BodyOwner::Method { owner: *owner, name: name.clone() }))
            }
            hir::Callee::Method { recv, owner, name, method_args } => {
                let recv_ty = self.cur().ty(*recv).peeled().clone();
                if self.res.symbol(*owner).kind != dz_resolve::SymbolKind::Trait {
                    let owner_args = match &recv_ty {
                        Ty::Named { sym, args } if sym == owner => args.clone(),
                        _ => Vec::new(),
                    };
                    return of(self.method_body(*owner, &owner_args, name, method_args));
                }
                self.trait_call_defaults(*owner, &recv_ty, name, args, node_ty)
            }
            hir::Callee::TraitFn { trait_sym, self_ty, name, .. } => {
                self.trait_call_defaults(*trait_sym, self_ty, name, args, node_ty)
            }
        }
    }

    /// A trait's defaults are the trait's (§7.6); an implementation that writes its own for
    /// a parameter has those instead. For a trait method on `ty`, or a trait's function with
    /// no receiver on it.
    fn trait_call_defaults(
        &self,
        owner: SymbolId,
        recv_ty: &Ty,
        name: &str,
        args: &[ExprId],
        node_ty: &Ty,
    ) -> Vec<Option<ParamDefault<'a>>> {
        let hir = self.hir;
        let of = |body: Option<&'a hir::Body>| -> Vec<Option<ParamDefault<'a>>> {
            body.map(|b| b.param_defaults.iter().map(|d| d.map(|d| (b, d))).collect())
                .unwrap_or_default()
        };
        let name = name.to_owned();
        let mut defaults = of(hir
            .find(&BodyOwner::TraitDefaults { owner, name: name.clone() })
            .or_else(|| hir.find(&BodyOwner::Method { owner, name: name.clone() })));
        let arg = args.first().map(|a| self.cur().ty(*a).clone());
        if let Some((idx, map)) =
            self.table.resolve_impl(owner, recv_ty, &name, arg.as_ref(), Some(node_ty))
        {
            let o = BodyOwner::ImplMethod { imp: idx as u32, name: name.clone() };
            let imp = &self.table.impls()[idx];
            let imp_args: Vec<Ty> = imp
                .generics
                .iter()
                .map(|g| map.get(&g.param.id).cloned().unwrap_or(Ty::Error))
                .collect();
            let body = self
                .mono
                .impl_instance(idx, &imp_args)
                .and_then(|i| i.find(&o))
                .or_else(|| hir.find(&o));
            for (i, own) in of(body).into_iter().enumerate() {
                match defaults.get_mut(i) {
                    Some(slot) if own.is_some() => *slot = own,
                    None => defaults.push(own),
                    _ => {}
                }
            }
        }
        defaults
    }

    /// Which of a call's arguments is its callee's pack parameter, if it has one (spec §8.7),
    /// counted as the call's arguments are, after the receiver.
    fn pack_arg(&self, callee: &hir::Callee, node_ty: &Ty) -> Option<usize> {
        let hir = self.hir;
        let body = match callee {
            hir::Callee::Value(_) => None,
            hir::Callee::Fn { sym, type_args } => {
                let owner = BodyOwner::Fn(*sym);
                self.instance_body(*sym, type_args, &owner).or_else(|| hir.find(&owner))
            }
            hir::Callee::Ctor { owner, index } => {
                let type_args = match node_ty {
                    Ty::Named { args, .. } => args.as_slice(),
                    _ => &[],
                };
                let o = BodyOwner::Ctor { owner: *owner, index: *index };
                self.instance_body(*owner, type_args, &o).or_else(|| hir.find(&o))
            }
            hir::Callee::Assoc { owner, type_args, name, method_args } => {
                self.method_body(*owner, type_args, name, method_args)
            }
            hir::Callee::BaseMethod { owner, name, .. } => {
                hir.find(&BodyOwner::Method { owner: *owner, name: name.clone() })
            }
            hir::Callee::Method { recv, owner, name, method_args } => {
                let owner_args = match self.cur().ty(*recv).peeled() {
                    Ty::Named { sym, args } if sym == owner => args.clone(),
                    _ => Vec::new(),
                };
                self.method_body(*owner, &owner_args, name, method_args)
            }
            hir::Callee::TraitFn { trait_sym, name, method_args, .. } => {
                self.method_body(*trait_sym, &[], name, method_args)
            }
        }?;
        let pack = body.pack_param?;
        body.params.iter().filter(|p| body.local(**p).name != "self").position(|p| *p == pack)
    }

    /// A type's method or associated function, from the instance a call reaches: the type's
    /// instance for its arguments, or the method's own for its type parameters (spec §8.4).
    fn method_body(
        &self,
        owner: SymbolId,
        owner_args: &[Ty],
        name: &str,
        method_args: &[Ty],
    ) -> Option<&'a hir::Body> {
        let o = BodyOwner::Method { owner, name: name.to_owned() };
        if !method_args.is_empty() {
            if let Some(inst) = self.mono.method_instance(owner, owner_args, name, method_args) {
                return Some(&inst.body);
            }
        }
        self.instance_body(owner, owner_args, &o).or_else(|| self.hir.find(&o))
    }

    /// `owner`'s body in the instance of `sym` at `args` — a generic function's, or a member
    /// of a generic type's — wherever a module asked for it. `None` when `sym` is not
    /// generic, or no module did.
    fn instance_body(
        &self,
        sym: SymbolId,
        args: &[Ty],
        owner: &BodyOwner,
    ) -> Option<&'a hir::Body> {
        if args.is_empty() {
            return None;
        }
        self.mono.instance(sym, args).and_then(|i| i.find(owner))
    }

    /// Emit `head`, then the body's statements, then the closing brace.
    /// A constructor's `: UiElement(w)`, rendered as C++'s member-initialiser list.
    ///
    /// The base call lives in the constructor's own body arena but outside its root block
    /// (spec §7.3, 18.32), so it is rendered here rather than reached by `block_into`.
    /// An argument built by statements — `: Base(x or 0)` — has nowhere before the
    /// member-initialiser list to put them, so that argument alone becomes a lambda called in
    /// place. It captures by reference, since the constructor's parameters are what it reads;
    /// the checker has refused a `return`, the one statement a lambda would change the
    /// meaning of.
    fn base_init(&mut self, owner: &BodyOwner) -> String {
        let Some(body) = self.find_body(owner) else { return String::new() };
        let Some(init) = body.base_init else { return String::new() };
        let (pre, text) = self.in_body(body, |e| e.expr(init));
        if pre.trim().is_empty() {
            return format!(" : {text}");
        }
        let hir::ExprKind::Call { callee: hir::Callee::Ctor { owner: base, .. }, args } =
            &body.expr(init).kind
        else {
            return format!(" : {text}");
        };
        let target = self.qualify(*base);
        let mut rendered = Vec::new();
        for a in args {
            let moved = !self.table.copyable(body.ty(*a));
            let (pre, v) = self.in_body(body, |e| e.expr(*a));
            let v = if moved { format!("::dz::rt::mv({v})") } else { v };
            if pre.trim().is_empty() {
                rendered.push(v);
            } else {
                let lambda = Self::immediately_invoked(&pre, &v);
                rendered.push(lambda.replacen("[]()", "[&]()", 1));
            }
        }
        format!(" : {target}({})", rendered.join(", "))
    }

    fn emit_body(&mut self, owner: &BodyOwner, head: &str) {
        // A `#[inline]` body goes in the header, so other modules' calls can be inlined
        // (spec §12.8), an instance's too; in an optimised build every call inlines it.
        let keyword = self.inline_keyword(owner);
        if self.is_inline(owner) && !head.starts_with("inline ") {
            let rest = head.strip_prefix(self.def_prefix).unwrap_or(head);
            // An attribute goes before `inline`, as before `static`.
            let head = match rest.strip_prefix("[[noreturn]] ") {
                Some(rest) => format!("[[noreturn]] {keyword}{rest}"),
                None => format!("{keyword}{rest}"),
            };
            let (text, ()) = self.capture(|e| e.emit_body_here(owner, &head));
            self.inline_defs.push_str(&text);
            return;
        }
        if self.inline_only {
            return;
        }
        match head.strip_prefix("inline ") {
            Some(rest) if keyword != "inline " => {
                self.emit_body_here(owner, &format!("{keyword}{rest}"))
            }
            _ => self.emit_body_here(owner, head),
        }
    }

    /// `DZ_INLINE ` for a body written `#[inline]` in an optimised build, which every call
    /// inlines (spec §12.8, r137), unless it can reach itself ([`forced_inline`]); `inline `
    /// otherwise, the C++ compiler's choice. A debug build forces nothing: it inlines
    /// nothing either way, and keeps an instance's body out of the header (T-0214).
    fn inline_keyword(&self, owner: &BodyOwner) -> &'static str {
        let forced = self.inline_instances
            && self
                .find_body(owner)
                .is_some_and(|b| self.forced_inline.contains(&(b.file, b.span)));
        if forced {
            "DZ_INLINE "
        } else {
            "inline "
        }
    }

    /// Whether `owner`'s body goes in the header: its declaration is written `#[inline]`, or
    /// it is a constructor that only stores its parameters (see [`only_stores_params`]). An
    /// instance's never does in a debug build ([`Options::inline_instances`]): its prototype
    /// and its body are both written in the instance, so they agree.
    fn is_inline(&self, owner: &BodyOwner) -> bool {
        let instance = self.instance.is_some()
            || self.impl_instance.is_some()
            || self.method_instance.is_some()
            || self.impl_method_instance.is_some();
        if instance && !self.inline_instances {
            return false;
        }
        self.find_body(owner)
            .is_some_and(|b| self.inline_fns.contains(&(b.file, b.span)) || only_stores_params(b))
    }

    fn emit_body_here(&mut self, owner: &BodyOwner, head: &str) {
        let Some(body) = self.find_body(owner) else { return };
        self.last_line = 0;
        self.line(head);
        self.indent += 1;
        self.take_ownership_of_params(body);
        // The locations the body passes are collected while it is emitted, and declared
        // above it once it is known which it uses (see `source_location`). A nested body
        // keeps its own.
        let outer_sites = self.site_consts.replace(Vec::new());
        // The statements the member-initialiser list already did (`ctor_opening_inits`).
        let lifted = std::mem::take(&mut self.lifted_stmts);
        let (text, ()) = self.in_body(body, |e| {
            e.tie_guards(owner, body);
            e.block_from(body.root, Dest::None, lifted)
        });
        // `dz_flow` proved every Dazzle path returns, but C++ cannot see that through an
        // exhaustive `switch` with no `default` — and a `-Wreturn-type` warning in generated
        // code is a compiler bug, not a user error (invariant 7).
        // And a body that never returns, `[[noreturn]]` (`noreturn_attr`), says so at its end:
        // its last statement may be a formatted panic, a lambda C++ does not know never
        // returns, and clang++ warns that the function might (`-Winvalid-noreturn`).
        let never = never_returns(body);
        let unreachable = (never
            || (!matches!(body.ret, Ty::Void | Ty::Error | Ty::Never) && !ends_in_return(body)))
        .then(|| self.source_location(body.span));
        let sites = std::mem::replace(&mut self.site_consts, outer_sites).unwrap_or_default();
        for (fields, name) in &sites {
            // Unused only where the text that named it was rendered and thrown away.
            self.line(&format!(
                "[[maybe_unused]] static constexpr ::dz::rt::SourceLocation {name}{{{fields}}};"
            ));
        }
        self.write_captured(&text);
        // A `!-> void` still has to say it succeeded, unless it never returns.
        if body.fallible && matches!(body.ret, Ty::Void) && !never {
            self.line("return ::dz::rt::Res<void>::good();");
        } else if let Some(loc) = unreachable {
            self.line(&format!("::dz::rt::unreachable({loc});"));
        }
        self.indent -= 1;
        self.line("}");
        self.out.push('\n');
    }

    /// In a debug build, a guard per tie a function's clause promises not to kill (spec §6.7,
    /// T-0116): for each `&mut` input whose type ties a pointer field (`tie @items = m_data`,
    /// or `own ^mut T in @items`), the field's address is remembered on entry, and on every
    /// way out a different one traps, naming the function and the tie. It is how `std`'s
    /// clauses over `unsafe` code, which the checker trusts, are tested: `push` forgetting
    /// `kills self@items` fails the first test that grows a list. Release builds have none.
    fn tie_guards(&mut self, owner: &BodyOwner, body: &'a hir::Body) {
        if self.ws.module(self.ws.root).build.optimize != dz_project::Optimize::Debug {
            return;
        }
        let (sig, name) = match owner {
            BodyOwner::Method { owner, name } => {
                let Some(sig) = self.table.methods_sig(*owner).and_then(|s| s.methods.get(name))
                else {
                    return;
                };
                (sig.clone(), format!("{}::{name}", self.res.symbol(*owner).name))
            }
            BodyOwner::Fn(sym) => {
                let Some(ItemSig::Fn(sig)) = self.table.get(*sym) else { return };
                (sig.clone(), self.res.symbol(*sym).name.clone())
            }
            _ => return,
        };
        if sig.kills_unknown {
            return;
        }
        // Each `&mut` input: its name in the clause, the C++ that reaches it, and the struct.
        let mut inputs: Vec<(String, String, SymbolId)> = Vec::new();
        for p in &body.params {
            let local = body.local(*p);
            let (writable, pointee) = match &local.ty {
                Ty::Named { .. } if local.name == "self" => {
                    (sig.takes_self == Some(true), local.ty.clone())
                }
                Ty::Ref { mutable, inner } => (*mutable, (**inner).clone()),
                _ => continue,
            };
            let Ty::Named { sym, .. } = pointee else { continue };
            if writable {
                inputs.push((local.name.clone(), self.names[p.index()].clone(), sym));
            }
        }
        let mut n = 0usize;
        for (param, cpp, sym) in inputs {
            let Some(s) = self.table.struct_sig(sym) else { continue };
            let fields: Vec<(String, String)> = s
                .fields
                .iter()
                .filter(|f| matches!(f.ty, Ty::Ptr { .. } | Ty::OwnPtr { .. }))
                .filter_map(|f| f.tie.clone().map(|t| (t, sanitize(&f.name))))
                .collect();
            for (tie, field) in fields {
                let killed = sig.kills.iter().any(|path| {
                    path.root.name == param
                        && match path.steps.first() {
                            None => true,
                            Some(dz_ast::TieStep::Tie(t)) => t.name == tie,
                            Some(dz_ast::TieStep::Field(f)) => sanitize(&f.name) == field,
                            Some(dz_ast::TieStep::Elements(_)) => false,
                            // One type's part, which may be any of them: not checked here.
                            Some(dz_ast::TieStep::Keyed(..)) => true,
                        }
                });
                if killed {
                    continue;
                }
                let label = format!("{param}@{tie}");
                self.line(&format!(
                    "::dz::rt::TieGuard _dz_tie{n}(reinterpret_cast<const void* const*>(&::dz::rt::obj({cpp}).{field}), \"{name}\", \"{label}\");"
                ));
                n += 1;
            }
            // `[*]`, with `check_trusted`: the blocks the elements own, found by walking the
            // tracker's live blocks from the input, must all still be the same allocations
            // when the function ends, unless the clause kills `[*]` (T-0116). The container's
            // own arrays are its pointer ties', so they are left out.
            let elements_killed = sig.kills.iter().any(|path| {
                path.root.name == param
                    && matches!(path.steps.first(), None | Some(dz_ast::TieStep::Elements(_)))
            });
            let arrays: Vec<String> = s
                .fields
                .iter()
                .filter(|f| f.tie.is_some() && matches!(f.ty, Ty::Ptr { .. } | Ty::OwnPtr { .. }))
                .map(|f| sanitize(&f.name))
                .collect();
            if self.ws.module(self.ws.root).build.check_trusted
                && !elements_killed
                && !arrays.is_empty()
            {
                let skip: Vec<String> = arrays
                    .iter()
                    .map(|f| format!("reinterpret_cast<size_t>(::dz::rt::obj({cpp}).{f})"))
                    .collect();
                let count = skip.len();
                let prelude = self.ws.prelude;
                let (Some(snap), Some(kept)) = (
                    self.res.lookup(prelude, "trusted_elements"),
                    self.res.lookup(prelude, "trusted_elements_kept"),
                ) else {
                    continue;
                };
                let (snap, kept) = (self.qualify(snap), self.qualify(kept));
                self.line(&format!("const size_t _dz_skip{n}[] = {{ {} }};", skip.join(", ")));
                self.line(&format!(
                    "::dz::rt::ElementsGuard _dz_elems{n}(&{snap}, &{kept}, reinterpret_cast<size_t>(&::dz::rt::obj({cpp})), sizeof(::dz::rt::obj({cpp})), _dz_skip{n}, {count}, \"{name}\", \"{param}[*]\");"
                ));
                n += 1;
            }
        }
    }

    /// Move each by-value parameter that owns something into a local of its own.
    ///
    /// Spec §6.5 says a value drops at the end of its enclosing scope, and for a parameter
    /// that scope is the function. C++ does not agree with itself about this: under the
    /// Itanium ABI the *caller* destroys a by-value parameter at the end of the full
    /// expression, under the MSVC ABI the *callee* destroys it before returning. The same
    /// program printed its drops in a different order under g++ and clang++.
    ///
    /// Moving the parameter into a local at entry settles it: the local dies at the end of
    /// the body on every ABI, and what the ABI eventually destroys is the moved-from
    /// husk, whose `drop` §6.4 already guarantees is a harmless no-op. The cost is a move
    /// per owning parameter, which is what the language promised anyway.
    ///
    /// A parameter the body moves out on every path is that husk already when the body
    /// ends. Where its drop is `std`'s own and so does nothing then, it is used where it
    /// is, with no move ([`moved_out_params`]).
    fn take_ownership_of_params(&mut self, body: &'a hir::Body) {
        let names = param_names(body);
        let uses = hir::local_uses(body);
        // By reference (a constructor's), or by value and left empty by the body, when
        // nothing the program wrote runs as the emptied parameter is destroyed: with a
        // `drop` of the program's own, when that runs is what the binding is there to fix.
        let mut consumed = consumed_params(body, self.table);
        for p in moved_out_params(body, self.table) {
            if !consumed.contains(&p) && self.drops_silently(&body.local(p).ty) {
                consumed.push(p);
            }
        }
        for p in &body.params {
            let local = body.local(*p);
            // The pack's tuple, from the parameters its elements came in (spec §8.7).
            if body.pack_param == Some(*p) {
                let Ty::Tuple(elems) = &local.ty else { continue };
                let ty = self.cpp_ty(&local.ty);
                let name = &names[p.index()];
                let values: Vec<String> = elems
                    .iter()
                    .enumerate()
                    .map(|(i, t)| {
                        if self.table.trivially_copyable(t) {
                            format!("{name}__{i}")
                        } else {
                            format!("::dz::rt::mv({name}__{i})")
                        }
                    })
                    .collect();
                // An empty pack's tuple is read by nothing C++ sees.
                let read = uses[p.index()].read && !elems.is_empty();
                let unused = if read { "" } else { "[[maybe_unused]] " };
                self.line(&format!("{unused}{ty} {name}{{{}}};", tuple_braces(&values)));
                continue;
            }
            // One moved into its field by the member-initialiser list has no use left here.
            if local.name == "self"
                || !self.table.needs_drop(&local.ty)
                || self.lifted_params.contains(p)
            {
                continue;
            }
            let ty = self.cpp_ty(&local.ty);
            let name = &names[p.index()];
            let arg = incoming_name(name, self.table, &local.ty);
            let unused = if uses[p.index()].read { "" } else { "[[maybe_unused]] " };
            if consumed.contains(p) {
                // The parameter itself, or for a constructor the caller's value, which the
                // body moves out on every path (T-0097, T-0234).
                self.line(&format!("{unused}{ty}& {name} = {arg};"));
            } else {
                self.line(&format!("{unused}{ty} {name} = ::dz::rt::mv({arg});"));
            }
        }
    }

    /// "[[maybe_unused]] " for a local nothing reads. The user has already had a DZ0406
    /// warning for it, and the C++ compiler warning about the same variable again would be
    /// a compiler bug (invariant 7). The one answer comes from dz_hir::local_uses, which is
    /// what dz_flow warns from.
    fn unused_attr(&self, index: usize) -> &'static str {
        let read = hir::local_uses(self.cur()).get(index).map_or(true, |u| u.read);
        if read {
            ""
        } else {
            "[[maybe_unused]] "
        }
    }

    /// Add to `into` the members of the class a body of `owner`'s is emitted inside, its
    /// bases' included: inside a method, a field `total` hides the free function `total`
    /// as a local does (T-0121). A body emitted outside any class adds nothing.
    fn members_hiding(&self, owner: &hir::BodyOwner, into: &mut HashSet<String>) {
        let mut class = match owner {
            hir::BodyOwner::Method { owner, .. }
            | hir::BodyOwner::Ctor { owner, .. }
            | hir::BodyOwner::Copy(owner)
            | hir::BodyOwner::Drop(owner)
            | hir::BodyOwner::AssocConst { owner, .. }
            | hir::BodyOwner::FieldDefault { owner, .. }
            | hir::BodyOwner::PayloadDefault { owner, .. } => Some(*owner),
            _ => None,
        };
        while let Some(sym) = class {
            let Some(sig) = self.table.struct_sig(sym) else { break };
            into.extend(sig.fields.iter().map(|f| sanitize(&f.name)));
            into.extend(sig.overloads.keys().map(|m| sanitize(m)));
            class = sig.base;
        }
    }

    /// Run `f` with `body` installed as the current body, capturing what it emits.
    fn in_body<R>(&mut self, body: &'a hir::Body, f: impl FnOnce(&mut Self) -> R) -> (String, R) {
        let saved_body = self.body.replace(body);
        let mut names = local_names(body);
        // A generic method's instance is a free function, so its receiver is the parameter
        // `self` — as an implementation's is — and not `*this` (spec §8.4).
        if self.method_instance.is_some_and(|m| std::ptr::eq(&m.body, body)) {
            for p in &body.params {
                if body.local(*p).name == "self" {
                    names[p.index()] = "self".to_owned();
                }
            }
        }
        let mut hiding: HashSet<String> = names.iter().cloned().collect();
        self.members_hiding(&body.owner, &mut hiding);
        let saved_hiding = std::mem::replace(&mut self.hiding, hiding);
        let saved_names = std::mem::replace(&mut self.names, names);
        let saved_file = std::mem::replace(&mut self.file, body.file);
        let placement = self.placements.and_then(|p| p.body(&body.owner));
        let saved_placement = std::mem::replace(&mut self.placement, placement);
        let regions = placement.map(BodyPlacement::region_blocks).unwrap_or_default();
        let saved_regions = std::mem::replace(&mut self.regions, regions);
        let depth = u32::from(self.owner_is_unsafe(&body.owner));
        let saved_unsafe = std::mem::replace(&mut self.unsafe_depth, depth);
        let views = dz_flow::views::loop_views(body, self.table, self.res);
        let saved_loop_views = std::mem::replace(&mut self.loop_views, views);
        let unguarded = dz_flow::ties::unguarded(body, self.table, self.res);
        let saved_unguarded = std::mem::replace(&mut self.unguarded, unguarded);
        let saved_views = std::mem::take(&mut self.views);
        let moved = self.moved_out_locals(body);
        let saved_moved = std::mem::replace(&mut self.moved_locals, moved);
        let result = self.capture(f);
        self.unguarded = saved_unguarded;
        self.moved_locals = saved_moved;
        self.loop_views = saved_loop_views;
        self.views = saved_views;
        self.body = saved_body;
        self.hiding = saved_hiding;
        self.names = saved_names;
        self.file = saved_file;
        self.placement = saved_placement;
        self.regions = saved_regions;
        self.unsafe_depth = saved_unsafe;
        result
    }

    /// Whether `owner` is an `unsafe fn`, whose whole body is unsafe code (spec §5.2). The
    /// body's `unsafe_blocks` leave it out, since the signature says it.
    fn owner_is_unsafe(&self, owner: &BodyOwner) -> bool {
        let sig = match owner {
            BodyOwner::Fn(sym) => match self.table.get(*sym) {
                Some(ItemSig::Fn(sig)) => Some(sig),
                _ => None,
            },
            BodyOwner::Method { owner, name } | BodyOwner::TraitDefaults { owner, name } => {
                self.table.methods_sig(*owner).and_then(|s| s.methods.get(name))
            }
            BodyOwner::ImplMethod { imp, name } => {
                self.table.impls().get(*imp as usize).and_then(|i| i.methods.get(name))
            }
            _ => None,
        };
        sig.is_some_and(|s| s.is_unsafe)
    }

    // --- types -------------------------------------------------------------

    /// `^mut T` is `T*` and `^T` is `const T*` (spec §15.2). After a pointee that is itself
    /// a pointer the `const` goes on the right, which is where C++ reads it as applying to
    /// that pointer: `^^mut i32` is `int32_t* const*`.
    fn ptr_ty(&mut self, mutable: bool, inner: &Ty) -> String {
        if let Some(t) = self.trait_object(inner) {
            return self.dyn_name(t);
        }
        let pointee = self.cpp_ty(inner);
        if mutable {
            format!("{pointee}*")
        } else {
            format!("{}*", const_of(&pointee))
        }
    }

    /// Whether `t`, a field's type, is a view struct's reference field, which is a pointer
    /// member: a C++ reference member could not be reset by a move or a copy assignment, and
    /// iterators are moved into a loop (spec §6.7, §16). Reading the field reads through it.
    /// A reference to a trait object is a handle whatever holds it, so it stays one.
    fn ref_member(&mut self, t: &Ty) -> bool {
        match t {
            Ty::Ref { inner, .. } => self.trait_object(inner).is_none(),
            _ => false,
        }
    }

    /// A field's C++ type: its own, except that a reference field is a pointer.
    fn member_ty(&mut self, t: &Ty) -> String {
        match t {
            Ty::Ref { mutable, inner } if self.ref_member(t) => self.ptr_ty(*mutable, inner),
            _ => self.cpp_ty(t),
        }
    }

    fn cpp_ty(&mut self, t: &Ty) -> String {
        match t {
            Ty::Error | Ty::Never | Ty::Void => "void".to_owned(),
            Ty::Bool => "bool".to_owned(),
            Ty::Char => "char32_t".to_owned(),
            Ty::Int(i) => int_name(*i).to_owned(),
            Ty::Float(FloatTy::F32) => "float".to_owned(),
            Ty::Float(FloatTy::F64) => "double".to_owned(),
            Ty::Str | Ty::ConstStr => "::dz::rt::str".to_owned(),
            Ty::CStr | Ty::ConstCStr | Ty::RawCStr => "const char*".to_owned(),
            // `finish()` settles every literal, so these can only be a checker bug.
            Ty::IntLit => "int32_t".to_owned(),
            Ty::FloatLit => "double".to_owned(),
            Ty::Ptr { mutable, inner } | Ty::OwnPtr { mutable, inner } => {
                self.ptr_ty(*mutable, inner)
            }
            // A trait object is a two-word handle whatever points at it (spec §7.6).
            Ty::Ref { inner, .. } if self.trait_object(inner).is_some() => {
                self.trait_object(inner).map(|t| self.dyn_name(t)).unwrap_or_default()
            }
            Ty::Ref { mutable: true, inner } => format!("{}&", self.cpp_ty(inner)),
            Ty::Ref { mutable: false, inner } => format!("{}&", const_of(&self.cpp_ty(inner))),
            Ty::Optional(i) => format!("::dz::rt::Opt<{}>", self.cpp_ty(i)),
            Ty::Fallible(i) => format!("::dz::rt::Res<{}>", self.cpp_ty(i)),
            Ty::Array { len, elem } => format!("::dz::rt::Array<{}, {len}>", self.cpp_ty(elem)),
            // A read-only slice becomes `Slice<const T>`, so C++ enforces the same rule
            // the checker does and a mistake that slipped past us is caught rather than
            // miscompiled (spec §5.3, §18.22).
            Ty::Slice { mutable: true, elem } => format!("::dz::rt::Slice<{}>", self.cpp_ty(elem)),
            // A static table is a read-only slice to C++ (spec §5.3).
            Ty::Slice { mutable: false, elem } | Ty::ConstSlice(elem) => {
                format!("::dz::rt::Slice<{}>", const_of(&self.cpp_ty(elem)))
            }
            Ty::Tuple(parts) => {
                let ps: Vec<String> = parts.iter().map(|p| self.cpp_ty(p)).collect();
                format!("::dz::rt::Tuple<{}>", ps.join(", "))
            }
            Ty::Range(elem) => format!("::dz::rt::Range<{}>", self.cpp_ty(elem)),
            // Through the shim's alias: C++'s own `R (*)(A)` puts the name inside the
            // parentheses, so it cannot be written as `T name` the way every other type is.
            Ty::Fn { params, ret, .. } => {
                let mut ps: Vec<String> = vec![self.cpp_ty(ret)];
                ps.extend(params.iter().map(|p| self.cpp_ty(p)));
                // A function value passes where its result goes, as a call by name does.
                if self.passes_result(ret) {
                    ps.push(self.allocator_ty());
                }
                format!("::dz::rt::fn<{}>", ps.join(", "))
            }
            // Both live in the shim, so they keep their `dz::` name (spec §9.2, §16.4).
            Ty::Builtin(b) => format!("::dz::rt::{}", b.name()),
            // An instance has a name of its own (spec §8.4); a plain declaration keeps its.
            Ty::Named { sym, args } if !args.is_empty() => self.qualify_instance(*sym, args),
            Ty::Named { sym, .. } => {
                self.names_reflect_type(*sym);
                self.qualify(*sym)
            }
            Ty::Variant(sym, index, args) => {
                let name = self.variant_name(*sym, *index);
                let owner = self.cpp_ty(&Ty::Named { sym: *sym, args: args.clone() });
                format!("{owner}::{name}_t")
            }
            // `Self` is substituted away by the checker; reaching here is a bug there.
            Ty::SelfTy => "void".to_owned(),
            // So is a generic parameter, by monomorphization (spec §8.4). Nothing generic
            // reaches codegen: `dz_mono` has already replaced every `T` with a concrete
            // type, so this arm exists only to keep the match total.
            Ty::Param(_) | Ty::Each(_) => "void".to_owned(),
            // A projection whose base is concrete has an answer, and monomorphization gave
            // it; asking the table again here keeps a missed path from emitting `void`.
            Ty::Assoc(_) => {
                let normal = self.table.normalize(t);
                if matches!(normal, Ty::Assoc(_)) {
                    "void".to_owned()
                } else {
                    self.cpp_ty(&normal)
                }
            }
        }
    }

    /// `::dz::rt::obj(x)` reaches through a pointer. A value or a reference already *is* the
    /// thing, and a C array member must not go through a template at all: it would decay to
    /// a pointer there and take its length with it (spec §15.2).
    fn through(&self, e: ExprId, rendered: String) -> String {
        if matches!(self.cur().ty(e).peeled_refs(), Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
            format!("::dz::rt::obj({rendered})")
        } else {
            rendered
        }
    }

    /// Does this build leave the item out? A `#[test]` belongs to the test binary and a
    /// `#[bench]` to the benchmark binary; the program carries neither, and neither
    /// carries the other (spec §19 M14, M15).
    fn excluded(&self, item: &Item) -> bool {
        let marked =
            ["test", "bench"].into_iter().find(|w| item.attrs.iter().any(|a| a.name.name == *w));
        match marked {
            Some(w) => self.mode.attribute() != Some(w),
            None => false,
        }
    }

    fn is_foreign(&self, sym: SymbolId) -> bool {
        self.ws.module(self.res.symbol(sym).module).foreign.is_some()
    }

    fn qualify(&self, sym: SymbolId) -> String {
        let s = self.res.symbol(sym);
        // An imported header's names are its own and global, spelled `::mini_add` so no
        // Dazzle name in the enclosing namespace can hide one — and `::JPH::Body` for one a
        // namespace holds. The importer settled the spelling; this only writes it (§15.2).
        if let Some(cpp) = self.res.cpp_path(sym) {
            return cpp.to_owned();
        }
        let bare = sanitize(&s.name);
        // A local of the body being emitted hides a namespace-scope name in C++, though in
        // Dazzle a call or a path still reaches the item (T-0121): `let mut total = 0` and
        // then `total(&xs)`. Qualified, the item is reached past the local.
        let hidden = self.body.is_some() && self.hiding.contains(&bare);
        if s.module == self.module && !self.qualify_all && !hidden {
            bare
        } else {
            format!(
                "{}::{}",
                qualified_namespace(&self.ws.module(s.module).name),
                sanitize(&s.name)
            )
        }
    }

    // --- statements --------------------------------------------------------

    /// Emit a block's statements, sending the value of its final expression to `dest`.
    fn block_into(&mut self, id: BlockId, dest: Dest<'_>) {
        self.block_from(id, dest, 0);
    }

    /// [`Self::block_into`], leaving out the block's first `skip` statements.
    fn block_from(&mut self, id: BlockId, dest: Dest<'_>, skip: usize) {
        let body = self.cur();
        // A region is declared first in its block, so C++ destroys it after every value
        // the block placed in it has been dropped (spec §14.6, T-0117).
        if self.regions.contains(&id) {
            if let Some(arena) = self.res.lookup(self.res.prelude, "ScopeArena") {
                let ty = self.qualify(arena);
                self.line(&format!("{ty} {}{{}};", region_name(id)));
            }
        }
        let marked = u32::from(body.unsafe_blocks.contains(&id));
        self.unsafe_depth += marked;
        let stmts = &body.block(id).stmts;
        let last = stmts.len().saturating_sub(1);
        for (i, s) in stmts.iter().enumerate().skip(skip) {
            if i == last && !matches!(dest, Dest::None) {
                if let hir::StmtKind::Expr(e) = &body.stmt(*s).kind {
                    let ty = body.ty(*e);
                    if !matches!(ty, Ty::Void | Ty::Never) {
                        self.line_directive(body.stmt(*s).span);
                        self.assign_into(*e, dest);
                        continue;
                    }
                }
            }
            self.stmt(*s);
        }
        self.unsafe_depth -= marked;
    }

    /// Evaluate `e` and put it where `dest` says.
    fn assign_into(&mut self, e: ExprId, dest: Dest<'_>) {
        match dest {
            Dest::None => self.stmt_expr(e),
            // A block's value that is itself an `if`, a `switch`, a block or an `or` writes
            // where the block's goes: `else { if a { x } else { y } }` needs no temporary of
            // its own to carry the value one level out (T-0222).
            // A bare block here is the last thing in the braces it is in, so its statements
            // need none of their own.
            Dest::Var(name) if self.fills(e) => match self.cur().expr(e).kind {
                hir::ExprKind::Block(b) => self.block_into(b, dest),
                _ => self.fill(e, name),
            },
            Dest::Var(name) => {
                let moved = !self.table.copyable(self.cur().ty(e));
                let v = self.expr(e);
                if moved {
                    self.line(&format!("{name} = ::dz::rt::mv({v});"));
                } else {
                    self.line(&format!("{name} = {v};"));
                }
            }
            Dest::Ptr(name) => {
                let v = self.ptr_expr(e);
                self.line(&format!("{name} = {v};"));
            }
        }
    }

    /// Whether `e` is a construct that is statements in C++ and can leave its value in a
    /// variable that is already declared, rather than in a temporary of its own that is then
    /// copied or moved out: an `if`, `if let`, `switch` or block with a value, or an `or`
    /// whose clause gives one. Not a reference, which is held as a pointer until it is bound
    /// ([`Self::expr_node`]); not a copy the compiler placed, which is built by its type's
    /// placed constructor; and not `x or return`, which reads the value where the result
    /// holds it ([`Self::or_in_place`]).
    fn fills(&self, e: ExprId) -> bool {
        let body = self.cur();
        let ty = body.ty(e);
        if matches!(ty, Ty::Void | Ty::Never | Ty::Error | Ty::Ref { .. })
            || self.materialized.contains_key(&e)
            || self.kept.contains_key(&e)
            || self.placement.is_some_and(|p| p.placed(e).is_some())
        {
            return false;
        }
        match &body.expr(e).kind {
            hir::ExprKind::Block(_)
            | hir::ExprKind::If { .. }
            | hir::ExprKind::IfLet { .. }
            | hir::ExprKind::Switch { .. } => true,
            hir::ExprKind::Or { operand, clause } => !self.or_reads_in_place(*operand, clause, ty),
            _ => false,
        }
    }

    /// Emit `e`, which [`Self::fills`] accepted, leaving its value in the variable `name`.
    fn fill(&mut self, e: ExprId, name: &str) {
        match &self.cur().expr(e).kind {
            hir::ExprKind::Or { operand, clause } => {
                self.or_expr(e, *operand, clause, Dest::Var(name));
            }
            _ => self.control_flow(e, Dest::Var(name)),
        }
    }

    /// A statement. One that bound an owning temporary to a local, so a view of it could be
    /// taken in order (`emit_args`), is put in a scope of its own: the local is dropped when
    /// the statement ends, exactly when the temporary would have been. A statement that also
    /// took a handle's guard is not, since a guard lives to the end of the enclosing block
    /// (spec §14.5); nor is one with a body of its own.
    fn stmt(&mut self, id: StmtId) {
        let kind = &self.cur().stmt(id).kind;
        let scopable = matches!(
            kind,
            hir::StmtKind::Expr(_)
                | hir::StmtKind::Assign { .. }
                | hir::StmtKind::Let { local: None, .. }
        );
        if !scopable {
            return self.stmt_inner(id);
        }
        let (owners, guards) = (self.owners_made, self.guards_made);
        let (text, ()) = self.capture(|e| e.stmt_inner(id));
        if self.owners_made == owners || self.guards_made != guards {
            self.write_captured(&text);
            return;
        }
        self.line("{");
        self.indent += 1;
        self.write_captured(&text);
        self.indent -= 1;
        self.line("}");
    }

    /// Can a local of `ty` be declared first and assigned afterwards? Every Dazzle type can —
    /// all have a default (spec §6.2) and an assignment — but a reference cannot be declared
    /// unbound, and an imported C++ class may have neither.
    fn declare_then_assign(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Ref { .. } => false,
            Ty::Named { sym, .. } => !self.is_foreign(*sym),
            Ty::Tuple(parts) => parts.iter().all(|p| self.declare_then_assign(p)),
            Ty::Optional(inner) | Ty::Array { elem: inner, .. } => self.declare_then_assign(inner),
            _ => true,
        }
    }

    /// A loop that indexes `List`s through slices taken before it (T-0215,
    /// [`dz_flow::views`]): each slice is made from the list's own array and length, in a
    /// block around the loop, and the loop is emitted as ever, with `xs[i]` and `xs.len()`
    /// on those lists reading the slice ([`Self::view_call`]). The slice is built from the
    /// fields rather than by `as_mut_slice()`, which an instance defines only when the
    /// program calls it (T-0199).
    fn loop_with_views(&mut self, id: StmtId) {
        let hoisted = self.loop_views.at(id).to_vec();
        self.line("{");
        self.indent += 1;
        let before = self.views.len();
        for h in hoisted {
            let ty = self.cur().local(h.local).ty.clone();
            let Ty::Named { args, .. } = ty.peeled_refs() else { continue };
            let Some(elem) = args.first() else { continue };
            let elem = self.cpp_ty(elem);
            let elem = if h.mutable { elem } else { format!("const {elem}") };
            let list = format!("::dz::rt::obj({})", self.names[h.local.index()]);
            let view = self.fresh("view");
            self.line(&format!("::dz::rt::Slice<{elem}> {view}({list}.m_data, {list}.m_len);"));
            self.views.push((h.local, view));
        }
        self.stmt_inner(id);
        self.views.truncate(before);
        self.indent -= 1;
        self.line("}");
    }

    /// `xs[i]` or `xs.len()` on a list a loop is reading through a slice: the same checked
    /// index into the slice, which holds the same array and length.
    fn view_call(&mut self, callee: &hir::Callee, args: &[ExprId], span: Span) -> Option<String> {
        if self.views.is_empty() {
            return None;
        }
        let (local, call) = dz_flow::views::view_call(self.cur(), self.table, self.res, callee)?;
        let view = self.views.iter().rev().find(|(l, _)| *l == local)?.1.clone();
        Some(match call {
            dz_flow::views::ViewCall::Len => format!("{view}.len"),
            dz_flow::views::ViewCall::Index => {
                let index = self.expr(*args.first()?);
                let loc = self.source_location(span);
                format!("::dz::rt::index({view}, {index}, {loc})")
            }
        })
    }

    fn stmt_inner(&mut self, id: StmtId) {
        let body = self.cur();
        let s = body.stmt(id);
        self.line_directive(s.span);
        match &s.kind {
            hir::StmtKind::Let { local, init } => match (local, init) {
                (Some(l), Some(init)) => {
                    let ty = self.cpp_ty(&body.local(*l).ty);
                    let name = self.names[l.index()].clone();
                    let local_ty = body.local(*l).ty.clone();
                    let (owners, guards) = (self.owners_made, self.guards_made);
                    // `let x = if … { a } else { b }`, and a `switch`, a block or an `or`
                    // with a value: `x` is declared and each branch assigns it, where a
                    // temporary was declared, assigned, and copied or moved into `x`
                    // (T-0222). `x` is in scope in the branches, which is why its name is
                    // claimed before theirs are ([`Namer::stmt`]). A value whose drop is
                    // skipped is built in storage of its own, below.
                    if self.fills(*init)
                        && self.declare_then_assign(&local_ty)
                        && !self.skips_drop(*l)
                    {
                        let unused = self.unused_attr(l.index());
                        self.line(&format!("{unused}{ty} {name}{{}};"));
                        let (text, ()) = self.capture(|e| e.fill(*init, &name));
                        // As below: an owner a view was taken from dies with the statement.
                        let scoped = self.owners_made != owners && self.guards_made == guards;
                        if scoped {
                            self.line("{");
                            self.indent += 1;
                        }
                        self.write_captured(&text);
                        if scoped {
                            self.indent -= 1;
                            self.line("}");
                        }
                        return;
                    }
                    // A local moved out before anything can leave its block is an empty husk
                    // when the block ends. When the `let` reads it where an `or` found it and
                    // its drop is silent, the result or optional holding it, which C++ would
                    // destroy with it, is built in storage C++ never destroys (T-0231).
                    let keep =
                        self.moved_locals.contains(l) && self.binds_in_place(*init, &local_ty);
                    self.in_place_source = None;
                    self.keep_holder = keep;
                    let (pre, v) = self.capture(|e| e.stored(&local_ty, *init));
                    self.keep_holder = false;
                    let in_place = self.in_place_source.take();
                    let unused = self.unused_attr(l.index());
                    // `let v = f() or return`: the value is where `or` read it, in a
                    // temporary of this block declared just before `v` and read by nothing
                    // else, so `v` names it rather than moving it out. The value dies with
                    // the temporary, right after where `v` would have, so the drops run in
                    // the order they did; one move of a union per element of a JSON parse is
                    // gone (T-0225). Only a `let` of the value's own type: a reference to the
                    // payload is not the `T?` that `let x: T? = f() or return` declares.
                    let whole = |src: &String| {
                        (v == *src || v == format!("::dz::rt::mv({src})"))
                            && body.ty(*init) == &local_ty
                    };
                    let in_place = in_place.filter(whole);
                    // A value its region frees whole, whose drop would only free, is built in
                    // storage C++ never destroys: the region's release is its drop (spec
                    // §14.6, T-0118). The name is a reference to it, so every use reads as
                    // before.
                    let skipped = self.skips_drop(*l);
                    let storage = format!("_dz_kept{}", l.index());
                    let made = |init: &str| {
                        format!(
                            "{unused}{ty}& {name} = *::new (static_cast<void*>({storage})) {ty}{init};"
                        )
                    };
                    if skipped {
                        self.line(&format!("alignas({ty}) unsigned char {storage}[sizeof({ty})];"));
                    }
                    // An owner a view was taken from dies with the statement, as a temporary
                    // would, while the binding outlives it: declared first, assigned in the
                    // statement's own scope (see `stmt`).
                    if self.owners_made != owners
                        && self.guards_made == guards
                        && self.declare_then_assign(&local_ty)
                    {
                        if skipped {
                            self.line(&made("{}"));
                        } else {
                            self.line(&format!("{unused}{ty} {name}{{}};"));
                        }
                        self.line("{");
                        self.indent += 1;
                        self.write_captured(&pre);
                        self.line(&format!("{name} = {v};"));
                        self.indent -= 1;
                        self.line("}");
                    } else if skipped {
                        self.write_captured(&pre);
                        self.line(&made(&format!("({v})")));
                    } else {
                        self.write_captured(&pre);
                        match in_place {
                            Some(src) => self.line(&format!("{unused}{ty}& {name} = {src};")),
                            None => self.line(&format!("{unused}{ty} {name} = {v};")),
                        }
                    }
                }
                // Declared with no value: default-initialise (spec §6.2).
                (Some(l), None) => {
                    let ty = self.cpp_ty(&body.local(*l).ty);
                    let name = self.names[l.index()].clone();
                    let unused = self.unused_attr(l.index());
                    self.line(&format!("{unused}{ty} {name}{{}};"));
                }
                // `let _ = f()` still evaluates.
                (None, Some(init)) => self.stmt_expr(*init),
                (None, None) => {}
            },
            hir::StmtKind::LetTuple { locals, init } => {
                let tmp = self.fresh("tup");
                let ty = self.cpp_ty(body.ty(*init));
                let v = self.expr(*init);
                self.line(&format!("{ty} {tmp} = {v};"));
                let n = locals.len();
                for (i, l) in locals.iter().enumerate() {
                    let Some(l) = l else { continue };
                    let m = tuple_member(i, n);
                    let lty = self.cpp_ty(&body.local(*l).ty);
                    let name = self.names[l.index()].clone();
                    let unused = self.unused_attr(l.index());
                    // A part its region frees whole is moved into storage C++ never
                    // destroys, as a `let`'s value is (T-0118, T-0218).
                    if self.skips_drop(*l) {
                        let storage = format!("_dz_kept{}", l.index());
                        self.line(&format!(
                            "alignas({lty}) unsigned char {storage}[sizeof({lty})];"
                        ));
                        self.line(&format!(
                            "{unused}{lty}& {name} = *::new (static_cast<void*>({storage})) {lty}(::dz::rt::mv({tmp}{m}));"
                        ));
                        continue;
                    }
                    // The temporary is never read again, so an element that owns
                    // anything is moved out of it: `(str, Expr)` from a parser, where
                    // copying `Expr` is deleted, or a `String`, where it would allocate.
                    if self.copy_is_free(&body.local(*l).ty) {
                        self.line(&format!("{unused}{lty} {name} = {tmp}{m};"));
                    } else {
                        self.line(&format!("{unused}{lty} {name} = ::dz::rt::mv({tmp}{m});"));
                    }
                }
            }
            hir::StmtKind::Assign { target, value, bind: true, .. } => {
                // A constructor binding a reference field: the pointer member is set to what
                // the reference refers to, where a later `=` writes through it (spec §6.7).
                let hir::ExprKind::Field { base, index } = body.expr(*target).kind else {
                    self.unsupported(s.span, "binding something other than a field", "a bug");
                    return;
                };
                let name = self.field_name(base, index);
                let (pre_v, v) = self.capture(|e| e.expr(*value));
                self.write_captured(&pre_v);
                let b = self.expr(base);
                self.line(&format!("::dz::rt::obj({b}).{name} = &::dz::rt::as_ref({v});"));
            }
            hir::StmtKind::Assign { target, op, value, .. } => {
                let moved = *op == AssignOp::Assign
                    && !self.table.copyable(body.ty(*value))
                    && matches!(body.expr(*value).kind, hir::ExprKind::Move(_));
                // The value is evaluated before the place it goes to (spec §7.2, 18.49) —
                // which C++17 already does for `=` and `op=`, so only statements hoisted out
                // of either side need putting in order: the value's first, and the value
                // held in a temporary if the place's would otherwise run ahead of it.
                let target_ty = body.ty(*target).clone();
                let (pre_t, t) = self.capture(|e| e.place_expr(*target));
                let (pre_v, v) = self.capture(|e| e.stored(&target_ty, *value));
                self.write_captured(&pre_v);
                let v = if moved { format!("::dz::rt::mv({v})") } else { v };
                let v = if !pre_t.trim().is_empty() && !self.order_stable(*value) {
                    let tmp = self.fresh("val");
                    let ty = self.cpp_ty(target_ty.peeled_refs());
                    self.line(&format!("{ty} {tmp} = {v};"));
                    format!("::dz::rt::mv({tmp})")
                } else {
                    v
                };
                self.write_captured(&pre_t);
                // `a /= b` is `a = a / b` (spec §11.2), so it is defined as `/` is: the place
                // is passed by reference, and evaluated once.
                let binary = match op {
                    AssignOp::Div => Some(BinaryOp::Div),
                    AssignOp::Rem => Some(BinaryOp::Rem),
                    _ => None,
                };
                // `a += b` wraps as `a + b` does (T-0255): `a` once, as `wrapping_add_assign`'s
                // reference, or written twice where it is a plain name.
                let wrapping = match op {
                    AssignOp::Add => Some(BinaryOp::Add),
                    AssignOp::Sub => Some(BinaryOp::Sub),
                    AssignOp::Mul => Some(BinaryOp::Mul),
                    _ => None,
                }
                .and_then(|b| Some((b, wrapping_op(b, target_ty.peeled_refs())?)));
                match binary.and_then(|b| self.defined_op(b, target_ty.peeled_refs(), *value)) {
                    Some(helper) => {
                        let ty = self.cpp_ty(target_ty.peeled_refs());
                        let loc = self.source_location(s.span);
                        self.line(&format!(
                            "::dz::rt::num::{helper}_assign<{ty}>({t}, {v}, {loc});"
                        ));
                    }
                    None => match wrapping {
                        Some((b, (ty, wide))) if is_identifier(&t) => {
                            let k = literal_value(self.cur(), *value);
                            let (a, v) = (as_unsigned(&t, None, wide), as_unsigned(&v, k, wide));
                            self.line(&format!("{t} = static_cast<{ty}>({a} {} {v});", b.as_str()));
                        }
                        Some((b, (ty, _))) => {
                            let name = match b {
                                BinaryOp::Add => "add",
                                BinaryOp::Sub => "sub",
                                _ => "mul",
                            };
                            self.line(&format!(
                                "::dz::rt::num::wrapping_{name}_assign<{ty}>({t}, {v});"
                            ));
                        }
                        None => self.line(&format!("{t} {} {v};", op.as_str())),
                    },
                }
            }
            hir::StmtKind::Expr(e) => self.stmt_expr(*e),
            hir::StmtKind::While { .. } | hir::StmtKind::For { .. }
                if !self.loop_views.at(id).is_empty()
                    && !self
                        .views
                        .iter()
                        .any(|(l, _)| self.loop_views.at(id).iter().any(|h| h.local == *l)) =>
            {
                self.loop_with_views(id);
            }
            hir::StmtKind::While { cond, body: block, label, .. } => {
                let (pre, cond_text) = self.capture(|e| e.expr(*cond));
                if pre.trim().is_empty() {
                    self.line(&format!("while ({}) {{", unwrap_parens(&cond_text)));
                    self.indent += 1;
                } else {
                    // The condition needs statements of its own, and they have to run on
                    // every iteration rather than once before the loop.
                    self.line("while (true) {");
                    self.indent += 1;
                    self.write_captured(&pre);
                    self.line(&format!("if (!({cond_text})) {{ break; }}"));
                }
                let body = self.cur();
                if !expr_effects(body, *cond) && !block_effects(body, *block) {
                    self.line("DZ_LOOP_ALIVE();");
                }
                self.loop_body_into(*block, label);
                self.indent -= 1;
                self.line("}");
                self.loop_break_label(label);
            }
            hir::StmtKind::For { bindings, subject, body: block, shape, label, parallel } => {
                if *parallel {
                    self.parallel_for(bindings, *subject, *block, *shape, label, s.span)
                } else {
                    self.for_loop(bindings, *subject, *block, *shape, label, s.span)
                }
            }
            hir::StmtKind::Defer(inner) => {
                // Captured by reference so the deferred code sees the final values.
                let name = self.fresh("defer");
                self.line(&format!("auto {name} = ::dz::rt::make_defer([&] {{"));
                self.indent += 1;
                self.stmt(*inner);
                self.indent -= 1;
                self.line("});");
            }
            hir::StmtKind::Parallel { calls } => self.parallel(calls),
            // Nested declarations are emitted at module scope by the outer walk.
            hir::StmtKind::Item(_) | hir::StmtKind::Error => {}
        }
    }

    /// `parallel { … }` (spec §22.3, D-0118). Every argument of every call is evaluated
    /// here, in order, into a temporary of the statement's own scope; then each call is a
    /// lambda capturing them by reference, and the runtime runs the first on this thread
    /// and the others on threads of their own, returning once all have. The temporaries,
    /// and whatever the arguments made, are dropped after that, as a call's are.
    fn parallel(&mut self, calls: &[ExprId]) {
        if calls.is_empty() {
            return;
        }
        self.line("{");
        self.indent += 1;
        let mut jobs = Vec::new();
        for &c in calls {
            if !matches!(self.cur().expr(c).kind, hir::ExprKind::Call { .. }) {
                continue;
            }
            self.hold_args = true;
            let text = self.expr(c);
            self.hold_args = false;
            jobs.push(text);
        }
        let mut names = Vec::new();
        for text in jobs {
            let job = self.fresh("job");
            self.line(&format!("auto {job} = [&]() {{ {text}; }};"));
            names.push(format!("::dz::rt::parallel_job({job})"));
        }
        let all = self.fresh("jobs");
        let n = names.len();
        self.line(&format!("::dz::rt::ParallelJob {all}[] = {{{}}};", names.join(", ")));
        self.line(&format!("::dz::rt::native::parallel_run({all}, {n});"));
        self.indent -= 1;
        self.line("}");
    }

    /// An expression in statement position: the value, if any, is discarded.
    fn stmt_expr(&mut self, e: ExprId) {
        let body = self.cur();
        match &body.expr(e).kind {
            hir::ExprKind::If { .. }
            | hir::ExprKind::IfLet { .. }
            | hir::ExprKind::Switch { .. }
            | hir::ExprKind::Block(_) => self.control_flow(e, Dest::None),
            hir::ExprKind::Or { operand, clause } => {
                self.or_expr(e, *operand, clause, Dest::None);
            }
            _ => {
                let ty = body.ty(e).clone();
                let text = self.expr(e);
                if text.is_empty() {
                    return;
                }
                // A value thrown away needs the cast, or `-Wunused-value` fires on it.
                if matches!(ty, Ty::Void | Ty::Never | Ty::Error) {
                    self.line(&format!("{text};"));
                } else if matches!(body.expr(e).kind, hir::ExprKind::Move(_)) {
                    // `let _ = move(b)`: `mv(b)` alone is a cast and moves nothing, so the
                    // value is built, and dropped as the statement ends, as the move means.
                    let cpp = self.cpp_ty(&ty);
                    self.line(&format!("(void)({cpp}({text}));"));
                } else {
                    self.line(&format!("(void)({text});"));
                }
            }
        }
    }

    /// `parallel for` (spec §22.3). The subject is evaluated here, once, and its passes
    /// counted; then the body becomes a lambda that walks the passes `lo..hi`, capturing what
    /// it reads by reference, and the runtime cuts the passes into one range per thread and
    /// runs the lambda on each, returning once all have. A range or an array is indexed; an
    /// iterator walks the part `ParallelIterate::part` makes of it. The bindings are a
    /// `for`'s.
    fn parallel_for(
        &mut self,
        bindings: &[Option<LocalId>],
        subject: ExprId,
        block: BlockId,
        shape: hir::ForShape,
        label: &Option<hir::LoopLabel>,
        span: Span,
    ) {
        let body = self.cur();
        let subject_ty = body.ty(subject).clone();
        let indexed = shape == hir::ForShape::Indexed;
        let element_bindings: Vec<Option<LocalId>> =
            if indexed { bindings.iter().skip(1).copied().collect() } else { bindings.to_vec() };
        let (lo, hi, k) = (self.fresh("lo"), self.fresh("hi"), self.fresh("k"));
        self.line("{");
        self.indent += 1;
        let kept = self.owners_to_keep(subject);
        self.keep_owners(&kept);

        // What each pass's head is, and the element it binds; `count` is the passes.
        let (count, head, item) = if let hir::ExprKind::Range { start, end, inclusive } =
            body.expr(subject).kind.clone()
        {
            // A range's bounds are evaluated once, the start first (spec §10.4, D-0099).
            let elem = self.cpp_ty(subject_ty.element().unwrap_or(&Ty::Int(IntTy::I32)));
            let first = start.map(|s| self.expr(s)).unwrap_or_else(|| "0".to_owned());
            let last = end.map(|s| self.expr(s)).unwrap_or_else(|| "0".to_owned());
            let (s, e) = (self.fresh("start"), self.fresh("end"));
            self.line(&format!("{elem} {s} = {first};"));
            self.line(&format!("{elem} {e} = {last};"));
            let count = if inclusive {
                format!("({e} >= {s} ? static_cast<size_t>({e} - {s}) + 1 : 0)")
            } else {
                format!("({e} > {s} ? static_cast<size_t>({e} - {s}) : 0)")
            };
            let head = format!("for (size_t {k} = {lo}; {k} < {hi}; ++{k}) {{");
            (count, head, format!("static_cast<{elem}>({s} + {k})"))
        } else if let Ty::Range(elem) = subject_ty.peeled() {
            let elem = self.cpp_ty(elem);
            let text = self.expr(subject);
            let r = self.fresh("r");
            self.line(&format!("auto {r} = {text};"));
            let count = format!(
                "({r}.end > {r}.start || ({r}.inclusive && {r}.end == {r}.start) ? \
                 static_cast<size_t>({r}.end - {r}.start) + ({r}.inclusive ? 1 : 0) : 0)"
            );
            let head = format!("for (size_t {k} = {lo}; {k} < {hi}; ++{k}) {{");
            (count, head, format!("static_cast<{elem}>({r}.start + {k})"))
        } else if let Ty::Named { .. } = subject_ty.peeled() {
            // An iterator: `passes` counts it and `part` cuts it, each part walked as a
            // `for` walks an iterator.
            let iterated = subject_ty.peeled().clone();
            let calls = |this: &Self, t: &str, m: &[&str]| {
                let t = this.table.prelude_trait_named(t)?;
                let (idx, map) = this.table.resolve_impl(t, &iterated, m[0], None, None)?;
                Some(m.iter().map(|m| this.qualify_impl_fn(idx, &map, m)).collect::<Vec<_>>())
            };
            let walk = calls(self, "Iterate", &["valid", "get", "advance"]);
            let split = calls(self, "ParallelIterate", &["passes", "part"]);
            let (Some(walk), Some(split)) = (walk, split) else {
                self.unsupported(span, "`parallel for` over this type", "spec §22.3");
                self.release_kept(&kept);
                self.indent -= 1;
                self.line("}");
                return;
            };
            let text = self.expr(subject);
            let it = self.fresh("it");
            self.line(&format!("auto {it} = {text};"));
            let part = self.fresh("part");
            let (passes, cut) = (&split[0], &split[1]);
            let (valid, get, advance) = (&walk[0], &walk[1], &walk[2]);
            let head = format!(
                "for (auto {part} = {cut}({it}, {lo}, {hi}); {valid}({part}); {advance}({part})) {{"
            );
            (format!("{passes}({it})"), head, format!("{get}({part})"))
        } else {
            // An array or a slice, indexed in place.
            let pointer_subject =
                matches!(subject_ty.peeled_refs(), Ty::Ptr { .. } | Ty::OwnPtr { .. });
            let text = match &body.expr(subject).kind {
                hir::ExprKind::Ref { place, .. } => self.expr(*place),
                _ => self.expr(subject),
            };
            let seq = self.fresh("seq");
            self.line(&format!("auto&& {seq} = {text};"));
            let seq_obj = if pointer_subject { format!("::dz::rt::obj({seq})") } else { seq };
            let base = self.fresh("base");
            self.line(&format!("auto* {base} = {seq_obj}.begin();"));
            let count = format!("static_cast<size_t>({seq_obj}.end() - {base})");
            let head = format!("for (size_t {k} = {lo}; {k} < {hi}; ++{k}) {{");
            (count, head, format!("{base}[{k}]"))
        };
        self.release_kept(&kept);

        let pass = self.fresh("pass");
        self.line(&format!("auto {pass} = [&](size_t {lo}, size_t {hi}) {{"));
        self.indent += 1;
        // A pass count starts where the part does: the passes are cut in order.
        let counter = indexed.then(|| self.fresh("count"));
        if let Some(c) = &counter {
            self.line(&format!("size_t {c} = {lo};"));
        }
        self.line(&head);
        self.indent += 1;
        if let (Some(c), Some(Some(l))) = (&counter, bindings.first()) {
            let name = self.names[l.index()].clone();
            let unused = self.unused_attr(l.index());
            self.line(&format!("{unused}size_t {name} = {c}++;"));
        } else if let Some(c) = &counter {
            self.line(&format!("++{c};"));
        }
        if shape == hir::ForShape::Tuple {
            let t = self.fresh("t");
            self.line(&format!("auto&& {t} = {item};"));
            for (i, l) in element_bindings.iter().enumerate() {
                if let Some(l) = l {
                    self.for_binding(
                        *l,
                        &format!("{t}{}", tuple_member(i, element_bindings.len())),
                        false,
                    );
                }
            }
        } else if let Some(Some(l)) = element_bindings.first() {
            self.for_binding(*l, &item, false);
        }
        self.loop_body_into(block, label);
        self.indent -= 1;
        self.line("}");
        self.indent -= 1;
        self.line("};");
        self.line(&format!("::dz::rt::parallel_for({count}, {pass});"));
        self.indent -= 1;
        self.line("}");
        self.loop_break_label(label);
    }

    /// `for` (spec §10.4). The loop head depends on what is iterated — a range counts, a
    /// user `Iterate` steps an iterator, an array or slice is walked in place — and the
    /// bindings on the shape and on each binding's own type: a reference binding is a C++
    /// reference into the element, anything else a copy (or, consuming, a move).
    fn for_loop(
        &mut self,
        bindings: &[Option<LocalId>],
        subject: ExprId,
        block: BlockId,
        shape: hir::ForShape,
        label: &Option<hir::LoopLabel>,
        span: Span,
    ) {
        let body = self.cur();
        let subject_ty = body.ty(subject).clone();

        // `for i in a..b` is a counting loop; nothing is materialised.
        if let (hir::ExprKind::Range { start, end, inclusive }, hir::ForShape::Single) =
            (&body.expr(subject).kind, shape)
        {
            let elem = self.cpp_ty(subject_ty.element().unwrap_or(&Ty::Int(IntTy::I32)));
            let lo = start.map(|s| self.expr(s)).unwrap_or_else(|| "0".to_owned());
            let hi = end.map(|s| self.expr(s)).unwrap_or_else(|| "0".to_owned());
            let name = match bindings[0] {
                Some(l) => self.names[l.index()].clone(),
                None => self.fresh("i"),
            };
            let cmp = if *inclusive { "<=" } else { "<" };
            // The end is evaluated once, after the start, before the first pass (spec §10.4,
            // D-0099), so it is held in a variable declared with the counter. A literal or a
            // constant is written in place, since reading it again changes nothing and the
            // loop reads as it was written.
            let fixed = end.map_or(true, |e| {
                matches!(
                    self.cur().expr(e).kind,
                    hir::ExprKind::Int(_)
                        | hir::ExprKind::Const(_)
                        | hir::ExprKind::AssocConst { .. }
                )
            });
            let (init, bound) = if fixed {
                (String::new(), hi)
            } else {
                let end_var = self.fresh("end");
                (format!(", {end_var} = {hi}"), end_var)
            };
            self.line(&format!(
                "for ({elem} {name} = {lo}{init}; {name} {cmp} {bound}; ++{name}) {{"
            ));
            self.indent += 1;
            self.loop_body_into(block, label);
            self.indent -= 1;
            self.line("}");
            self.loop_break_label(label);
            return;
        }

        // `indexed()` counts passes (spec §10.4).
        let counter = (shape == hir::ForShape::Indexed).then(|| self.fresh("count"));
        let element_bindings: Vec<Option<LocalId>> = match shape {
            hir::ForShape::Indexed => bindings.iter().skip(1).copied().collect(),
            _ => bindings.to_vec(),
        };
        self.line("{");
        self.indent += 1;
        if let Some(i) = &counter {
            self.line(&format!("size_t {i} = 0;"));
        }
        // `for c in format!(…).chars()`: the `String` lives as long as the loop (T-0178).
        let kept = self.owners_to_keep(subject);
        self.keep_owners(&kept);

        let item = if let Ty::Range(elem) = subject_ty.peeled() {
            // A range held in a variable, or counted with `indexed()`.
            let elem = self.cpp_ty(elem);
            let subject_text = self.expr(subject);
            let r = self.fresh("r");
            let n = self.fresh("n");
            self.line(&format!("auto {r} = {subject_text};"));
            self.line(&format!(
                "for ({elem} {n} = {r}.start; {r}.inclusive ? {n} <= {r}.end : {n} < {r}.end; \
                 ++{n}) {{"
            ));
            n
        } else if let Ty::Named { .. } = subject_ty.peeled() {
            // A user `Iterate`: the loop's own copy (or move) of the iterator, since
            // `advance` mutates it.
            let iterated = subject_ty.peeled().clone();
            let calls = self
                .table
                .prelude_trait_named("Iterate")
                .and_then(|t| self.table.resolve_impl(t, &iterated, "valid", None, None))
                .map(|(idx, map)| {
                    (
                        self.qualify_impl_fn(idx, &map, "valid"),
                        self.qualify_impl_fn(idx, &map, "get"),
                        self.qualify_impl_fn(idx, &map, "advance"),
                    )
                });
            let Some((valid, get, advance)) = calls else {
                self.unsupported(span, "`for` over this type", "owed by M12");
                self.release_kept(&kept);
                self.indent -= 1;
                self.line("}");
                return;
            };
            let subject_text = self.expr(subject);
            let it = self.fresh("it");
            self.line(&format!(
                "for (auto {it} = {subject_text}; {valid}({it}); {advance}({it})) {{"
            ));
            format!("{get}({it})")
        } else {
            // An array or slice, walked in place — or, consuming, moved from. `&xs` is
            // iterated as `xs` itself: a reference already is the sequence.
            let pointer_subject =
                matches!(subject_ty.peeled_refs(), Ty::Ptr { .. } | Ty::OwnPtr { .. });
            let subject_text = match &body.expr(subject).kind {
                hir::ExprKind::Ref { place, .. } => self.expr(*place),
                _ => self.expr(subject),
            };
            let seq = self.fresh("seq");
            self.line(&format!("auto&& {seq} = {subject_text};"));
            let seq_obj = if pointer_subject { format!("::dz::rt::obj({seq})") } else { seq };
            let x = self.fresh("x");
            self.line(&format!("for (auto&& {x} : {seq_obj}) {{"));
            x
        };
        self.release_kept(&kept);
        self.indent += 1;

        // The pass count is taken at the top of each pass, so a `continue` cannot skip it.
        if let (Some(c), Some(Some(l))) = (&counter, bindings.first()) {
            let name = self.names[l.index()].clone();
            let unused = self.unused_attr(l.index());
            self.line(&format!("{unused}size_t {name} = {c}++;"));
        } else if let Some(c) = &counter {
            self.line(&format!("++{c};"));
        }
        let consuming = shape == hir::ForShape::Consuming;
        if shape == hir::ForShape::Tuple {
            let t = self.fresh("t");
            self.line(&format!("auto&& {t} = {item};"));
            for (k, l) in element_bindings.iter().enumerate() {
                if let Some(l) = l {
                    self.for_binding(
                        *l,
                        &format!("{t}{}", tuple_member(k, element_bindings.len())),
                        false,
                    );
                }
            }
        } else if let Some(Some(l)) = element_bindings.first() {
            self.for_binding(*l, &item, consuming);
        }

        self.loop_body_into(block, label);
        self.indent -= 1;
        self.line("}");
        self.indent -= 1;
        self.line("}");
        self.loop_break_label(label);
    }

    /// A loop's body. When a nested loop `continue`s to this one, the body goes in a block of
    /// its own with the label after it: the jump then leaves every body local's scope
    /// rather than skipping past their declarations, which C++ forbids (spec §10.2).
    fn loop_body_into(&mut self, block: BlockId, label: &Option<hir::LoopLabel>) {
        match label {
            Some(l) if l.continues => {
                self.line("{");
                self.indent += 1;
                self.block_into(block, Dest::None);
                self.indent -= 1;
                self.line("}");
                self.line(&format!("{}:;", loop_label_name("continue", l.id)));
            }
            _ => self.block_into(block, Dest::None),
        }
    }

    /// The label a nested loop's `break outer` jumps to, straight after the loop.
    fn loop_break_label(&mut self, label: &Option<hir::LoopLabel>) {
        if let Some(l) = label.as_ref().filter(|l| l.breaks) {
            self.line(&format!("{}:;", loop_label_name("break", l.id)));
        }
    }

    /// Declare one `for` binding from its source. Its type says what it is: a `&T` or
    /// `&mut T` becomes a C++ reference into the element, anything else a copy — or a move,
    /// when the loop consumes what it iterates.
    fn for_binding(&mut self, l: LocalId, source: &str, consuming: bool) {
        let ty = self.cur().local(l).ty.clone();
        let cpp = self.cpp_ty(&ty);
        let name = self.names[l.index()].clone();
        let unused = self.unused_attr(l.index());
        let value = if consuming && !self.table.copyable(&ty) {
            format!("::dz::rt::mv({source})")
        } else {
            source.to_owned()
        };
        self.line(&format!("{unused}{cpp} {name} = {value};"));
    }

    /// `if` / `switch` / a bare block, with its value going to `dest`.
    fn control_flow(&mut self, e: ExprId, dest: Dest<'_>) {
        let body = self.cur();
        match &body.expr(e).kind {
            // `if let x = v` (spec §9.4): the presence test `or` makes, with `x` declared
            // inside the `if` so it exists only where the value does.
            hir::ExprKind::IfLet { binding, operand, then, else_branch } => {
                let operand_ty = body.ty(*operand).clone();
                let name = self.names[binding.index()].clone();
                let unused = self.unused_attr(binding.index());
                // The binding's type says how it holds the value (18.61): a `&T` or `&mut T`
                // refers to it where it lives, anything else is a copy — or, out of an
                // optional the `if let` owns, a move.
                let binding_ty = body.local(*binding).ty.clone();
                let by_ref = matches!(binding_ty, Ty::Ref { .. });
                let binding_cpp = self.cpp_ty(&binding_ty);
                // A handle's guard is a line of the current block; a block of its own ends it
                // with the `if let`, which is as long as the binding can use it (spec §14.5).
                let guarded = matches!(body.expr(*operand).kind, hir::ExprKind::Guarded { .. });
                // `if let &x = make().first()`: what `x` points into lives as long as the
                // `if let`, in the same block of its own (T-0178).
                let kept = self.owners_to_keep(*operand);
                // A value taken out of an optional by a plain binding is named where the
                // optional holds it rather than copied or moved out: the optional is a
                // temporary of this `if let` that nothing else reads, so the two cannot be
                // told apart, and a ray tracer copied 48 bytes of `Hit` for every shape a
                // ray met (T-0222). One that owns something then lives as long as the
                // temporary, so the `if let` gets a block of its own and it still dies where
                // the `if let` ends; and only where a moved-from copy left behind would
                // have dropped unseen (`drops_silently`), as for `let v = f() or return`.
                let in_place = match &operand_ty {
                    Ty::Optional(inner) if !by_ref => {
                        self.copy_is_free(inner) || self.drops_silently(inner)
                    }
                    _ => false,
                };
                let owning = match &operand_ty {
                    Ty::Optional(inner) => in_place && !self.copy_is_free(inner),
                    _ => false,
                };
                let scoped = guarded || !kept.is_empty() || owning;
                if scoped {
                    self.line("{");
                    self.indent += 1;
                }
                self.keep_owners(&kept);
                let v = self.expr(*operand);
                self.release_kept(&kept);
                match operand_ty {
                    Ty::Optional(_) if by_ref => {
                        // Bound to the optional itself when it is a place, so a write through
                        // `&mut v` lands in it; a temporary lives as long as the `if`.
                        let tmp = self.fresh("opt");
                        self.line(&format!("auto&& {tmp} = {v};"));
                        self.line(&format!("if ({tmp}.has) {{"));
                        self.indent += 1;
                        self.line(&format!(
                            "{unused}{binding_cpp} {name} = ::dz::rt::opt_get({tmp});"
                        ));
                    }
                    Ty::Optional(inner) => {
                        let cpp = self.cpp_ty(&inner);
                        let tmp = self.fresh("opt");
                        // A move-only optional is taken, as `or` takes one (spec §9.4).
                        let v = if self.table.copyable(&inner) {
                            v
                        } else {
                            self.moved_out(*operand, v)
                        };
                        self.line(&format!("::dz::rt::Opt<{cpp}> {tmp} = {v};"));
                        self.line(&format!("if ({tmp}.has) {{"));
                        self.indent += 1;
                        let value = if in_place || self.table.copyable(&inner) {
                            format!("::dz::rt::opt_get({tmp})")
                        } else {
                            format!("::dz::rt::mv(::dz::rt::opt_get({tmp}))")
                        };
                        let amp = if in_place { "&" } else { "" };
                        self.line(&format!("{unused}{cpp}{amp} {name} = {value};"));
                    }
                    // A `&T?`: the checker allows a plain binding only for a copyable `T`.
                    Ty::Ref { inner, .. } if matches!(*inner, Ty::Optional(_)) => {
                        let tmp = self.fresh("opt");
                        self.line(&format!("auto&& {tmp} = {v};"));
                        self.line(&format!("if ({tmp}.has) {{"));
                        self.indent += 1;
                        self.line(&format!(
                            "{unused}{binding_cpp} {name} = ::dz::rt::opt_get({tmp});"
                        ));
                    }
                    Ty::Ptr { mutable, inner } | Ty::OwnPtr { mutable, inner } => {
                        let ptr = self.ptr_ty(mutable, &inner);
                        let tmp = self.fresh("ptr");
                        self.line(&format!("{ptr} {tmp} = {v};"));
                        self.line(&format!("if ({tmp} != nullptr) {{"));
                        self.indent += 1;
                        self.line(&format!("{unused}{binding_cpp} {name} = *{tmp};"));
                    }
                    // The checker reported the operand; keep the braces balanced.
                    _ => {
                        self.line("if (false) {");
                        self.indent += 1;
                    }
                }
                self.block_into(*then, dest);
                self.indent -= 1;
                match else_branch {
                    Some(other) => {
                        self.line("} else {");
                        self.indent += 1;
                        self.block_into(*other, dest);
                        self.indent -= 1;
                        self.line("}");
                    }
                    None => self.line("}"),
                }
                if scoped {
                    self.indent -= 1;
                    self.line("}");
                }
            }
            hir::ExprKind::If { cond, then, else_branch } => {
                // §8.3: a condition made only of compile-time queries is decided here and
                // the dead branch is not emitted at all. It must not be: for this `T` it may
                // not even be valid C++ — the copying branch of `Buffer::copy` names a copy
                // constructor that a move-only `T` has deleted.
                if let Some(known) = self.fold_condition(*cond) {
                    let live = if known { Some(*then) } else { *else_branch };
                    if let Some(b) = live {
                        self.line("{");
                        self.indent += 1;
                        self.block_into(b, dest);
                        self.indent -= 1;
                        self.line("}");
                    }
                    return;
                }
                let c = self.expr(*cond);
                self.line(&format!("if ({}) {{", unwrap_parens(&c)));
                self.indent += 1;
                self.block_into(*then, dest);
                self.indent -= 1;
                match else_branch {
                    Some(other) => {
                        self.line("} else {");
                        self.indent += 1;
                        self.block_into(*other, dest);
                        self.indent -= 1;
                        self.line("}");
                    }
                    None => self.line("}"),
                }
            }
            hir::ExprKind::Block(b) => {
                self.line("{");
                self.indent += 1;
                self.block_into(*b, dest);
                self.indent -= 1;
                self.line("}");
            }
            hir::ExprKind::Switch { subject, arms, default } => {
                self.switch(*subject, arms, *default, dest)
            }
            _ => {}
        }
    }

    fn switch(
        &mut self,
        subject: ExprId,
        arms: &[hir::Arm],
        default: Option<BlockId>,
        dest: Dest<'_>,
    ) {
        let body = self.cur();
        let subject_ty = body.ty(subject).peeled().clone();
        // An enum or union is matched by variant; an integer, `char`, `bool` or `str` by
        // the constants in `arm.values` (spec §10.3).
        let named = subject_ty.named().map(|sym| {
            let is_union = matches!(self.table.get(sym), Some(ItemSig::Union { .. }));
            let variants: Vec<String> = match self.table.get(sym) {
                Some(ItemSig::Enum { variants, .. }) | Some(ItemSig::Union { variants, .. }) => {
                    variants.iter().map(|v| sanitize(&v.name)).collect()
                }
                _ => Vec::new(),
            };
            // `cpp_ty`, not `qualify`: a `Maybe<i32>` subject compares against its instance.
            (self.cpp_ty(&subject_ty), is_union, variants)
        });
        if arms.is_empty() {
            let text = self.expr(subject);
            match default {
                Some(d) => {
                    self.line(&format!("(void)({text});"));
                    self.line("{");
                    self.indent += 1;
                    self.block_into(d, dest);
                    self.indent -= 1;
                    self.line("}");
                }
                None => self.line(&format!("(void)({text});")),
            }
            return;
        }

        // An `if` chain rather than a C++ `switch`: inside a C++ `switch`, `break` leaves
        // the switch, while a Dazzle `break` in an arm leaves the enclosing loop — there
        // is no fallthrough to break out of (§10.3). The subject is evaluated once, and
        // held by reference so a payload binding writes into the union itself.
        let subject_var = self.fresh("switch");
        self.line("{");
        self.indent += 1;
        // `switch holder().shape()`: a reference into a temporary, which lives as long as
        // the switch (T-0178).
        let kept = self.owners_to_keep(subject);
        self.keep_owners(&kept);
        let text = self.expr(subject);
        self.release_kept(&kept);
        // `obj` reaches through a pointer or a reference. A value is bound directly, so a
        // temporary — `switch next_state()` — has its lifetime extended rather than being
        // passed through `obj` and left dangling.
        let init = match self.cur().ty(subject) {
            Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Ref { .. } => format!("::dz::rt::obj({text})"),
            _ => text,
        };
        self.line(&format!("auto&& {subject_var} = {init};"));
        for (i, arm) in arms.iter().enumerate() {
            let tests: Vec<String> = match &named {
                Some((owner, is_union, variants)) => arm
                    .variants
                    .iter()
                    .filter_map(|v| variants.get(*v))
                    .map(|name| {
                        // A union compares its generated tag; an enum is the value (§7.5).
                        if *is_union {
                            format!("{subject_var}.kind == {owner}::Kind::{name}")
                        } else {
                            format!("{subject_var} == {owner}::{name}")
                        }
                    })
                    .collect(),
                None => arm
                    .values
                    .iter()
                    .map(|v| {
                        let value = self.expr(*v);
                        format!("{subject_var} == {value}")
                    })
                    .collect(),
            };
            let cond = if tests.is_empty() { "false".to_owned() } else { tests.join(" || ") };
            // The last arm of a union's switch with no `default` is the `else`: the checker
            // proved the arms cover every variant, and a union's tag is only ever set by
            // building one, so testing it again only gave the C++ compiler a branch that
            // cannot be taken, and a path past the chain that ends in `unreachable`. As a
            // test, `raytrace` ran 3% slower on clang++ and g++ (T-0222). Not an enum's: one
            // from C can hold a value none of its variants names (spec §15.2).
            let union_exhaustive = default.is_none() && matches!(named, Some((_, true, _)));
            if i > 0 && i + 1 == arms.len() && union_exhaustive {
                self.line("} else {");
            } else {
                let keyword = if i == 0 { "if" } else { "} else if" };
                self.line(&format!("{keyword} ({cond}) {{"));
            }
            self.indent += 1;
            if let (Some(local), Some(v), Some((_, true, variants))) =
                (arm.binding, arm.variants.first(), &named)
            {
                if let Some(name) = variants.get(*v) {
                    // As a `for` binding: the local's type says copy (`c`), `const&` (`&c`)
                    // or `&` (`&mut c`), and nothing is turned into a reference behind the
                    // user's back (§10.3, 18.43).
                    let binding = self.names[local.index()].clone();
                    let unused = self.unused_attr(local.index());
                    let ty = self.cur().local(local).ty.clone();
                    let cpp = self.cpp_ty(&ty);
                    self.line(&format!("{unused}{cpp} {binding} = {subject_var}.{name};"));
                }
            }
            self.block_into(arm.body, dest);
            self.indent -= 1;
        }
        // Without a `default` the checker proved the arms exhaustive for an enum or union,
        // and a switch on constants simply does nothing when none matches.
        if let Some(d) = default {
            self.line("} else {");
            self.indent += 1;
            self.block_into(d, dest);
            self.indent -= 1;
        }
        self.line("}");
        self.indent -= 1;
        self.line("}");
    }

    // --- expressions -------------------------------------------------------

    /// A place expression, for the left of an assignment. Identical to [`Emitter::expr`]
    /// except that it must not be wrapped in anything that would make it an rvalue.
    fn place_expr(&mut self, e: ExprId) -> String {
        let saved = self.writing.replace(e);
        let place = self.expr(e);
        self.writing = saved;
        place
    }

    /// An expression of Dazzle type `&T` or `^T`, emitted as a C++ `T*`.
    ///
    /// Dazzle's `&T` is a C++ reference, which cannot be reseated, so anything that has to
    /// *store* one — the temporary behind `^T or …` — stores a pointer instead.
    fn ptr_expr(&mut self, e: ExprId) -> String {
        let body = self.cur();
        // A trait object is the same two-word handle as a reference or a pointer, so there
        // is nothing to take the address of (spec §7.6).
        if let Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } = body.ty(e)
        {
            if self.trait_object(inner).is_some()
                && !matches!(body.expr(e).kind, hir::ExprKind::Ref { .. })
            {
                return self.expr(e);
            }
        }
        match &body.expr(e).kind {
            hir::ExprKind::Ref { place, .. } => {
                // `m.get(&k) or &0`, `if c { &xs[0] } else { &7 }`: a reference to a value
                // that is not a place, on one branch of what yields a reference. C++ will
                // not take the address of a literal or a call's result, and a temporary
                // declared on the branch would end with it. The value is held in a slot
                // declared before the whole `or` or `if`, built only on the branch that
                // needs it, and dropped with the enclosing block as a temporary of
                // `Self::expr_node`'s `&` is (T-0138).
                if !self.is_place(*place) {
                    if let Some(&(at, indent)) = self.ref_starts.last() {
                        let ty = self.cpp_ty(body.ty(*place));
                        let slot = self.fresh("held");
                        let pad = "    ".repeat(indent);
                        self.out.insert_str(at, &format!("{pad}::dz::rt::Opt<{ty}> {slot}{{}};\n"));
                        let v = self.expr(*place);
                        self.line(&format!("{slot}.set({v});"));
                        return format!("&({slot}.value)");
                    }
                }
                let p = self.expr(*place);
                format!("&({p})")
            }
            _ => match body.ty(e) {
                Ty::Ptr { .. } | Ty::OwnPtr { .. } => self.expr(e),
                _ => {
                    let v = self.expr(e);
                    format!("&({v})")
                }
            },
        }
    }

    /// A value stored where `target` is the destination's type. A `&T` built by a block, an
    /// `if` or an `or` is held as a C++ reference, which does not become the `T*` a `^T`
    /// destination is; a `&x` written directly is `::dz::rt::addr`, which does (spec §5.2).
    fn stored(&mut self, target: &Ty, e: ExprId) -> String {
        let body = self.cur();
        let hoisted_ref = matches!(body.ty(e), Ty::Ref { .. })
            && !matches!(body.expr(e).kind, hir::ExprKind::Ref { .. });
        if hoisted_ref && matches!(target, Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
            return self.ptr_expr(e);
        }
        // The destination's type is known here, so the proxy need not stay open: a C++
        // overload set of `f(const T*)` and `f(const T&)` would find it ambiguous. A trait
        // object is a handle of its own, built where the proxy converts, so it is left alone.
        if matches!(body.expr(e).kind, hir::ExprKind::Ref { .. }) {
            if let Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } = target
            {
                if self.trait_object(inner).is_none() {
                    let v = self.expr(e);
                    return match target {
                        Ty::Ref { .. } => format!("::dz::rt::as_ref({v})"),
                        _ => format!("::dz::rt::as_ptr({v})"),
                    };
                }
            }
        }
        self.expr(e)
    }

    fn expr(&mut self, e: ExprId) -> String {
        if let Some(local) = self.materialized.get(&e) {
            return local.clone();
        }
        // A temporary a construct keeps is built in its slot, where it stands (T-0178).
        if let Some(slot) = self.kept.remove(&e) {
            let v = self.expr(e);
            self.kept.insert(e, slot.clone());
            return format!("{slot}({v})");
        }
        // A copy placed by the compiler is built where it was placed (T-0140), by its type's
        // placed copy; C++ would copy it on the heap.
        let copy = self
            .placement
            .and_then(|p| p.placed(e))
            .filter(|_| !matches!(self.cur().expr(e).kind, hir::ExprKind::Call { .. }));
        if let Some((_, placed)) = copy {
            let ty = self.cpp_ty(self.cur().ty(e));
            let value = self.expr_node(e);
            let at = self.placement_arg(placed);
            return format!("{ty}(::dz::rt::copy_tag{{}}, {value}, {at})");
        }
        self.expr_node(e)
    }

    /// Elements `from` up to `to` of the tuple `operand` reads, by now of known types (spec
    /// §8.7): each read from the place in turn, and moved unless it is trivially copyable.
    /// The text is the elements joined by `SPREAD_SEP`, which `emit_args` splits into
    /// arguments of their own, and empty for an empty run, which it leaves out.
    fn spread_text(&mut self, operand: ExprId, from: hir::TupleEnd, to: hir::TupleEnd) -> String {
        let body = self.cur();
        let place = match body.expr(operand).kind {
            hir::ExprKind::Move(p) => p,
            _ => operand,
        };
        let parts = match body.ty(place).peeled_refs() {
            Ty::Tuple(parts) => parts.clone(),
            _ => Vec::new(),
        };
        let n = parts.len();
        let (from, to) = (from.index(n), to.index(n).max(from.index(n)));
        let base = self.expr(place);
        // An empty pack passes nothing, and C++ would warn of a parameter or a local that
        // nothing reads: it is read here, ahead of the call, as Dazzle reads it.
        if from == to {
            self.line(&format!("(void)({base});"));
        }
        let elems: Vec<String> = (from..to)
            .map(|i| {
                let x = format!("::dz::rt::obj({base}){}", tuple_member(i, n));
                if self.table.trivially_copyable(&parts[i]) {
                    x
                } else {
                    format!("::dz::rt::mv({x})")
                }
            })
            .collect();
        elems.join(SPREAD_SEP)
    }

    /// [`Self::expr`], for anything but a placed copy.
    fn expr_node(&mut self, e: ExprId) -> String {
        let body = self.cur();
        let node = body.expr(e);
        match &node.kind {
            // The checker reports every error node it makes, and codegen never runs after a
            // reported error, so reaching one here is a compiler bug. It used to become a
            // silent `0`, which is how a checker bug turned into bad C++ (invariant 7).
            hir::ExprKind::Error => {
                self.diags.push(
                    Diagnostic::error(
                        codes::INTERNAL_ERROR,
                        "the compiler lost track of this expression",
                    )
                    .at(self.file, node.span, "no C++ can be generated for this")
                    .with_help(
                        "this is a bug in the Dazzle compiler, not in your code: an earlier \
                         phase produced an error it did not report",
                    ),
                );
                "0".to_owned()
            }

            hir::ExprKind::Int(v) => int_literal(*v, body.ty(e)),
            hir::ExprKind::Float(v) => float_literal(*v, body.ty(e)),
            hir::ExprKind::Bool(b) => b.to_string(),
            hir::ExprKind::Char(c) => format!("U'\\U{:08X}'", *c as u32),
            // A literal typed `cstr` is the C string literal itself (spec §5.3, §18.39).
            hir::ExprKind::Str(s)
                if matches!(body.ty(e), Ty::CStr | Ty::ConstCStr | Ty::RawCStr) =>
            {
                quote_cpp(s)
            }
            hir::ExprKind::Str(s) => match &mut self.constant_text {
                Some((owner, arrays)) => {
                    let var = format!("dz_text__{owner}_{}", arrays.len());
                    // A final zero, as a literal has, which `as cstr` may rely on.
                    let bytes: String = s.bytes().map(|b| format!("{b},")).collect();
                    arrays.push(format!("inline constexpr uint8_t {var}[] = {{{bytes}0}};"));
                    format!("::dz::rt::str({var}, {})", s.len())
                }
                None => format!("::dz::rt::str({}, {})", quote_cpp(s), s.len()),
            },
            // `null` for an `Rc`, `Weak` or `Box` is the handle's default (spec §14.5).
            hir::ExprKind::Null => match body.ty(e).clone() {
                t @ Ty::Named { .. } => format!("{}{{}}", self.cpp_ty(&t)),
                _ => "nullptr".to_owned(),
            },
            hir::ExprKind::NoneOpt => {
                let ty = self.cpp_ty(body.ty(e));
                format!("{ty}()")
            }

            hir::ExprKind::Local(l) => self.names[l.index()].clone(),
            // An imported constant is an enumerator or a macro, whose C++ type is C's — an
            // enum, an `int` — rather than the one its Dazzle context settled (spec §15.2).
            //
            // A pointer or function pointer is reinterpreted instead: Dazzle spells C's
            // `char *` as `int8_t *`, which is `signed char *`, a distinct C++ type that no
            // `static_cast` reaches. A loader's `#define glGetShaderInfoLog
            // glad_glGetShaderInfoLog`, whose last parameter is `GLchar *`, is the case that
            // found it. The two types are the same on every ABI Dazzle targets (spec §15.2).
            hir::ExprKind::Const(sym) if self.is_foreign(*sym) => {
                let ty = body.ty(e);
                let t = self.cpp_ty(ty);
                let cast = match ty {
                    Ty::Ptr { .. } | Ty::Fn { .. } => "reinterpret_cast",
                    _ => "static_cast",
                };
                format!("{cast}<{t}>({})", self.qualify(*sym))
            }
            hir::ExprKind::FnItem { sym, type_args } => {
                let name = if type_args.is_empty() {
                    self.qualify(*sym)
                } else {
                    self.qualify_instance(*sym, type_args)
                };
                self.result_adapter(e, *sym, &name).unwrap_or(name)
            }
            hir::ExprKind::MethodItem { owner, owner_args, name, method_args } => {
                self.method_value(e, *owner, owner_args, name, method_args)
            }
            hir::ExprKind::Const(sym) => self.qualify(*sym),
            hir::ExprKind::Static(sym) if self.static_runs_code(*sym) || self.in_cell(*sym) => {
                format!("{}.get()", self.qualify(*sym))
            }
            hir::ExprKind::Static(sym) => self.qualify(*sym),
            hir::ExprKind::AssocConst { owner, name } => {
                format!("{}::{}()", self.qualify(*owner), sanitize(name))
            }
            hir::ExprKind::Field { base, index } => {
                let name = self.field_name(*base, *index);
                // `Error.location` is a `&SourceLocation` in Dazzle and a pointer into static
                // storage in the shim, so reading it yields the referent (spec §9.2).
                let error =
                    matches!(body.ty(*base).peeled(), Ty::Builtin(dz_hir::ty::BuiltinTy::Error));
                let deref = error && name == "location";
                // A view struct's reference field is a pointer member (`member_ty`), read
                // through here, so it is the C++ reference everything else expects.
                let field_ty = body.ty(e).clone();
                let deref = deref || self.ref_member(&field_ty);
                let b = self.expr(*base);
                // What an error points at is in one of `error(...)`'s four slots, which a
                // newer error may have taken: read through a check (T-0053, spec §9.2).
                // An assignment's target is written, not read, so it goes unchecked.
                let b = if error && name != "code" && self.writing != Some(e) {
                    let at = self.source_location(body.expr(e).span);
                    let message = name == "message";
                    format!("::dz::rt::checked_error(::dz::rt::obj({b}), {message}, {at})")
                } else {
                    b
                };
                if deref {
                    format!("(*::dz::rt::obj({b}).{name})")
                } else {
                    format!("::dz::rt::obj({b}).{name}")
                }
            }
            hir::ExprKind::TupleIndex { base, index } => {
                let n = tuple_len(self.cur().ty(*base));
                let b = self.expr(*base);
                format!("::dz::rt::obj({b}){}", tuple_member(*index, n))
            }
            hir::ExprKind::SliceRange { base, start, end } => {
                let base_ty = self.cur().ty(*base).peeled_refs().clone();
                let slice_ty = self.cpp_ty(body.ty(e));
                let operands: Vec<ExprId> =
                    std::iter::once(*base).chain(*start).chain(*end).collect();
                let mut places = vec![false; operands.len()];
                places[0] = true;
                let mut v = self.ordered_operands(&operands, &places).into_iter();
                let b = v.next().unwrap_or_default();
                let lo = match start {
                    Some(_) => format!("static_cast<size_t>({})", v.next().unwrap_or_default()),
                    None => "0".to_owned(),
                };
                let hi =
                    end.map(|_| format!("static_cast<size_t>({})", v.next().unwrap_or_default()));
                if matches!(base_ty, Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
                    // Unchecked, as indexing a pointer is (spec §5.3).
                    let hi = hi.unwrap_or_else(|| lo.clone());
                    return format!("{slice_ty}(({b}) + {lo}, {hi} - {lo})");
                }
                let loc = self.source_location(node.span);
                let base = self.through(*base, b);
                let hi = hi.unwrap_or_else(|| format!("::dz::rt::len({base})"));
                format!("{slice_ty}(::dz::rt::subslice({base}, {lo}, {hi}, {loc}))")
            }
            hir::ExprKind::Index { base, index } => {
                // Indexing a `^T` is unchecked pointer arithmetic, as in C: a pointer has no
                // length to check against, which is why the checker keeps it apart from
                // arrays and slices.
                let raw_pointer = matches!(
                    self.cur().ty(*base).peeled_refs(),
                    Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. }
                        if !matches!(**inner, Ty::Array { .. } | Ty::Slice { .. })
                );
                let v = self.ordered_operands(&[*base, *index], &[true, false]);
                let (b, i) = (v[0].clone(), v[1].clone());
                if raw_pointer {
                    return format!("({b})[static_cast<size_t>({i})]");
                }
                let loc = self.source_location(node.span);
                {
                    let base = self.through(*base, b);
                    format!("::dz::rt::index({base}, static_cast<size_t>({i}), {loc})")
                }
            }
            hir::ExprKind::Deref(inner) => {
                let is_ref = matches!(body.ty(*inner), Ty::Ref { .. });
                let v = self.expr(*inner);
                // A `&T` read as a `T` (spec §18.35) is a C++ reference already; using it
                // where a value is wanted is the copy.
                if is_ref {
                    v
                } else {
                    format!("(*({v}))")
                }
            }
            // `&x` yields a proxy convertible to both `T&` and `T*` (spec §5.2).
            hir::ExprKind::Ref { place, temporary, .. } => {
                let v = self.expr(*place);
                // `map.get(&5)`: a reference to a value that is not a place refers to a
                // temporary holding it, for the rest of the block — C++ will not take the
                // address of a literal or of a call's result. A formatting macro's argument
                // refers to C++'s own temporary instead, which lives to the end of the
                // statement with everything its evaluation made (spec §12.9).
                let is_place = self.is_place(*place);
                if !is_place && *temporary {
                    let t = self.cpp_ty(body.ty(*place));
                    return format!("::dz::rt::temp_addr<{t}>({v})");
                }
                if !is_place {
                    let tmp = self.fresh("ref");
                    let ty = self.cpp_ty(body.ty(*place));
                    self.line(&format!("{ty} {tmp} = {v};"));
                    return format!("::dz::rt::addr({tmp})");
                }
                format!("::dz::rt::addr({v})")
            }

            hir::ExprKind::Unary { op, operand } => {
                // `i32`'s and `i64`'s smallest values: C++ has no literal for either, since
                // `2147483648` is too big for an `int` and is read as a wider or unsigned type
                // before it is negated (MSVC's C4146, T-0256). One more than it, less one.
                if let (UnaryOp::Neg, Ty::Int(i), Some(k)) =
                    (op, body.ty(e), literal_value(body, *operand))
                {
                    let fits = if int_bits(*i) > 32 { i64::MAX as i128 } else { i32::MAX as i128 };
                    if k == fits + 1 && i.is_signed() {
                        let below = int_literal(k - 1, body.ty(e));
                        return format!("(-{below} - 1)");
                    }
                }
                let o = self.expr(*operand);
                // `-x` overflows for `MIN`, so it is taken from zero in the unsigned type
                // (T-0255). A literal cannot be `MIN`, and `-5` reads as written.
                if let (UnaryOp::Neg, Ty::Int(i), false) =
                    (op, body.ty(e), matches!(body.expr(*operand).kind, hir::ExprKind::Int(_)))
                {
                    if let Some(wide) = wrapping_unsigned(*i) {
                        let t = int_name(*i);
                        let zero = unsigned_literal(0, wide);
                        return format!("static_cast<{t}>({zero} - static_cast<{wide}>({o}))");
                    }
                }
                self.narrow_result(e, format!("{}({o})", unary_op(*op)))
            }
            hir::ExprKind::Binary { op, lhs, rhs } => {
                if *op == BinaryOp::And {
                    if let Some(whole) = self.compares_whole(e) {
                        return whole;
                    }
                }
                // A float divided by a literal zero is an infinity or NaN (IEEE 754, spec
                // §5.1), which `cl.exe` refuses to fold (C2124) where the others do: the
                // division goes through a function, which it does not look into (T-0253).
                if let (BinaryOp::Div, Ty::Float(f)) = (op, body.ty(e)) {
                    if float_zero(body, *rhs) {
                        let t = if *f == FloatTy::F32 { "float" } else { "double" };
                        let v = self.ordered_operands(&[*lhs, *rhs], &[false, false]);
                        return format!("::dz::rt::num::fdiv<{t}>({}, {})", v[0], v[1]);
                    }
                }
                if let Some((t, wide)) = wrapping_op(*op, body.ty(e)) {
                    let k = [literal_value(body, *lhs), literal_value(body, *rhs)];
                    let v = self.ordered_operands(&[*lhs, *rhs], &[false, false]);
                    let [a, b] = [0, 1].map(|n| as_unsigned(&v[n], k[n], wide));
                    return format!("static_cast<{t}>({a} {} {b})", op.as_str());
                }
                if let Some(helper) = self.defined_op(*op, body.ty(e), *rhs) {
                    let t = self.cpp_ty(body.ty(e));
                    let v = self.ordered_operands(&[*lhs, *rhs], &[false, false]);
                    return match helper {
                        "div" | "rem" => {
                            let loc = self.source_location(node.span);
                            format!("::dz::rt::num::{helper}<{t}>({}, {}, {loc})", v[0], v[1])
                        }
                        _ => format!("::dz::rt::num::{helper}<{t}>({}, {})", v[0], v[1]),
                    };
                }
                let text = self.binary(*op, *lhs, *rhs);
                self.narrow_result(e, text)
            }
            hir::ExprKind::Cast { operand, .. } => {
                let t = self.cpp_ty(body.ty(e));
                let v = self.expr(*operand);
                // Out of range, or NaN, a float converted to an integer is undefined in
                // C++; Dazzle saturates, and NaN is 0 (spec §10.6, D-0094 point 5).
                if matches!(body.ty(*operand).peeled(), Ty::Float(_))
                    && matches!(body.ty(e), Ty::Int(_))
                {
                    format!("::dz::rt::num::float_to_int<{t}>({v})")
                } else {
                    format!("::dz::rt::cast<{t}>({v})")
                }
            }
            // A range held as a value (spec §10.4): the shim's `Range<T>`, which a `for` over
            // it then counts through. It takes both ends to have a value to hold.
            hir::ExprKind::Range { start: Some(lo), end: Some(hi), inclusive } => {
                let t = self.cpp_ty(body.ty(e).element().unwrap_or(&Ty::Int(IntTy::I32)));
                let v = self.sequenced_elements(&[*lo, *hi]);
                format!("::dz::rt::Range<{t}>{{{}, {}, {inclusive}}}", v[0], v[1])
            }
            hir::ExprKind::Range { .. } => {
                self.unsupported(
                    node.span,
                    "an open-ended range outside a `for` loop",
                    "owed by M12",
                );
                "{}".to_owned()
            }

            hir::ExprKind::StructLit { ty, fields } => {
                self.struct_literal(*ty, fields, body.ty(e).clone())
            }
            hir::ExprKind::Tuple(parts) => {
                let t = self.cpp_ty(body.ty(e));
                let vs = self.sequenced_elements(parts);
                format!("{t}{{{}}}", tuple_braces(&vs))
            }
            // A run of a tuple's elements passed on, by now of known types (spec §8.7): each
            // read from the place in turn, and moved unless it is trivially copyable. The text
            // is the elements joined by `SPREAD_SEP`, which `emit_args` splits into arguments
            // of their own, and empty for an empty pack, which it leaves out.
            hir::ExprKind::Spread { base: inner, from, to } => self.spread_text(*inner, *from, *to),
            // The rest of a spread whose first node took the tuple: read from the same place.
            hir::ExprKind::SpreadRest { of, from, to } => match body.expr(*of).kind {
                hir::ExprKind::Spread { base, .. } => self.spread_text(base, *from, *to),
                _ => String::new(),
            },
            // A pattern's copies, one per element, as a spread's elements are written.
            hir::ExprKind::Expanded(copies) => {
                let copies = copies.clone();
                copies.iter().map(|c| self.expr(*c)).collect::<Vec<_>>().join(SPREAD_SEP)
            }
            // Monomorphization makes every one of these its copies (spec §8.7).
            hir::ExprKind::Expand { .. } => {
                self.diags.push(
                    Diagnostic::error(codes::INTERNAL_ERROR, "a pattern over a pack reached C++")
                        .at(self.file, node.span, "no C++ can be generated for this pattern")
                        .with_help("this is a bug in the Dazzle compiler, not in your code"),
                );
                String::new()
            }
            hir::ExprKind::TypeQuery { ty, query } => self.type_query(ty, *query),
            hir::ExprKind::Reflect { ty, open } => self.reflect_expr(ty, *open),
            hir::ExprKind::Len(base) => {
                let b = self.expr(*base);
                {
                    let base = self.through(*base, b);
                    format!("::dz::rt::len({base})")
                }
            }
            hir::ExprKind::DataPtr(base) => {
                let b = self.expr(*base);
                {
                    let base = self.through(*base, b);
                    format!("::dz::rt::data({base})")
                }
            }
            // A variadic call with no variadic arguments passes an empty slice (spec §7.2):
            // there is no `Array<T, 0>` to view.
            hir::ExprKind::ArrayLit(parts)
                if parts.is_empty() && matches!(body.ty(e), Ty::Slice { .. }) =>
            {
                format!("{}()", self.cpp_ty(body.ty(e)))
            }
            hir::ExprKind::ArrayLit(parts) => {
                let t = self.cpp_ty(body.ty(e));
                let vs = self.sequenced_elements(parts);
                format!("{t}{{{{{}}}}}", vs.join(", "))
            }
            hir::ExprKind::EnumVariant { owner, index } => {
                let name = self.variant_name(*owner, *index);
                format!("{}::{name}", self.qualify(*owner))
            }
            hir::ExprKind::UnionVariant { owner, index, payload } => {
                self.union_literal(*owner, *index, &payload.clone(), body.ty(e).clone())
            }

            hir::ExprKind::Call { callee, args } => {
                let placed = self.placement.and_then(|p| p.placed(e));
                let text = self.call(e, callee, args, body.ty(e).clone(), node.span, placed);
                // Clearing a field its owner keeps an arena for resets the arena, after the
                // elements are dropped: nothing else in it is alive (T-0120).
                match callee {
                    hir::Callee::Method { recv, name, .. }
                        if name == "clear" && args.is_empty() =>
                    {
                        match self.arena_cleared(*recv) {
                            Some(slot) => format!("({text}, {slot}.reset())"),
                            None => text,
                        }
                    }
                    _ => text,
                }
            }
            hir::ExprKind::Move(inner) => {
                /// Something `take` can reset: a local, or a field of one.
                fn is_place(body: &hir::Body, e: hir::ExprId) -> bool {
                    match &body.expr(e).kind {
                        hir::ExprKind::Local(_) => true,
                        hir::ExprKind::Field { base, .. }
                        | hir::ExprKind::TupleIndex { base, .. } => is_place(body, *base),
                        _ => false,
                    }
                }
                let v = self.expr(*inner);
                if matches!(body.ty(e), Ty::Ref { .. }) {
                    // A reference is not reset by a move — C++ cannot reseat one, and what
                    // it refers to is not the mover's. A generic body moving its `T::Item`
                    // reaches here once the item turns out to be a `&T` (spec §8.5).
                    v
                } else if !self.table.copyable(body.ty(e)) {
                    self.moved_out(*inner, v)
                } else if matches!(body.expr(*inner).kind, hir::ExprKind::Local(_))
                    && !makes_pointers_by_cast(body)
                    && self.drops_silently(body.ty(e))
                {
                    // A local moved out of is never read again: the flow analysis refuses
                    // any use (DZ0401), and ties any reference or pointer to it (DZ0413).
                    // Only its drop and its reassignment still meet it, and the C++ move has
                    // left it harmless to destroy, since a type with a `drop` resets itself
                    // in its move constructor and one without has only such parts. So the
                    // reset §6.4 promises cannot be seen, and is not written: `take` built
                    // a default and assigned it, a switch and a drop for a union, on every
                    // `push(move(v))` of a JSON parse (T-0225). Not for a value with a `drop`
                    // of the program's own (`drops_silently`), whose drop may print, nor where
                    // a pointer made by an explicit cast could read it, which ties do not
                    // follow. A `move` whose value is thrown away still moves: see
                    // `stmt_expr`.
                    format!("::dz::rt::mv({v})")
                } else if is_place(body, *inner) {
                    // A copyable type has no move constructor to do the resetting, so the
                    // shim does it: the source is reset like any other
                    // moved-from value (spec §6.4, §18.33).
                    format!("::dz::rt::take({v})")
                } else {
                    // A temporary leaves nothing behind to reset.
                    v
                }
            }

            hir::ExprKind::Block(_)
            | hir::ExprKind::If { .. }
            | hir::ExprKind::IfLet { .. }
            | hir::ExprKind::Switch { .. } => {
                let ty = body.ty(e).clone();
                if matches!(ty, Ty::Void | Ty::Never | Ty::Error) {
                    self.control_flow(e, Dest::None);
                    return String::new();
                }
                let tmp = self.fresh("val");
                // A reference cannot be declared empty and assigned later, so a block that
                // yields one — `let p: &P = unsafe { &xs^[i] }` — is held as a pointer, as
                // `or` does below.
                if let Ty::Ref { mutable, inner } = &ty {
                    let ptr = self.ptr_ty(*mutable, inner);
                    self.line(&format!("{ptr} {tmp} = nullptr;"));
                    self.ref_starts.push((self.out.len(), self.indent));
                    self.control_flow(e, Dest::Ptr(&tmp));
                    self.ref_starts.pop();
                    return format!("(*{tmp})");
                }
                let cpp = self.cpp_ty(&ty);
                self.line(&format!("{cpp} {tmp}{{}};"));
                let dest = Dest::Var(&tmp);
                self.control_flow(e, dest);
                // The temporary is only a way to get the value out of the statements, so a
                // move-only value leaves it by moving (spec §6.4).
                if self.table.copyable(&ty) {
                    tmp
                } else {
                    format!("::dz::rt::mv({tmp})")
                }
            }
            // The guard is a line of the current C++ block, so it lives until that block
            // ends — past the `or` or `if let` that reads the pointer (spec §14.5).
            hir::ExprKind::Guarded { guard, init, value } => {
                let (guard, init, value) = (*guard, *init, *value);
                let name = self.names[guard.index()].clone();
                // Nothing in the block kills the handle, so its own count keeps the value
                // alive: the guard is the handle itself, bound by reference, and no count
                // changes (T-0002). `dz_flow` only says so for an `Rc` place.
                let handle =
                    match &body.expr(init).kind {
                        hir::ExprKind::Call {
                            callee: hir::Callee::Method { recv, .. }, ..
                        } if self.unguarded.contains(&e) => Some(*recv),
                        _ => None,
                    };
                if let Some(recv) = handle {
                    let v = self.expr(recv);
                    self.line(&format!("auto&& {name} = {v};"));
                    // Still a line the enclosing block must hold, as a guard is.
                    self.guards_made += 1;
                    return self.expr(value);
                }
                let cpp = self.cpp_ty(&body.local(guard).ty.clone());
                let v = self.expr(init);
                self.line(&format!("{cpp} {name} = {v};"));
                self.guards_made += 1;
                self.expr(value)
            }
            hir::ExprKind::Formatted { args, params, body: block } => {
                let (args, params, block) = (args.clone(), params.clone(), *block);
                self.formatted(e, &args, &params, block)
            }
            hir::ExprKind::Or { operand, clause } => {
                let ty = body.ty(e).clone();
                if matches!(ty, Ty::Void | Ty::Never | Ty::Error) {
                    self.or_expr(e, *operand, clause, Dest::None);
                    return String::new();
                }
                if let Some(value) = self.or_in_place(e, *operand, clause, &ty) {
                    return value;
                }
                let cpp = self.cpp_ty(&ty);
                let is_ref = matches!(ty, Ty::Ref { .. });
                let tmp = self.fresh("ok");
                if is_ref {
                    // A reference cannot be reseated, so the result is held as a pointer
                    // of the same writability until the clause has run.
                    let ptr = match &ty {
                        Ty::Ref { mutable, inner } => self.ptr_ty(*mutable, inner),
                        _ => format!("{cpp}*"),
                    };
                    self.line(&format!("{ptr} {tmp} = nullptr;"));
                    self.ref_starts.push((self.out.len(), self.indent));
                    self.or_expr(e, *operand, clause, Dest::Ptr(&tmp));
                    self.ref_starts.pop();
                    format!("(*{tmp})")
                } else {
                    self.line(&format!("{cpp} {tmp}{{}};"));
                    self.or_expr(e, *operand, clause, Dest::Var(&tmp));
                    if self.copy_is_free(&ty) {
                        tmp
                    } else {
                        format!("::dz::rt::mv({tmp})")
                    }
                }
            }

            hir::ExprKind::Return(v) => self.return_expr(*v),
            // To the innermost loop, C++'s own; further out, a jump to the label that
            // loop placed (spec §10.2).
            hir::ExprKind::Break(None) => "break".to_owned(),
            hir::ExprKind::Continue(None) => "continue".to_owned(),
            hir::ExprKind::Break(Some(id)) => format!("goto {}", loop_label_name("break", *id)),
            hir::ExprKind::Continue(Some(id)) => {
                format!("goto {}", loop_label_name("continue", *id))
            }

            hir::ExprKind::Builtin { name, args } => self.builtin(name, args, node.span),
            hir::ExprKind::Intrinsic { name, args } => {
                // `#expr_text(e)` is the source of `e` as written, not its value (§12.7).
                let arg = args.first().map(|a| body.expr(*a).span);
                self.intrinsic(name, node.span, arg)
            }
            hir::ExprKind::DefaultArg(index) => self.default_arg(*index, node.span),
        }
    }

    /// `&&` and `||` short-circuit, so a right operand that needs statements of its own
    /// cannot simply be hoisted — the statements would run unconditionally. It becomes an
    /// `if` instead, which keeps `f() or return` working inside a condition.
    /// An operator on an 8- or 16-bit integer, cast back to that type. C++ promotes both
    /// operands to `int` first, so `250u8 + 10` would be the `int` 260 wherever it is used
    /// before being stored; Dazzle's arithmetic wraps in its own type (spec §5.1, 18.63).
    /// `int` and wider wrap by being done in the unsigned type (`wrapping_unsigned`), and a
    /// comparison is a `bool`.
    fn narrow_result(&self, e: ExprId, text: String) -> String {
        match self.cur().ty(e) {
            Ty::Int(i @ (IntTy::I8 | IntTy::U8 | IntTy::I16 | IntTy::U16)) => {
                format!("static_cast<{}>({text})", int_name(*i))
            }
            _ => text,
        }
    }

    /// The shim's helper for an integer `/`, `%`, `<<` or `>>` whose C++ operator could be
    /// undefined, and `None` where the plain operator is defined: a divisor that is a
    /// literal other than 0 and -1, a count that is a literal below the width, and for `<<`
    /// an unsigned operand. C++ leaves a division by zero, `MIN / -1`, a shift past the
    /// width and a negative value shifted left undefined; Dazzle panics on the first and
    /// wraps the rest (spec §5.1, §11, D-0094 point 5).
    fn defined_op(&self, op: BinaryOp, ty: &Ty, rhs: ExprId) -> Option<&'static str> {
        let Ty::Int(i) = ty else { return None };
        let k = literal_value(self.cur(), rhs);
        match op {
            BinaryOp::Div | BinaryOp::Rem => {
                let plain = k.is_some_and(|k| k != 0 && k != -1);
                (!plain).then_some(if op == BinaryOp::Div { "div" } else { "rem" })
            }
            BinaryOp::Shl | BinaryOp::Shr => {
                let in_range = k.is_some_and(|k| (0..int_bits(*i)).contains(&k));
                let plain = in_range && (op == BinaryOp::Shr || !i.is_signed());
                (!plain).then_some(if op == BinaryOp::Shl { "shl" } else { "shr" })
            }
            _ => None,
        }
    }

    /// `a.x == b.x && a.y == b.y`, where those are all of a struct's fields and they are of
    /// one integer, `bool` or `char` type: one comparison of their bytes, which says the
    /// same, since such fields have no padding between them and no two byte patterns of one
    /// value. Written field by field, g++ compares them one at a time and clang packs two
    /// `u32`s into a vector register first: seven instructions where one does, in the
    /// probe `ecs` makes for every row of a query.
    fn compares_whole(&mut self, e: ExprId) -> Option<String> {
        let body = self.cur();
        let mut leaves = Vec::new();
        conjuncts(body, e, &mut leaves);
        let mut bases: Option<(ExprId, ExprId)> = None;
        let mut compared = Vec::new();
        for leaf in leaves {
            let hir::ExprKind::Binary { op: BinaryOp::Eq, lhs, rhs } = body.expr(leaf).kind else {
                return None;
            };
            let hir::ExprKind::Field { base: a, index } = body.expr(lhs).kind else { return None };
            let hir::ExprKind::Field { base: b, index: other } = body.expr(rhs).kind else {
                return None;
            };
            if index != other || compared.contains(&index) {
                return None;
            }
            compared.push(index);
            match bases {
                None => bases = Some((a, b)),
                Some((x, y)) if same_place(body, a, x) && same_place(body, b, y) => {}
                Some(_) => return None,
            }
        }
        let (a, b) = bases?;
        let ty = body.ty(a).peeled_refs();
        let Ty::Named { sym, args } = ty else { return None };
        if body.ty(b).peeled_refs() != ty {
            return None;
        }
        let s = self.table.struct_sig(*sym)?;
        // A plain struct of the program's own: nothing else is in it, before or between.
        if s.is_union
            || s.opaque
            || s.cpp_owned
            || s.polymorphic
            || s.base.is_some()
            || self.is_foreign(*sym)
            || self.thin_impl(*sym).is_some()
        {
            return None;
        }
        let fields = self.table.field_types(*sym, args, &s.fields);
        let first = fields.first()?.clone();
        let bytes_are_values = matches!(first, Ty::Int(_) | Ty::Bool | Ty::Char);
        if !bytes_are_values || fields.len() != compared.len() || fields.iter().any(|t| *t != first)
        {
            return None;
        }
        // Each is a place, so nothing is run twice or out of order.
        if !is_place(body, a) || !is_place(body, b) {
            return None;
        }
        let count = fields.len();
        let field = self.cpp_ty(&first);
        let (a, b) = (self.expr(a), self.expr(b));
        Some(format!(
            "(::memcmp(&::dz::rt::obj({a}), &::dz::rt::obj({b}), {count} * sizeof({field})) == 0)"
        ))
    }

    fn binary(&mut self, op: BinaryOp, lhs: ExprId, rhs: ExprId) -> String {
        // `x == none` asks whether an optional is empty (spec §9): a test of its flag, since
        // `Opt` has no `==` — and `T` may not have one either. The checker allows no other
        // comparison on an optional.
        if matches!(op, BinaryOp::Eq | BinaryOp::Ne) {
            let body = self.cur();
            let is_none = |x: ExprId| matches!(body.expr(x).kind, hir::ExprKind::NoneOpt);
            let subject = if is_none(rhs) {
                Some(lhs)
            } else if is_none(lhs) {
                Some(rhs)
            } else {
                None
            };
            if let Some(s) = subject {
                let v = self.expr(s);
                let not = if matches!(op, BinaryOp::Eq) { "!" } else { "" };
                return format!("({not}({v}).has)");
            }
            // `wielded == slot`, an optional against a value of what it holds: equal when it
            // holds that value (spec §9.4, D-0132). The checker allows it where the payload
            // compares as the machine does, so C++'s `==` is the comparison.
            let optional = |x: ExprId| matches!(body.ty(x), Ty::Optional(_));
            if optional(lhs) != optional(rhs) {
                let v = self.ordered_operands(&[lhs, rhs], &[false, false]);
                let f = if optional(lhs) { "opt_eq" } else { "eq_opt" };
                let not = if matches!(op, BinaryOp::Ne) { "!" } else { "" };
                return format!("({not}::dz::rt::{f}({}, {}))", v[0], v[1]);
            }
        }
        let sym = match op {
            // `^^` is Dazzle's xor; C++ spells it `^` (spec §2.6).
            BinaryOp::BitXor => "^",
            other => other.as_str(),
        };
        if !matches!(op, BinaryOp::And | BinaryOp::Or) {
            // Left operand first (spec §7.2, 18.49): C++ fixes the order of neither.
            let v = self.ordered_operands(&[lhs, rhs], &[false, false]);
            return format!("({} {sym} {})", v[0], v[1]);
        }
        // `&&` and `||` are ordered by C++ itself; what is left is the right operand's own
        // statements, which must run only when it does.
        let a = self.expr(lhs);
        let (pre, b) = self.capture(|e| e.expr(rhs));
        if !pre.trim().is_empty() {
            let tmp = self.fresh("sc");
            self.line(&format!("bool {tmp} = false;"));
            let (open, other) = match op {
                // `a` is often parenthesised already; doubled parentheses around `==` are
                // what clang warns about as a mistyped assignment.
                BinaryOp::And => (format!("if ({}) {{", unwrap_parens(&a)), "true"),
                _ => (format!("if (!({a})) {{"), "false"),
            };
            let _ = other;
            self.line(&open);
            self.indent += 1;
            self.write_captured(&pre);
            self.line(&format!("{tmp} = {b};"));
            self.indent -= 1;
            self.line("} else {");
            self.indent += 1;
            self.line(&format!("{tmp} = {};", matches!(op, BinaryOp::Or)));
            self.indent -= 1;
            self.line("}");
            return tmp;
        }
        format!("({a} {sym} {b})")
    }

    fn field_name(&mut self, base: ExprId, index: usize) -> String {
        let body = self.cur();
        let unknown = || format!("_{index}");
        match body.ty(base).peeled() {
            Ty::Named { sym, .. } => self
                .table
                .struct_sig(*sym)
                .and_then(|s| s.fields.get(index))
                .map(|f| sanitize(&f.name))
                .unwrap_or_else(unknown),
            Ty::Builtin(b) => {
                b.fields().get(index).map(|(n, _)| (*n).to_owned()).unwrap_or_else(unknown)
            }
            // A `case Circle(c)` binding reaches into the variant's own field list.
            Ty::Variant(sym, v, _) => match self.table.get(*sym) {
                Some(ItemSig::Union { variants, .. }) => variants
                    .get(*v)
                    .and_then(|x| x.fields.get(index))
                    .map(|f| sanitize(&f.name))
                    .unwrap_or_else(unknown),
                _ => unknown(),
            },
            _ => unknown(),
        }
    }

    fn variant_name(&self, owner: SymbolId, index: usize) -> String {
        match self.table.get(owner) {
            Some(ItemSig::Enum { variants, .. }) | Some(ItemSig::Union { variants, .. }) => {
                variants.get(index).map(|v| sanitize(&v.name)).unwrap_or_default()
            }
            _ => String::new(),
        }
    }

    /// `node_ty` is the literal's own type, so `Pair<i32>{…}` names its instance.
    fn struct_literal(&mut self, sym: SymbolId, fields: &[Option<ExprId>], node_ty: Ty) -> String {
        let ty = self.cpp_ty(&node_ty);
        if fields.iter().all(Option::is_none) {
            return format!("{ty}{{}}");
        }
        let order = self.field_list(sym);
        let values = self.literal_fields(fields, |i| order.get(i).map(|f| f.1.clone()), true);
        // A reference field is a pointer member, set to what the reference refers to.
        let values: Vec<(usize, String)> = values
            .into_iter()
            .map(|(i, v)| match order.get(i) {
                Some((_, t)) if self.ref_member(t) => (i, format!("&::dz::rt::as_ref({v})")),
                _ => (i, v),
            })
            .collect();

        // C++20 designated initialisers read far better, but they apply only to
        // aggregates — a type with a constructor or a user special member is not one, and
        // neither is one with a base or a `virtual` method (spec §7.3, 18.32): a base
        // subobject would have to be initialised first, and the field order written here
        // does not account for it.
        let aggregate = self.literal_is_aggregate(sym, &node_ty);
        if self.standard >= 20 && aggregate {
            let mut parts = Vec::new();
            for (i, v) in &values {
                parts.push(format!(".{} = {v}", order[*i].0));
            }
            return format!("{ty}{{ {} }}", parts.join(", "));
        }

        // C++17 has no designated initialisers, but the same types are aggregates there too,
        // built by position: `Vec3{x, y, z}`. A field left out keeps its default only at the
        // end of the list (an empty `{}` in the middle would value-initialise it instead), so
        // the fields written must be the first ones. Not an imported struct, whose C++ members
        // need not be the fields Dazzle sees (spec §15.2), nor an allocator, whose vtable
        // pointer is a member ahead of them (D-0103). The lambda below zeroed the value and
        // then assigned each field, which the C++ compiler did not always see through
        // (T-0222).
        let leading = values.iter().map(|v| v.0).eq(0..values.len());
        let by_position = aggregate && !self.is_foreign(sym) && self.thin_impl(sym).is_none();
        let type_args = match &node_ty {
            Ty::Named { args, .. } => args.clone(),
            _ => Vec::new(),
        };
        // A field left out ahead of a written one whose default runs code is spelled out,
        // so that default is not built just to be assigned over (T-0263).
        let gaps = if by_position && !leading {
            self.aggregate_gap_defaults(sym, &type_args, &values)
        } else {
            None
        };
        if by_position && (leading || gaps.is_some()) {
            let mut parts = gaps.unwrap_or_default();
            for (i, v) in &values {
                // A braced list refuses a narrowing conversion that the assignment allowed:
                // a block whose value is an untyped `0`, in an `f32` field, is an `int32_t`.
                let field = &order[*i].1;
                let written = fields[*i].map(|f| self.cur().ty(f).clone());
                let numeric = matches!(field, Ty::Int(_) | Ty::Float(_));
                if numeric && written.as_ref() != Some(field) {
                    let cpp = self.cpp_ty(field);
                    parts.push((*i, format!("static_cast<{cpp}>({v})")));
                } else {
                    parts.push((*i, v.clone()));
                }
            }
            parts.sort_by_key(|p| p.0);
            let parts: Vec<String> = parts.into_iter().map(|p| p.1).collect();
            return format!("{ty}{{{}}}", parts.join(", "));
        }

        // A type whose defaults run code is built by its `fields_tag` constructor, so a
        // field written here never runs its default first (T-0263). It takes the type's own
        // fields, so a literal writing an inherited one is built as below.
        let inherited = self.table.struct_sig(sym).map_or(0, |s| s.inherited);
        if self.literal_ctor(sym, &type_args) && values.iter().all(|v| v.0 >= inherited) {
            let tys = self
                .table
                .struct_sig(sym)
                .map(|s| self.table.field_types(sym, &type_args, &s.fields))
                .unwrap_or_default();
            let mut parts = vec!["::dz::rt::fields_tag{}".to_owned()];
            for (i, field) in tys.iter().enumerate().skip(inherited) {
                match values.iter().find(|v| v.0 == i) {
                    Some((_, v)) => {
                        let t = self.member_ty(field);
                        parts.push(format!("[&]() -> {t} {{ return {v}; }}"));
                    }
                    None => parts.push("::dz::rt::field_unset{}".to_owned()),
                }
            }
            return format!("{ty}{{{}}}", parts.join(", "));
        }

        // Anything else is built in a lambda, which keeps field defaults working.
        //
        // A field that owns something, at a default that owns nothing and drops silently,
        // moved in from a place, is moved into where it is, over the default, rather than
        // assigned: the assignment destroyed the default first, a call that found it empty,
        // for every `List` and `String` of every record `json` converts (T-0231). Not where
        // the field's declaration gives it a default, which may own something, nor in a
        // struct C++ does not lay out as Dazzle sees it. Not a value a call builds either:
        // built over the field, it took the literal's address into the call, and clang++
        // then kept `words`' `Entry` in memory.
        let sig = self.table.struct_sig(sym);
        let rebuilds = sig.is_some_and(|s| s.ctors.is_empty())
            && !self.is_foreign(sym)
            && self.thin_impl(sym).is_none();
        let tmp = self.fresh("lit");
        // Built where it goes, through the type's `build_tag` constructor, so no named value
        // is moved out and dropped (T-0260). An aggregate has none, since declaring it would
        // end its being one, and the types C++ declares are not this compiler's to give one;
        // neither has a `drop` of its own to run on the value moved from.
        let in_place = !aggregate && !self.is_foreign(sym);
        let mut out = if in_place {
            format!("{ty}{{::dz::rt::build_tag{{}}, [&]({ty}& {tmp}) {{ ")
        } else {
            format!("[&] {{ {ty} {tmp}{{}}; ")
        };
        for (i, v) in &values {
            let (name, field) = &order[*i];
            let rebuild = rebuilds
                && sig.and_then(|s| s.fields.get(*i)).is_some_and(|f| !f.has_default)
                && fields[*i].is_some_and(|f| {
                    self.cur().ty(f) == field
                        && matches!(self.cur().expr(f).kind, hir::ExprKind::Move(_))
                })
                && !self.ref_member(field)
                && self.table.needs_drop(field)
                && self.default_owns_nothing(field);
            if rebuild {
                let fty = self.cpp_ty(field);
                let _ = write!(out, "::new (static_cast<void*>(&{tmp}.{name})) {fty}({v}); ");
            } else {
                let _ = write!(out, "{tmp}.{name} = {v}; ");
            }
        }
        if in_place {
            out.push_str("}}");
        } else {
            let _ = write!(out, "return {tmp}; }}()");
        }
        out
    }

    fn union_literal(
        &mut self,
        owner: SymbolId,
        index: usize,
        payload: &[Option<ExprId>],
        // The literal's own type, so `Maybe<i32>::Some{…}` names its instance.
        node_ty: Ty,
    ) -> String {
        let ty = self.cpp_ty(&node_ty);
        let name = self.variant_name(owner, index);
        // The tag and the payload must be set together, and C++ has nowhere to write two
        // statements inside an expression, so this is the one place a lambda is right:
        // no `return` can appear inside a variant literal's field values.
        let tmp = self.fresh("var");
        // A payload with a destructor or a constructor must be built where it goes, after
        // the first variant's is gone: `become` does both (spec §7.5, 18.52). Plain data
        // needs only the tag set.
        let union_args = match &node_ty {
            Ty::Named { args, .. } => args.clone(),
            _ => Vec::new(),
        };
        let switch_to = if self.table.union_is_trivial(owner, &union_args) {
            // The payload is built at its defaults before the fields written are set: a
            // field left out has its declared default (T-0237), where it was whatever the
            // union's storage held.
            let payload = match self.table.get(owner) {
                Some(ItemSig::Union { variants, .. }) => {
                    variants.get(index).is_some_and(|v| v.carries.is_none())
                }
                _ => false,
            };
            if payload {
                format!("{tmp}.kind = {ty}::Kind::{name}; {tmp}.{name} = {ty}::{name}_t{{}};")
            } else {
                format!("{tmp}.kind = {ty}::Kind::{name};")
            }
        } else {
            format!("{tmp}.become({ty}::Kind::{name});")
        };
        // Built where it goes, through the union's `build_tag` constructor, and not returned
        // from a lambda as a named value, which C++ need not elide: the moved-from value's
        // `drop` then ran (T-0260). The statements of `body` run on the union `tmp` once it is
        // built from `from`, its first variant at its defaults when that is empty.
        let build = |from: &str, body: &str| {
            format!("{ty}{{::dz::rt::build_tag{{}}, [&]({ty}& {tmp}) {{ {body}}}{from}}}")
        };
        let no_payload = format!(", ::dz::rt::no_payload{{}}, {ty}::Kind::{name}");
        let mut out = format!("{switch_to} ");
        let carries = match self.table.get(owner) {
            Some(ItemSig::Union { variants, .. }) => variants.get(index).and_then(|v| v.carries),
            _ => None,
        };
        // A carried struct is built whole, so its field defaults run: the union's own
        // constructor built only its first member, and this one may not be that.
        let in_place = self.union_builds_in_place(owner, &union_args);
        if let Some(carried) = carries {
            let value = self.struct_literal(carried, payload, Ty::plain(carried));
            if in_place {
                return build(
                    &no_payload,
                    &format!(
                        "::new (static_cast<void*>(&{tmp}.{name})) decltype({tmp}.{name})({value}); "
                    ),
                );
            }
            let _ = write!(out, "{tmp}.{name} = {value}; ");
            return build("", &out);
        }
        let fields = match self.table.get(owner) {
            Some(ItemSig::Union { variants, .. }) => variants
                .get(index)
                .map(|v| v.fields.iter().map(|f| sanitize(&f.name)).collect::<Vec<_>>())
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        // A payload with a destructor is built in place, all its fields at once, by
        // position: `become` built it empty and each field was then assigned a temporary,
        // which was dropped empty, a `Box` each in a parser's `Binary` (T-0231). As for a
        // struct literal, only where the fields written are the first ones, so the rest keep
        // their defaults. Also any payload whose defaults run code, so that a field written
        // here does not run its default first (T-0263); a field left out ahead of a written
        // one then has its default spelled here.
        if in_place || !self.table.union_is_trivial(owner, &union_args) {
            let types = match self.table.get(owner) {
                Some(ItemSig::Union { variants, .. }) => variants
                    .get(index)
                    .map(|v| self.table.payload_types(owner, &union_args, v))
                    .unwrap_or_default(),
                _ => Vec::new(),
            };
            let given: Vec<usize> =
                payload.iter().enumerate().filter(|(_, p)| p.is_some()).map(|(i, _)| i).collect();
            let leading = given.iter().copied().eq(0..given.len());
            if leading || (in_place && union_args.is_empty()) {
                let values = self.literal_fields(payload, |_| None, true);
                let mut parts = Vec::new();
                for gap in (0..given.last().map_or(0, |l| l + 1)).filter(|i| !given.contains(i)) {
                    let field = types.get(gap).cloned().unwrap_or(Ty::Error);
                    let cpp = self.cpp_ty(&field);
                    let default = BodyOwner::PayloadDefault { owner, variant: index, index: gap };
                    let text = match self.default_value(&default) {
                        Some(d) => format!("static_cast<{cpp}>({d})"),
                        None => format!("::dz::rt::value_init<{cpp}>()"),
                    };
                    parts.push((gap, text));
                }
                for (i, v) in values {
                    // Braces refuse a narrowing the assignment allowed (`struct_literal`).
                    let field = types.get(i).cloned().unwrap_or(Ty::Error);
                    let written = payload[i].map(|p| self.cur().ty(p).clone());
                    if matches!(field, Ty::Int(_) | Ty::Float(_))
                        && written.as_ref() != Some(&field)
                    {
                        let cpp = self.cpp_ty(&field);
                        parts.push((i, format!("static_cast<{cpp}>({v})")));
                    } else {
                        parts.push((i, v));
                    }
                }
                parts.sort_by_key(|p| p.0);
                let parts: Vec<String> = parts.into_iter().map(|p| p.1).collect();
                return build(
                    &no_payload,
                    &format!(
                        "::new (static_cast<void*>(&{tmp}.{name})) {ty}::{name}_t{{{}}}; ",
                        parts.join(", ")
                    ),
                );
            }
        }
        for (i, text) in self.literal_fields(payload, |_| None, true) {
            let Some(f) = fields.get(i) else { continue };
            let _ = write!(out, "{tmp}.{name}.{f} = {text}; ");
        }
        build("", &out)
    }

    /// A literal's field values, in declaration order, each with its field's index — but
    /// **evaluated in the order they are written** (spec §7.2, 18.49). The HIR holds fields
    /// in declaration order, which is what C++ must build them in; `Point{y: f(), x: g()}`
    /// still runs `f()` first, found from where each value sits in the source.
    fn literal_fields(
        &mut self,
        fields: &[Option<ExprId>],
        target: impl Fn(usize) -> Option<Ty>,
        consume: bool,
    ) -> Vec<(usize, String)> {
        let body = self.cur();
        let mut written: Vec<(usize, ExprId)> =
            fields.iter().enumerate().filter_map(|(i, f)| Some((i, (*f)?))).collect();
        let declared: Vec<usize> = written.iter().map(|w| w.0).collect();
        written.sort_by_key(|(_, f)| body.expr(*f).span.start);
        let in_declared_order = written.iter().map(|w| w.0).eq(declared.iter().copied());
        let mut captured =
            self.capture_each(written.iter().map(|&(i, f)| (f, target(i))).collect(), consume);
        // C++ builds the fields in declaration order; where that is also the written order,
        // only hoisted statements can put a value out of turn.
        captured.sequenced = in_declared_order;
        let values = self.emit_args(captured);
        let mut out: Vec<(usize, String)> = written.iter().map(|w| w.0).zip(values).collect();
        out.sort_by_key(|(i, _)| *i);
        out
    }

    /// `node_ty` is the call's own type, which is what says *which* instance a generic
    /// struct's constructor builds. `placed` is where the analysis placed the call: its
    /// allocator parameter's index, not counting a receiver, and the region or result
    /// placement passed there in place of the default (spec §14.6, T-0117). A call to a
    /// result function passes one past its last parameter, the heap if nothing better.
    fn call(
        &mut self,
        id: ExprId,
        callee: &hir::Callee,
        args: &[ExprId],
        node_ty: Ty,
        span: Span,
        placed: Option<(usize, Placed)>,
    ) -> String {
        // This call's alone: a call among its arguments evaluates its own as ever.
        let hold = std::mem::take(&mut self.hold_args);
        if let hir::Callee::Method { recv, owner, name, .. } = callee {
            if let Some(native) = self.native_trait_call(*recv, *owner, name, args) {
                return native;
            }
        }
        if let Some(viewed) = self.view_call(callee, args, span) {
            return viewed;
        }
        let defaults = self.callee_defaults(callee, args, &node_ty);
        // The receiver, or the function value, is evaluated first (spec §7.2, 18.49). C++17
        // already sequences a call's postfix expression before its arguments, so this only
        // has to protect it from an argument's hoisted statements, or — for a trait method,
        // where it becomes an argument itself — from an argument's side effects.
        let head = match callee {
            hir::Callee::Method { recv, .. } | hir::Callee::BaseMethod { recv, .. } => Some(*recv),
            hir::Callee::Value(v) => Some(*v),
            _ => None,
        };
        let head_text = head.map(|h| self.expr(h));
        // An imported function may want a C type Dazzle spells differently — `char *`
        // against `int8_t *` — so the crossing is cast, in both directions (spec §15.2).
        let imported = match callee {
            hir::Callee::Fn { sym, .. } if self.is_foreign(*sym) => match self.table.get(*sym) {
                Some(ItemSig::Fn(sig)) => Some(sig.clone()),
                _ => None,
            },
            // A member function of an imported C++ class crosses the same boundary as a
            // free one, and wants the same casts (spec §15.2). The call node carries the
            // name; for a name with several methods, the checker recorded which one the call
            // reached, so its casts are that overload's own (T-0017).
            hir::Callee::Method { owner, name, .. } if self.is_foreign(*owner) => {
                match self.table.struct_sig(*owner) {
                    Some(s) => match (self.cur().method_key(id), s.overloads.get(name)) {
                        (Some(key), _) => s.methods.get(key).cloned(),
                        (None, Some(keys)) if keys.len() == 1 => s.methods.get(&keys[0]).cloned(),
                        _ => None,
                    },
                    None => None,
                }
            }
            hir::Callee::Ctor { owner, index } if self.is_foreign(*owner) => {
                self.table.struct_sig(*owner).and_then(|s| s.ctors.get(*index)).cloned()
            }
            _ => None,
        };
        self.callees.push(defaults.clone());
        // A pack parameter's tuple is passed as its elements, one C++ argument each (spec
        // §8.7): the callee builds the tuple. `shift` is how many more arguments C++ sees
        // after it than Dazzle does.
        let pack = self.pack_arg(callee, &node_ty).and_then(|i| {
            match &self.cur().expr(*args.get(i)?).kind {
                hir::ExprKind::Tuple(elems) => Some((i, elems.clone())),
                _ => None,
            }
        });
        let (passed, shift): (Vec<ExprId>, Option<(usize, isize)>) = match pack {
            Some((i, elems)) => {
                let n = elems.len() as isize - 1;
                let mut v = args[..i].to_vec();
                v.extend(elems);
                v.extend_from_slice(&args[i + 1..]);
                (v, Some((i, n)))
            }
            None => (args.to_vec(), None),
        };
        // An imported function's arguments are rendered for its parameters' types, so a
        // `&x` is the pointer or the reference the header asked for, never a proxy a C++
        // overload set could read both ways (see [`Emitter::stored`]).
        let captured = match &imported {
            Some(sig) => self.capture_each(
                args.iter()
                    .enumerate()
                    .map(|(i, &a)| (a, sig.params.get(i).map(|p| p.ty.clone())))
                    .collect(),
                true,
            ),
            None => self.capture_args(&passed, true),
        };
        let mut captured = captured;
        captured.hold = hold;
        self.callees.pop();
        let head_text = match (head, head_text) {
            (Some(h), Some(text)) if hold || (captured.any_effects() && !self.fixed_place(h)) => {
                let tmp = self.fresh("recv");
                self.line(&format!("auto&& {tmp} = {text};"));
                Some(tmp)
            }
            (_, text) => text,
        };
        let recv_text = || head_text.clone().expect("a method call has a receiver");

        // A trait's method is an implementation's free function, and the receiver its
        // first argument (spec §7.6).
        let mut recv_arg: Option<String> = None;
        let target = match callee {
            hir::Callee::Fn { sym, type_args } if !type_args.is_empty() => {
                self.qualify_instance(*sym, type_args)
            }
            hir::Callee::Fn { sym, .. } => self.qualify(*sym),
            // A generic method's instance is a free function (spec §8.4).
            hir::Callee::Assoc { owner, type_args, name, method_args }
                if !method_args.is_empty() =>
            {
                self.qualify_method_instance(*owner, type_args, name, method_args)
            }
            // A C++ `static` member function (spec §7.3).
            hir::Callee::Assoc { owner, type_args, name, .. } => {
                let ty = if type_args.is_empty() {
                    self.qualify(*owner)
                } else {
                    self.qualify_instance(*owner, type_args)
                };
                format!("{ty}::{}", sanitize(name))
            }
            hir::Callee::Ctor { owner, .. } => match &node_ty {
                Ty::Named { args, .. } if !args.is_empty() => self.qualify_instance(*owner, args),
                _ => self.qualify(*owner),
            },
            // `UiElement::draw(self)` is C++'s `recv.UiElement::draw()`, which is exactly
            // the qualified call that suppresses virtual dispatch (spec §7.3, 18.32).
            hir::Callee::BaseMethod { recv, owner, name } => {
                let base_args = match self.cur().ty(*recv).peeled() {
                    Ty::Named { sym, args } => self.table.args_as(*sym, args, *owner),
                    _ => Vec::new(),
                };
                let base = if base_args.is_empty() {
                    self.qualify(*owner)
                } else {
                    self.qualify_instance(*owner, &base_args)
                };
                let r = recv_text();
                format!("::dz::rt::obj({r}).{base}::{}", sanitize(name))
            }
            // A trait's generic method reaches one implementation's instance, a free function
            // taking the receiver first (D-0108).
            hir::Callee::Method { recv, owner, name, method_args }
                if !method_args.is_empty()
                    && self.res.symbol(*owner).kind == dz_resolve::SymbolKind::Trait =>
            {
                let recv_ty = self.cur().ty(*recv).peeled().clone();
                let arg = args.first().map(|a| self.cur().ty(*a).clone());
                let (idx, map) = self
                    .table
                    .resolve_impl(*owner, &recv_ty, name, arg.as_ref(), Some(&node_ty))
                    .expect("a generic trait method is called on a type that implements it");
                recv_arg = Some(format!("::dz::rt::obj({})", recv_text()));
                let fname = self.impl_method_instance_name(idx, &map, name, method_args);
                let home = self.table.impls()[idx].module;
                if home == self.module {
                    fname
                } else {
                    format!("{}::{fname}", qualified_namespace(&self.ws.module(home).name))
                }
            }
            // The receiver becomes the first argument, as for an implementation's function.
            hir::Callee::Method { recv, owner, name, method_args } if !method_args.is_empty() => {
                let owner_args = match self.cur().ty(*recv).peeled() {
                    Ty::Named { sym, args } if sym == owner => args.clone(),
                    _ => Vec::new(),
                };
                recv_arg = Some(format!("::dz::rt::obj({})", recv_text()));
                self.qualify_method_instance(*owner, &owner_args, name, method_args)
            }
            hir::Callee::Method { recv, owner, name, .. } => {
                let target = self.impl_target(*recv, *owner, name, args, &node_ty);
                // A value of the machine's own kinds is passed as it is: `obj` would reach
                // through a `cstr`, a `const char*` to C++, to its first character, and its
                // reference parameter cannot bind a C bit-field, which a `const&` can.
                let primitive = matches!(
                    self.cur().ty(*recv),
                    Ty::CStr
                        | Ty::ConstCStr
                        | Ty::RawCStr
                        | Ty::Str
                        | Ty::ConstStr
                        | Ty::Int(_)
                        | Ty::Float(_)
                        | Ty::Bool
                        | Ty::Char
                );
                // A writable slice made for the call, `m[..].get_mut(i)` or an array's own
                // `m.get_mut(i)`, cannot bind the `&mut self` its implementation takes, as
                // `obj` gives it; it is the call's own view, so it is passed as one.
                let view = matches!(self.cur().ty(*recv), Ty::Slice { mutable: true, .. });
                let r = recv_text();
                match target {
                    Some(f) if primitive => {
                        recv_arg = Some(r);
                        f
                    }
                    Some(f) if view => {
                        recv_arg = Some(format!("::dz::rt::view_arg({r})"));
                        f
                    }
                    Some(f) => {
                        recv_arg = Some(format!("::dz::rt::obj({r})"));
                        f
                    }
                    None => format!("::dz::rt::obj({r}).{}", sanitize(name)),
                }
            }
            // `Kind::from_value(n)`: an enum's `Enum` has no implementation, only the
            // functions written after the enum, chosen by a null pointer to it (D-0130).
            hir::Callee::TraitFn { trait_sym, self_ty, name, .. }
                if self.table.is_dazzle_enum(self_ty)
                    && self.table.prelude_names_of(*trait_sym) == Some("Enum") =>
            {
                let ty = self.cpp_ty(self_ty);
                recv_arg = Some(format!("static_cast<const {ty}*>(nullptr)"));
                format!("dz_enum_{name}")
            }
            // `T::zero()`: the implementation for the type, now concrete, which is a free
            // function as an implementation's method is, with no receiver (spec §7.6).
            hir::Callee::TraitFn { trait_sym, self_ty, name, method_args } => {
                let arg = args.first().map(|a| self.cur().ty(*a).clone());
                let (idx, map) = self
                    .table
                    .resolve_impl(*trait_sym, self_ty, name, arg.as_ref(), Some(&node_ty))
                    .expect("a trait's function is called on a type that implements it");
                if method_args.is_empty() {
                    self.qualify_impl_fn(idx, &map, name)
                } else {
                    let fname = self.impl_method_instance_name(idx, &map, name, method_args);
                    let home = self.table.impls()[idx].module;
                    if home == self.module {
                        fname
                    } else {
                        format!("{}::{fname}", qualified_namespace(&self.ws.module(home).name))
                    }
                }
            }
            hir::Callee::Value(_) => format!("({})", recv_text()),
        };
        let rendered_receiver = recv_arg.is_some();
        let mut rendered: Vec<String> = recv_arg.into_iter().collect();
        for (i, v) in self.emit_args(captured).into_iter().enumerate() {
            let cast =
                imported.as_ref().and_then(|s| s.params.get(i)).and_then(|p| p.c_cast.clone());
            rendered.push(match cast {
                Some(c) => format!("({c})({v})"),
                None => v,
            });
        }
        // Every argument the call leaves out is written here, never left to a C++ default:
        // one there is read where the function is declared, so it could not name what is
        // declared after it, nor a type not yet complete, and `#location` would be C++'s
        // idea of the caller (spec §7.2, §12.7; T-0039, T-0047, T-0058).
        for d in defaults.iter().skip(args.len()) {
            let Some((body, default)) = *d else { break };
            let v = self.render_default(body, default, span);
            // On this thread too, with the arguments written.
            let v = if hold {
                let tmp = self.fresh("arg");
                self.line(&format!("auto&& {tmp} = {v};"));
                format!("static_cast<decltype({tmp})>({tmp})")
            } else {
                v
            };
            rendered.push(v);
        }
        if self.call_takes_result(callee) {
            let arg = match placed {
                Some((_, at)) => self.placement_arg(at),
                None => self.heap_placement(),
            };
            rendered.push(arg);
        } else if let Some((index, at)) = placed {
            let receiver = usize::from(rendered_receiver);
            let index = match shift {
                Some((i, n)) if index > i => index.saturating_add_signed(n),
                _ => index,
            };
            if index + receiver < rendered.len() {
                let arg = self.placement_arg(at);
                rendered[index + receiver] = arg;
            }
        }
        // A variadic function of `printf`'s kind takes its text after a `"%s"` format, so a
        // `%` in the text is printed rather than read as a specifier (spec §15.2, T-0008).
        if let hir::Callee::Fn { sym, .. } = callee {
            if self.table.printf_fns.contains(sym) && !rendered.is_empty() {
                rendered.insert(rendered.len() - 1, "\"%s\"".to_owned());
            }
        }
        let call = format!("{target}({})", rendered.join(", "));
        match imported {
            Some(sig) if sig.ret_cast => {
                let t = self.cpp_ty(&node_ty);
                format!("({t})({call})")
            }
            _ => call,
        }
    }

    // --- argument order (spec §7.2, 18.49) -----------------------------------
    //
    // Dazzle evaluates arguments left to right; C++ leaves the order unspecified, and g++ and
    // clang++ targeting Windows both go right to left. Two things can make the order show:
    // an argument's side effects, and an argument's hoisted statements — an `or` clause or a
    // block value writes its work *before* the statement, ahead of every argument to its
    // left. So each argument is rendered on its own first, and then written out in order:
    // its hoisted statements, and — only where an earlier argument could see a later one's
    // effects, or the other way round — its value bound to a temporary. A call whose
    // arguments are plain reads, or that has one argument with effects and nothing else
    // that could observe them, comes out exactly as it did before.

    /// Render every argument without writing anything yet.
    fn capture_args(&mut self, args: &[ExprId], consume: bool) -> CapturedArgs {
        self.capture_each(args.iter().map(|&a| (a, None)).collect(), consume)
    }

    /// Operands C++ gives no order — `a() + b()`, `xs[i()]` — evaluated left to right
    /// (spec §7.2, 18.49). `places` marks the ones that are the place itself rather than a
    /// value, such as an indexed container: held by reference, not copied, if they must be
    /// held at all. An arithmetic operand is a value, so a later operand's effect must not
    /// show through it.
    fn ordered_operands(&mut self, operands: &[ExprId], places: &[bool]) -> Vec<String> {
        let mut captured = self.capture_args(operands, false);
        for (a, &place) in captured.args.iter_mut().zip(places) {
            a.place = place;
        }
        self.emit_args(captured)
    }

    /// Elements C++ already evaluates in order — a braced initialiser's — so only what
    /// they hoist can run out of turn (spec §7.2, 18.49).
    fn sequenced_elements(&mut self, elements: &[ExprId]) -> Vec<String> {
        let mut captured = self.capture_args(elements, false);
        captured.sequenced = true;
        self.emit_args(captured)
    }

    /// Each argument with, where it is stored into a declared type, that type — which
    /// decides how a `&T` built by a block is held (see [`Emitter::stored`]).
    fn capture_each(&mut self, args: Vec<(ExprId, Option<Ty>)>, consume: bool) -> CapturedArgs {
        let mut out = CapturedArgs::default();
        for (a, target) in args {
            let (pre, v) = self.capture(|e| match &target {
                Some(t) => e.stored(t, a),
                None => e.expr(a),
            });
            // A move-only value is handed over; a copyable one is copied by C++ itself. A
            // spread hands over each of its elements already.
            let spread = matches!(
                self.cur().expr(a).kind,
                hir::ExprKind::Spread { .. }
                    | hir::ExprKind::SpreadRest { .. }
                    | hir::ExprKind::Expanded(_)
            );
            let v = if consume && !spread && !self.table.copyable(self.cur().ty(a)) {
                format!("::dz::rt::mv({v})")
            } else {
                v
            };
            let effects = !pre.trim().is_empty() || self.has_effects(a);
            let stable = !effects && self.order_stable(a);
            out.args.push(CapturedArg {
                id: a,
                pre,
                value: v,
                effects,
                stable,
                place: false,
                target,
                consume,
            });
        }
        out
    }

    /// Write the captured arguments' hoisted work in order, binding a value to a temporary
    /// where the order could otherwise be observed, and return what each argument is.
    fn emit_args(&mut self, captured: CapturedArgs) -> Vec<String> {
        let args = &captured.args;
        let mut out = Vec::with_capacity(args.len());
        for (i, a) in args.iter().enumerate() {
            // A spread is several reads of one place, which nothing later can change: it is
            // never held in a temporary, which would hold only its first element, and an
            // empty pack's leaves no argument at all (spec §8.7).
            if matches!(
                self.cur().expr(a.id).kind,
                hir::ExprKind::Spread { .. }
                    | hir::ExprKind::SpreadRest { .. }
                    | hir::ExprKind::Expanded(_)
            ) {
                self.write_captured(&a.pre);
                out.extend(a.value.split(SPREAD_SEP).filter(|v| !v.is_empty()).map(str::to_owned));
                continue;
            }
            let later = &args[i + 1..];
            let observable = if captured.hold {
                true
            } else if captured.sequenced {
                !a.stable && later.iter().any(|b| !b.pre.trim().is_empty())
            } else {
                later.iter().any(|b| (a.effects && !b.stable) || (!a.stable && b.effects))
            };
            if !observable {
                self.write_captured(&a.pre);
                out.push(a.value.clone());
                continue;
            }
            let tmp = self.fresh("arg");
            // A reference to C++'s own temporary cannot outlive the statement that made it,
            // so where it must be held, the value it refers to is held instead.
            let (id, held) = match self.temporary_ref(a.id) {
                Some(place) => (place, true),
                None => (a.id, false),
            };
            let ty = self.cur().ty(id).clone();
            // A view — `make_name().as_str()` — bound to a statement of its own would outlive
            // the temporary it looks into, which C++ destroys at the end of that statement.
            // So each owning temporary inside it is evaluated into a local first, in order,
            // and the view is taken from that. `stmt` puts the statement in a scope of its
            // own, so the local is dropped when the statement ends, as the temporary was.
            let owners = if !a.place && self.borrows(&ty) {
                self.owning_temporaries(id)
            } else {
                Vec::new()
            };
            let value = if owners.is_empty() && held {
                let (pre, v) = self.capture(|e| e.expr(id));
                self.write_captured(&pre);
                v
            } else if owners.is_empty() {
                self.write_captured(&a.pre);
                a.value.clone()
            } else {
                for owner in &owners {
                    let (pre, v) = self.capture(|e| e.expr(*owner));
                    self.write_captured(&pre);
                    let local = self.fresh("owner");
                    self.line(&format!("auto {local} = {v};"));
                    self.materialized.insert(*owner, local);
                    self.owners_made += 1;
                }
                let (pre, v) = self.capture(|e| match &a.target {
                    Some(t) if !held => e.stored(t, id),
                    _ => e.expr(id),
                });
                for owner in &owners {
                    self.materialized.remove(owner);
                }
                self.write_captured(&pre);
                if a.consume && !self.table.copyable(&ty) {
                    format!("::dz::rt::mv({v})")
                } else {
                    v
                }
            };
            let a = &CapturedArg { value, ..CapturedArg::clone_shape(a) };
            if held {
                let t = self.cpp_ty(&ty);
                self.line(&format!("{t} {tmp} = {};", a.value));
                out.push(format!("::dz::rt::addr({tmp})"));
                continue;
            }
            if a.place {
                // `construct(dst, move_out(src))` and `xs[i()]` work on the place itself:
                // bound as it is, and forwarded as the lvalue or rvalue it was.
                self.line(&format!("auto&& {tmp} = {};", a.value));
                out.push(format!("static_cast<decltype({tmp})>({tmp})"));
            } else if matches!(ty, Ty::Ref { .. }) {
                // A reference is evaluated once it names its referent; what the referent
                // holds may still change, as it would in any language.
                self.line(&format!("auto&& {tmp} = {};", a.value));
                out.push(tmp);
            } else {
                let t = self.cpp_ty(&ty);
                self.line(&format!("{t} {tmp} = {};", a.value));
                // The temporary is never read again, so it is handed over, not copied.
                out.push(format!("::dz::rt::mv({tmp})"));
            }
        }
        out
    }

    /// Whether `&` of `e` can take its address where it is: a place, or a reference.
    fn is_place(&self, e: ExprId) -> bool {
        let body = self.cur();
        if matches!(body.ty(e), Ty::Ref { .. }) {
            return true;
        }
        match body.expr(e).kind {
            hir::ExprKind::Local(_) | hir::ExprKind::Static(_) | hir::ExprKind::Deref(_) => true,
            // A field or element is only as lasting as what holds it: `v.lerp(w, t).x` is a
            // member of a temporary, which dies with its statement. Taken for a place, its
            // address was hoisted out of a formatting call's arguments and read after that,
            // which printed garbage under g++ with optimisation (spec §12.9).
            hir::ExprKind::Field { base, .. }
            | hir::ExprKind::TupleIndex { base, .. }
            | hir::ExprKind::Index { base, .. } => self.reaches_owned(base),
            _ => false,
        }
    }

    /// Does `e` reach memory that outlives the expression: a place, or something seen
    /// through a reference, pointer or slice, which another value owns?
    fn reaches_owned(&self, e: ExprId) -> bool {
        let ty = self.cur().ty(e);
        matches!(ty, Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Slice { .. } | Ty::Str)
            || self.is_place(e)
    }

    /// A formatting macro's invocation (spec §12.9, D-0080), as a lambda called on the spot.
    /// Its arguments are the call's, evaluated in order as any call's are, and they live,
    /// with every temporary their evaluation made, until the body has written them — which
    /// a sequence of statements would not give, since each ends its own temporaries.
    fn formatted(
        &mut self,
        e: ExprId,
        args: &[ExprId],
        params: &[LocalId],
        block: BlockId,
    ) -> String {
        let captured = self.capture_args(args, false);
        let values = self.emit_args(captured);
        let mut list = Vec::with_capacity(params.len());
        for p in params {
            let ty = self.cur().local(*p).ty.clone();
            list.push(format!("{} {}", self.cpp_ty(&ty), self.names[p.index()]));
        }
        let valued = !matches!(self.cur().ty(e), Ty::Void | Ty::Never | Ty::Error);
        let line = self.last_line;
        let (text, ()) = self.capture(|em| {
            let stmts = em.cur().block(block).stmts.clone();
            for (i, s) in stmts.iter().enumerate() {
                if let (true, hir::StmtKind::Expr(v)) = (valued, &em.cur().stmt(*s).kind) {
                    if i + 1 == stmts.len() {
                        let v = em.expr(*v);
                        em.line(&format!("return {v};"));
                        continue;
                    }
                }
                em.stmt(*s);
            }
        });
        let pad = "    ".repeat(self.indent + 1);
        let mut s = format!("[&]({}) {{\n", list.join(", "));
        for l in text.lines() {
            // A `#line` directive must start its line.
            if !l.starts_with("#line ") {
                s.push_str(&pad);
            }
            s.push_str(l);
            s.push('\n');
        }
        // The arguments after the body are on the invocation's line again, which is the
        // line a `#location` default among them reads (spec §12.7). The body's own lines
        // each restate theirs, so without this the closing line would read one past it.
        if line != 0 {
            self.last_line = line;
            if self.line_directives {
                let path = self.map.get(self.file).name().replace('\\', "/");
                let _ = writeln!(s, "#line {line} \"{path}\"");
            }
        }
        s.push_str(&"    ".repeat(self.indent));
        let _ = write!(s, "}}({})", values.join(", "));
        s
    }

    /// The value a formatting macro's argument refers to, when the reference is to C++'s
    /// own temporary (`hir::ExprKind::Ref::temporary`, spec §12.9).
    fn temporary_ref(&self, e: ExprId) -> Option<ExprId> {
        match self.cur().expr(e).kind {
            hir::ExprKind::Ref { place, temporary: true, .. } if !self.is_place(place) => {
                Some(place)
            }
            _ => None,
        }
    }

    /// Does a value of `ty` look into memory something else owns — a `str`, a slice, a
    /// reference or pointer, or a struct, tuple or optional holding one? Such a value is only
    /// as good as its owner (`emit_args`).
    fn borrows(&self, ty: &Ty) -> bool {
        self.borrows_within(ty, 0)
    }

    fn borrows_within(&self, ty: &Ty, depth: u32) -> bool {
        if depth > 8 {
            return false;
        }
        match ty {
            Ty::Str
            | Ty::CStr
            | Ty::RawCStr
            | Ty::Slice { .. }
            | Ty::Ref { .. }
            | Ty::Ptr { .. } => true,
            Ty::Optional(inner) => self.borrows_within(inner, depth + 1),
            Ty::Tuple(parts) => parts.iter().any(|p| self.borrows_within(p, depth + 1)),
            Ty::Array { elem, .. } => self.borrows_within(elem, depth + 1),
            Ty::Named { sym, args } => match self.table.struct_sig(*sym) {
                Some(sig) => self
                    .table
                    .field_types(*sym, args, &sig.fields)
                    .iter()
                    .any(|f| self.borrows_within(f, depth + 1)),
                None => false,
            },
            _ => false,
        }
    }

    /// The temporaries a view computed by `e` may look into: every call or literal on the
    /// way to it whose value owns something (`needs_drop`) — a receiver, an argument, the
    /// base of a field or an index. Not below one of them, which is evaluated whole.
    ///
    /// Not an argument that owns something either: it is moved into the callee, so nothing
    /// the call returns can look into it. Nor `&make()`, whose value already lives in a local
    /// to the end of the block.
    fn owning_temporaries(&self, e: ExprId) -> Vec<ExprId> {
        let mut out = Vec::new();
        self.collect_owners(e, true, &mut out);
        out
    }

    fn collect_owners(&self, e: ExprId, root: bool, out: &mut Vec<ExprId>) {
        let body = self.cur();
        let node = body.expr(e);
        let produces = matches!(
            node.kind,
            hir::ExprKind::Call { .. }
                | hir::ExprKind::StructLit { .. }
                | hir::ExprKind::ArrayLit(_)
                | hir::ExprKind::Tuple(_)
                | hir::ExprKind::Formatted { .. }
        );
        if !root && produces && self.table.needs_drop(&node.ty) {
            out.push(e);
            return;
        }
        match &node.kind {
            hir::ExprKind::Call { callee, args } => {
                if let hir::Callee::Method { recv, .. } | hir::Callee::BaseMethod { recv, .. } =
                    callee
                {
                    self.collect_owners(*recv, false, out);
                }
                for a in args {
                    if !self.table.needs_drop(body.ty(*a)) {
                        self.collect_owners(*a, false, out);
                    }
                }
            }
            hir::ExprKind::Ref { place, temporary: false, .. } if !self.is_place(*place) => {}
            hir::ExprKind::Field { base, .. }
            | hir::ExprKind::TupleIndex { base, .. }
            | hir::ExprKind::Index { base, .. }
            | hir::ExprKind::SliceRange { base, .. }
            | hir::ExprKind::Len(base)
            | hir::ExprKind::DataPtr(base)
            | hir::ExprKind::Deref(base)
            | hir::ExprKind::Ref { place: base, .. }
            | hir::ExprKind::Cast { operand: base, .. } => self.collect_owners(*base, false, out),
            _ => {}
        }
    }

    /// The temporaries a view computed by `e` looks into, when a construct goes on using the
    /// view after the statement that made it ends — a `for` subject, a `switch` subject, an
    /// `if let` operand (T-0178). C++ destroys a temporary at the end of its full
    /// expression, which for `for (auto it = make().chars(); …)` is the init statement,
    /// before the first pass, and the view then reads freed memory. A value that looks into
    /// nothing needs nothing kept. Not `is_place`, which takes any reference for one: the
    /// `&Shape` that `holder().shape()` returns refers into a temporary.
    fn owners_to_keep(&self, e: ExprId) -> Vec<ExprId> {
        if !self.borrows(self.cur().ty(e)) {
            return Vec::new();
        }
        self.owning_temporaries(e)
    }

    /// Declare a `::dz::rt::Kept` slot for each of `owners`, in the current C++ scope, which the
    /// caller has opened so that it ends with the construct. Emitting the expression then
    /// builds each temporary in its slot where it stands, so nothing is evaluated out of its
    /// written order, as hoisting it into a local first would (spec §7.2). The caller releases
    /// them with `release_kept` once the expression is written.
    fn keep_owners(&mut self, owners: &[ExprId]) {
        for owner in owners {
            let ty = self.cpp_ty(self.cur().ty(*owner));
            // Not `kept`: `_dz_kept<local>` is a region's storage for a local (T-0118).
            let slot = self.fresh("held");
            self.line(&format!("::dz::rt::Kept<{ty}> {slot};"));
            self.kept.insert(*owner, slot);
        }
    }

    fn release_kept(&mut self, owners: &[ExprId]) {
        for owner in owners {
            self.kept.remove(owner);
        }
    }

    /// Whether evaluating `e` can change what another expression reads, or reach outside
    /// the expression at all: a call, anything that writes statements of its own, a jump.
    /// A failed bounds check is not counted — it ends the program either way.
    fn has_effects(&self, e: ExprId) -> bool {
        let body = self.cur();
        let any = |xs: &[ExprId]| xs.iter().any(|x| self.has_effects(*x));
        let opt = |x: &Option<ExprId>| x.is_some_and(|x| self.has_effects(x));
        match &body.expr(e).kind {
            hir::ExprKind::Call { .. }
            | hir::ExprKind::Builtin { .. }
            | hir::ExprKind::Block(_)
            | hir::ExprKind::If { .. }
            | hir::ExprKind::IfLet { .. }
            | hir::ExprKind::Switch { .. }
            | hir::ExprKind::Or { .. }
            | hir::ExprKind::Guarded { .. }
            | hir::ExprKind::Formatted { .. }
            | hir::ExprKind::Return(_)
            | hir::ExprKind::Break(_)
            | hir::ExprKind::Continue(_)
            // A default argument is an expression of the callee's, and could be a call.
            | hir::ExprKind::DefaultArg(_)
            | hir::ExprKind::Error => true,
            hir::ExprKind::SpreadRest { .. }
            | hir::ExprKind::Int(_)
            | hir::ExprKind::Float(_)
            | hir::ExprKind::Bool(_)
            | hir::ExprKind::Char(_)
            | hir::ExprKind::Str(_)
            | hir::ExprKind::Null
            | hir::ExprKind::NoneOpt
            | hir::ExprKind::Local(_)
            | hir::ExprKind::Const(_)
            | hir::ExprKind::Static(_)
            | hir::ExprKind::AssocConst { .. }
            | hir::ExprKind::FnItem { .. }
            | hir::ExprKind::MethodItem { .. }
            | hir::ExprKind::EnumVariant { .. }
            | hir::ExprKind::TypeQuery { .. }
            | hir::ExprKind::Reflect { .. }
            | hir::ExprKind::Intrinsic { .. } => false,
            hir::ExprKind::Field { base, .. }
            | hir::ExprKind::TupleIndex { base, .. }
            | hir::ExprKind::Len(base)
            | hir::ExprKind::DataPtr(base)
            | hir::ExprKind::Deref(base)
            | hir::ExprKind::Move(base)
            | hir::ExprKind::Spread { base, .. }
            | hir::ExprKind::Ref { place: base, .. }
            | hir::ExprKind::Unary { operand: base, .. }
            | hir::ExprKind::Cast { operand: base, .. } => self.has_effects(*base),
            hir::ExprKind::Index { base, index } => any(&[*base, *index]),
            hir::ExprKind::Binary { lhs, rhs, .. } => any(&[*lhs, *rhs]),
            hir::ExprKind::SliceRange { base, start, end } => {
                self.has_effects(*base) || opt(start) || opt(end)
            }
            hir::ExprKind::Range { start, end, .. } => opt(start) || opt(end),
            hir::ExprKind::StructLit { fields: xs, .. }
            | hir::ExprKind::UnionVariant { payload: xs, .. } => xs.iter().any(opt),
            hir::ExprKind::Tuple(xs) | hir::ExprKind::ArrayLit(xs) | hir::ExprKind::Expanded(xs) => {
                any(xs)
            }
            hir::ExprKind::Expand { .. } => true,
        }
    }

    /// Whether `e` means the same thing wherever among the arguments it is evaluated: a
    /// constant, or the address of a place nothing can move.
    fn order_stable(&self, e: ExprId) -> bool {
        let body = self.cur();
        match &body.expr(e).kind {
            hir::ExprKind::Int(_)
            | hir::ExprKind::Float(_)
            | hir::ExprKind::Bool(_)
            | hir::ExprKind::Char(_)
            | hir::ExprKind::Str(_)
            | hir::ExprKind::Null
            | hir::ExprKind::NoneOpt
            | hir::ExprKind::Const(_)
            | hir::ExprKind::AssocConst { .. }
            | hir::ExprKind::FnItem { .. }
            | hir::ExprKind::MethodItem { .. }
            | hir::ExprKind::EnumVariant { .. }
            | hir::ExprKind::TypeQuery { .. }
            | hir::ExprKind::Reflect { .. }
            | hir::ExprKind::Intrinsic { .. } => true,
            // A local reference cannot be re-seated, so it names the same thing throughout.
            hir::ExprKind::Local(_) => matches!(body.ty(e), Ty::Ref { .. }),
            hir::ExprKind::Ref { place, .. } => self.fixed_place(*place),
            hir::ExprKind::Cast { operand, .. }
            | hir::ExprKind::Unary { operand, .. }
            | hir::ExprKind::Spread { base: operand, .. } => self.order_stable(*operand),
            hir::ExprKind::ArrayLit(elems)
            | hir::ExprKind::Tuple(elems)
            | hir::ExprKind::Expanded(elems) => elems.iter().all(|e| self.order_stable(*e)),
            hir::ExprKind::Binary { lhs, rhs, .. } => {
                self.order_stable(*lhs) && self.order_stable(*rhs)
            }
            _ => false,
        }
    }

    /// A place whose address no expression can change: a local or a static, or a field of
    /// one held by value. Reaching through a pointer or an index is not fixed, since either
    /// may be changed by an argument before it.
    fn fixed_place(&self, e: ExprId) -> bool {
        let body = self.cur();
        match &body.expr(e).kind {
            hir::ExprKind::Local(_) | hir::ExprKind::Static(_) => true,
            hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. } => {
                matches!(body.ty(*base), Ty::Named { .. } | Ty::Tuple(_) | Ty::Ref { .. })
                    && self.fixed_place(*base)
            }
            _ => self.order_stable(e),
        }
    }

    /// `return`, in a body whose C++ return type may not be its Dazzle one (spec §9.3).
    fn return_expr(&mut self, value: Option<ExprId>) -> String {
        let body = self.cur();
        match value {
            Some(v) => {
                // `return error(...)` is the failure case, not a value of the success
                // type, so it takes the other constructor (spec §9.1).
                if matches!(body.ty(v), Ty::Fallible(_)) {
                    let ret = self.cpp_ty(&body.ret);
                    let e = self.expr(v);
                    return format!("return ::dz::rt::Res<{ret}>::bad({e})");
                }
                // `return x` of a whole local moves it, and its `drop` then runs at its
                // defaults, as every moved-from value's does (§6.4, §6.5; D-0143). Left as
                // `return x;`, C++ may elide the move or not, by compiler and by the shape of
                // the function, and the program's `drop` with it. Where destroying the reset
                // local runs none of the program's code (`drops_silently`: plain data, a
                // `String`, a `List`), nothing can tell, so it is left to C++, which then
                // builds the result in place. Into `Res<T>::good(…)` C++ would copy it, so
                // there every local that is not plain data is moved.
                let whole_local = matches!(body.expr(v).kind, hir::ExprKind::Local(_));
                let moved = !self.table.copyable(body.ty(v))
                    || (whole_local
                        && !self.table.plain(body.ty(v))
                        && (body.fallible || !self.drops_silently(body.ty(v))));
                let ret = body.ret.clone();
                let text = self.stored(&ret, v);
                // A literal of a value that owns something is built in the result itself,
                // where through `good` it was a temporary, moved in and destroyed empty: a
                // `Record` for each of `json`'s records, and a `Json` for each value its
                // parser returns (T-0231). Not a value with a `drop` of the program's own,
                // which would run once less (`drops_silently`).
                let literal = matches!(
                    body.expr(v).kind,
                    hir::ExprKind::StructLit { .. } | hir::ExprKind::UnionVariant { .. }
                );
                if body.fallible
                    && literal
                    && body.ty(v) == &ret
                    && self.table.needs_drop(&ret)
                    && self.drops_silently(&ret)
                {
                    let ret = self.cpp_ty(&ret);
                    return format!(
                        "return ::dz::rt::Res<{ret}>(::dz::rt::BuiltBy{{}}, [&] {{ return {text}; }})"
                    );
                }
                let text = if moved { format!("::dz::rt::mv({text})") } else { text };
                if body.fallible {
                    let ret = self.cpp_ty(&body.ret);
                    format!("return ::dz::rt::Res<{ret}>::good({text})")
                } else {
                    format!("return {text}")
                }
            }
            None if body.fallible => "return ::dz::rt::Res<void>::good()".to_owned(),
            None => "return".to_owned(),
        }
    }

    // --- the `or` clause (spec §9.4) ---------------------------------------

    /// Lower `operand or clause` into statements, leaving the success value in `dest`.
    fn or_expr(&mut self, e: ExprId, operand: ExprId, clause: &hir::OrClause, dest: Dest<'_>) {
        let body = self.cur();
        let span = body.expr(e).span;
        // A `&T?` is read as the optional it refers to, which the checker allows only for a
        // copyable one — so the `Opt` below copies it (18.35).
        let operand_ty = match body.ty(operand).clone() {
            Ty::Ref { inner, .. } if matches!(*inner, Ty::Optional(_)) => (*inner).clone(),
            t => t,
        };
        match operand_ty {
            Ty::Fallible(inner) => {
                let res_ty = self.cpp_ty(&inner);
                let tmp = self.fresh("res");
                let v = self.expr(operand);
                self.line(&format!("::dz::rt::Res<{res_ty}> {tmp} = {v};"));
                self.line(&format!("if ({tmp}.ok) {{"));
                self.indent += 1;
                if !matches!(*inner, Ty::Void) {
                    self.move_or_copy_into(&format!("{tmp}.value"), &inner, dest);
                }
                self.indent -= 1;
                self.line("} else {");
                self.indent += 1;
                self.clause(clause, dest, Some(&format!("{tmp}.error")), span);
                self.indent -= 1;
                self.line("}");
            }
            Ty::Optional(inner) => {
                let opt_ty = self.cpp_ty(&inner);
                let tmp = self.fresh("opt");
                let v = self.expr(operand);
                // `t or …` on a move-only optional consumes `t`, as ownership analysis
                // already says it does (spec §6.4); a copy would not compile.
                let v = if self.table.copyable(&inner) { v } else { self.moved_out(operand, v) };
                self.line(&format!("::dz::rt::Opt<{opt_ty}> {tmp} = {v};"));
                self.line(&format!("if ({tmp}.has) {{"));
                self.indent += 1;
                self.move_or_copy_into(&format!("::dz::rt::opt_get({tmp})"), &inner, dest);
                self.indent -= 1;
                self.line("} else {");
                self.indent += 1;
                self.clause(clause, dest, None, span);
                self.indent -= 1;
                self.line("}");
            }
            // `^cstr or …`: the same `const char*`, once it is not null (spec §15.2).
            Ty::RawCStr => {
                let tmp = self.fresh("ptr");
                let v = self.expr(operand);
                self.line(&format!("const char* {tmp} = {v};"));
                self.line(&format!("if ({tmp} != nullptr) {{"));
                self.indent += 1;
                match dest {
                    Dest::Ptr(name) | Dest::Var(name) => self.line(&format!("{name} = {tmp};")),
                    Dest::None => {}
                }
                self.indent -= 1;
                self.line("} else {");
                self.indent += 1;
                self.clause(clause, dest, None, span);
                self.indent -= 1;
                self.line("}");
            }
            // `^T or …` is the checked pointer-to-reference conversion of §5.2.
            Ty::Ptr { mutable, inner } | Ty::OwnPtr { mutable, inner } => {
                let ptr = self.ptr_ty(mutable, &inner);
                let tmp = self.fresh("ptr");
                let v = self.expr(operand);
                self.line(&format!("{ptr} {tmp} = {v};"));
                self.line(&format!("if ({tmp} != nullptr) {{"));
                self.indent += 1;
                match dest {
                    Dest::Ptr(name) => self.line(&format!("{name} = {tmp};")),
                    Dest::Var(name) => self.line(&format!("{name} = (*{tmp});")),
                    Dest::None => {}
                }
                self.indent -= 1;
                self.line("} else {");
                self.indent += 1;
                self.clause(clause, dest, None, span);
                self.indent -= 1;
                self.line("}");
            }
            _ => {
                // The checker reported that this cannot fail; emit the operand so any
                // side effect it has still happens.
                self.stmt_expr(operand);
            }
        }
    }

    /// `x or return`, and any `or` whose clause never falls through, on a `!->` result or
    /// an optional holding a `ty`: the value is read straight out of the result where it is
    /// used. Building a default `ty` for the clause to fill and moving the value through it
    /// cost two moves of a union at every level of a recursive parser (T-0097). `None`
    /// when the clause yields a value, or the shape is any other.
    fn or_in_place(
        &mut self,
        e: ExprId,
        operand: ExprId,
        clause: &hir::OrClause,
        ty: &Ty,
    ) -> Option<String> {
        // Taken first, so an `or` inside the operand never sees it.
        let keep = std::mem::take(&mut self.keep_holder);
        if !self.or_reads_in_place(operand, clause, ty) {
            return None;
        }
        let body = self.cur();
        let is_res = matches!(body.ty(operand), Ty::Fallible(_));
        let span = body.expr(e).span;
        let cpp = self.cpp_ty(ty);
        let v = self.expr(operand);
        let (holder, tmp) = if is_res {
            (format!("::dz::rt::Res<{cpp}>"), self.fresh("res"))
        } else {
            (format!("::dz::rt::Opt<{cpp}>"), self.fresh("opt"))
        };
        // As in `or_expr`: a move-only optional is consumed.
        let v = if is_res || self.table.copyable(ty) { v } else { self.moved_out(operand, v) };
        if keep {
            // The `let` this value initialises moves it out before its block can end
            // ([`Emitter::moved_out_locals`]), so the holder is a husk by then, and is built
            // in storage C++ never destroys. Only on failure does it hold a value of its
            // own, the default one it was built with, which the failing branch destroys.
            self.line(&format!(
                "::dz::rt::NoDrop<{holder}> {tmp}_kept(::dz::rt::BuiltBy{{}}, [&] {{ return {holder}({v}); }});"
            ));
            self.line(&format!("{holder}& {tmp} = {tmp}_kept.value;"));
        } else {
            self.line(&format!("{holder} {tmp} = {v};"));
        }
        let source = if is_res {
            self.line(&format!("if (!{tmp}.ok) {{"));
            format!("{tmp}.value")
        } else {
            self.line(&format!("if (!{tmp}.has) {{"));
            format!("::dz::rt::opt_get({tmp})")
        };
        self.indent += 1;
        if keep {
            self.line(&format!("::dz::rt::destroy({tmp}.value);"));
        }
        let error = format!("{tmp}.error");
        self.clause(clause, Dest::None, is_res.then_some(error.as_str()), span);
        self.indent -= 1;
        self.line("}");
        // A `let` may name the value where it is: always when it is plain data, which the
        // `let` would otherwise copy out, 48 bytes of a ray tracer's `Hit` for every ray
        // (T-0222); and for a value that owns something only if leaving no moved-from copy
        // behind changes nothing a program sees (`drops_silently`).
        if self.copy_is_free(ty) {
            self.in_place_source = Some(source.clone());
            return Some(source);
        }
        if self.drops_silently(ty) {
            self.in_place_source = Some(source.clone());
        }
        Some(format!("::dz::rt::mv({source})"))
    }

    /// Whether `operand or clause`, of type `ty`, is read straight out of the result or
    /// optional that holds it ([`Self::or_in_place`]): the clause never falls through, and
    /// the value is the payload itself rather than a reference to it.
    fn or_reads_in_place(&self, operand: ExprId, clause: &hir::OrClause, ty: &Ty) -> bool {
        let body = self.cur();
        let diverges = match clause {
            hir::OrClause::Value(v) => {
                matches!(body.expr(*v).kind, hir::ExprKind::Return(None))
                    || matches!(body.ty(*v), Ty::Never)
            }
            hir::OrClause::Unreachable => true,
            hir::OrClause::Block { .. } | hir::OrClause::Ignore => false,
        };
        let inner = match body.ty(operand) {
            Ty::Fallible(inner) | Ty::Optional(inner) => inner.as_ref(),
            _ => return false,
        };
        diverges && !matches!(ty, Ty::Ref { .. }) && inner == ty
    }

    /// Whether destroying a `ty` that was moved from, or is at its defaults, runs no code the
    /// program wrote. `std`'s types count as silent: what they own a value at its defaults
    /// does not have, so their drops free nothing and print nothing. A `drop` of the
    /// program's own anywhere in the value, or a base, which may bring one, makes it not:
    /// moving such a value without resetting its source, or binding to the moved-from value
    /// rather than leaving it behind, would change when or how often that `drop` runs, and a
    /// `drop` may print (spec §6.5).
    fn drops_silently(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Named { sym, args } => {
                if self.res.symbol(*sym).module == self.res.prelude {
                    return true;
                }
                match self.table.get(*sym) {
                    Some(ItemSig::Struct(s)) => {
                        s.drop.is_none()
                            && s.base.is_none()
                            && self
                                .table
                                .field_types(*sym, args, &s.fields)
                                .iter()
                                .all(|t| self.drops_silently(t))
                    }
                    Some(ItemSig::Union { variants, .. }) => variants.iter().all(|v| {
                        self.table
                            .payload_types(*sym, args, v)
                            .iter()
                            .all(|t| self.drops_silently(t))
                    }),
                    Some(ItemSig::Enum { .. }) => true,
                    _ => false,
                }
            }
            Ty::Optional(inner) => self.drops_silently(inner),
            Ty::Array { elem, .. } => self.drops_silently(elem),
            Ty::Tuple(parts) => parts.iter().all(|t| self.drops_silently(t)),
            Ty::Param(_) | Ty::Assoc(_) => false,
            _ => !self.table.needs_drop(ty),
        }
    }

    /// Whether a `ty` at its defaults owns nothing and drops silently, so building another
    /// value over it without destroying it loses nothing ([`Self::struct_literal`]). `std`'s
    /// types own nothing at their defaults ([`Self::drops_silently`]); a struct of the
    /// program's owns nothing when no constructor builds it and none of its owning fields
    /// declares a default; an empty optional still holds a default payload.
    fn default_owns_nothing(&self, ty: &Ty) -> bool {
        if !self.table.needs_drop(ty) {
            return true;
        }
        if !self.drops_silently(ty) {
            return false;
        }
        match ty {
            Ty::Named { sym, args } => {
                if self.res.symbol(*sym).module == self.res.prelude {
                    return true;
                }
                match self.table.get(*sym) {
                    Some(ItemSig::Struct(s)) => {
                        s.ctors.is_empty()
                            && s.fields
                                .iter()
                                .zip(self.table.field_types(*sym, args, &s.fields))
                                .all(|(f, t)| {
                                    (!f.has_default || !self.table.needs_drop(&t))
                                        && self.default_owns_nothing(&t)
                                })
                    }
                    Some(ItemSig::Enum { .. }) => true,
                    _ => false,
                }
            }
            Ty::Optional(inner) | Ty::Array { elem: inner, .. } => self.default_owns_nothing(inner),
            Ty::Tuple(parts) => parts.iter().all(|t| self.default_owns_nothing(t)),
            _ => false,
        }
    }

    /// Whether the drop of `l`, a local of the body being emitted, is left to its region's
    /// release (T-0118). In a generic body that is decided for the instance being emitted,
    /// whose copy of the body has every type concrete (T-0147).
    fn skips_drop(&self, l: LocalId) -> bool {
        let Some(p) = self.placement else { return false };
        p.skips_drop(l)
            || (p.skips_drop_per_instance(l)
                && dz_flow::release::instance_skips_drop(
                    self.hir,
                    self.table,
                    self.res,
                    self.cur(),
                    l,
                ))
    }

    /// The `let x = … or …` locals of `body` that are empty husks whenever their block ends
    /// (T-0231), so the result or optional the `or` left `x` in, where `x` is named in place
    /// ([`Self::or_in_place`]), need not be destroyed. A local qualifies when:
    ///
    /// - its drop is silent ([`Self::drops_silently`]), so not running it on a moved-from
    ///   value changes nothing a program sees;
    /// - its last use is a `move` of the whole local, which a later statement of the
    ///   `let`'s own block always evaluates ([`always_reaches_stmt`]);
    /// - nothing from the `let` up to that statement can leave the block, no `return`,
    ///   `break` or `continue`, `or return` included, except the statement itself being the
    ///   `return` whose value moves it; with no unwinding, a panic leaves nothing to drop.
    ///
    /// `json`'s `let r = to_record(…) or return` then `records.push(r)` is the case: the
    /// `Res<Record>` holding `r` was destroyed empty, a call into `Record`'s `List` and
    /// `String` drops, at the end of every record's block. Not where a pointer made by an
    /// explicit cast could write a value into the husk, which nothing would then drop.
    ///
    /// Any other local qualifying so could be built in storage C++ never destroys as well,
    /// and was, measured: no faster on `json`, and slower on `words`, where `List::exchange`
    /// moves an element through a local whose inlined drop the compiler had already folded
    /// away, and clang++ then kept that local on the stack.
    fn moved_out_locals(&self, body: &hir::Body) -> Vec<LocalId> {
        use hir::ExprKind as K;
        if makes_pointers_by_cast(body) {
            return Vec::new();
        }
        let mut exits = Vec::new();
        let mut uses: HashMap<LocalId, Vec<ExprId>> = HashMap::new();
        let mut moves: HashMap<ExprId, ExprId> = HashMap::new();
        for (i, e) in body.exprs.iter().enumerate() {
            let id = hir::ExprId(i as u32);
            match e.kind {
                K::Return(_) | K::Break(_) | K::Continue(_) => exits.push(id),
                K::Local(l) => uses.entry(l).or_default().push(id),
                K::Move(x) => {
                    moves.insert(x, id);
                }
                _ => {}
            }
        }
        let within =
            |outer: Span, inner: Span| outer.start <= inner.start && inner.end <= outer.end;
        let mut out = Vec::new();
        for block in &body.blocks {
            for (i, s) in block.stmts.iter().enumerate() {
                let hir::StmtKind::Let { local: Some(l), init: Some(init) } = body.stmt(*s).kind
                else {
                    continue;
                };
                let ty = &body.local(l).ty;
                if !matches!(body.expr(init).kind, K::Or { .. })
                    || matches!(ty, Ty::Ref { .. })
                    || !self.table.needs_drop(ty)
                    || !self.drops_silently(ty)
                {
                    continue;
                }
                // The last use, strictly after every other: a macro's tokens share its
                // invocation's span, which orders nothing.
                let Some(uses) = uses.get(&l) else { continue };
                let at = |e: &ExprId| body.expr(*e).span.start;
                let Some(last) = uses.iter().copied().max_by_key(at) else { continue };
                if uses.iter().any(|u| *u != last && at(u) >= at(&last)) {
                    continue;
                }
                let Some(&m) = moves.get(&last) else { continue };
                let rest = &block.stmts[i + 1..];
                let Some(j) = rest.iter().position(|t| always_reaches_stmt(body, *t, m)) else {
                    continue;
                };
                let range = &rest[..=j];
                let returned = match body.stmt(range[j]).kind {
                    hir::StmtKind::Expr(e) if matches!(body.expr(e).kind, K::Return(_)) => Some(e),
                    _ => None,
                };
                let leaves = exits.iter().any(|x| {
                    Some(*x) != returned
                        && range.iter().any(|t| within(body.stmt(*t).span, body.expr(*x).span))
                });
                if !leaves {
                    out.push(l);
                }
            }
        }
        out
    }

    /// Whether `let x: ty = init` names its value where an `or` read it ([`Self::or_in_place`]).
    fn binds_in_place(&self, init: ExprId, ty: &Ty) -> bool {
        let body = self.cur();
        match &body.expr(init).kind {
            hir::ExprKind::Or { operand, clause } => {
                body.ty(init) == ty && self.or_reads_in_place(*operand, clause, ty)
            }
            _ => false,
        }
    }

    /// A move-only value moved out of `source`, rendered `v`. A local is never read after
    /// its move and a temporary never at all, so a plain move does. Anything else a program
    /// can still read afterwards (a field, an element, through a pointer) is left at its
    /// defaults, as §6.4 says, by `take`: a union's move does not reset its source, and
    /// neither does C++'s own move of a struct holding one (T-0097).
    fn moved_out(&self, source: ExprId, v: String) -> String {
        match self.cur().expr(source).kind {
            hir::ExprKind::Local(_) => format!("::dz::rt::mv({v})"),
            hir::ExprKind::Field { .. }
            | hir::ExprKind::TupleIndex { .. }
            | hir::ExprKind::Index { .. }
            | hir::ExprKind::Deref(_)
            | hir::ExprKind::Static(_) => format!("::dz::rt::take({v})"),
            _ => format!("::dz::rt::mv({v})"),
        }
    }

    /// Whether copying a `ty` costs no more than moving it: copyable, and owning nothing.
    /// Where the source is a temporary the compiler made (a result, an optional, a tuple
    /// being taken apart) and is never read again, anything else is moved out of it,
    /// copyable or not. Copying a `List<Token>` out of a `!->` result once copied every
    /// token, twice (T-0090).
    fn copy_is_free(&self, ty: &Ty) -> bool {
        self.table.copyable(ty) && !self.table.needs_drop(ty)
    }

    /// Fill `dest` from `source`, a temporary that is not read again.
    fn move_or_copy_into(&mut self, source: &str, ty: &Ty, dest: Dest<'_>) {
        match dest {
            Dest::None => {}
            Dest::Var(name) => {
                if self.copy_is_free(ty) {
                    self.line(&format!("{name} = {source};"));
                } else {
                    self.line(&format!("{name} = ::dz::rt::mv({source});"));
                }
            }
            Dest::Ptr(name) => self.line(&format!("{name} = &({source});")),
        }
    }

    /// The right-hand side of an `or`: a value, a block, `ignore` or `unreachable`.
    fn clause(&mut self, clause: &hir::OrClause, dest: Dest<'_>, error: Option<&str>, span: Span) {
        let body = self.cur();
        match clause {
            hir::OrClause::Value(v) => {
                // Bare `or return` propagates the failure rather than returning nothing
                // (spec §9.5), so it is not the `return` the node says it is.
                if matches!(body.expr(*v).kind, hir::ExprKind::Return(None)) {
                    self.propagate(error);
                    return;
                }
                if matches!(body.ty(*v), Ty::Never) {
                    self.stmt_expr(*v);
                } else {
                    self.assign_into(*v, dest);
                }
            }
            hir::OrClause::Block { binding, body: block } => {
                if let (Some(local), Some(err)) = (binding, error) {
                    let name = self.names[local.index()].clone();
                    let unused = self.unused_attr(local.index());
                    self.line(&format!("{unused}const ::dz::rt::Error& {name} = {err};"));
                }
                self.block_into(*block, dest);
            }
            hir::OrClause::Ignore => {}
            // Every build panics with the location. Only inside `unsafe` may an optimised
            // build assume the success path and drop the check: a wrong assumption there is
            // undefined behaviour, which safe code never reaches (spec §9.4, D-0020, D-0094).
            hir::OrClause::Unreachable => {
                if self.unsafe_depth == 0
                    || self.ws.module(self.ws.root).build.optimize == dz_project::Optimize::Debug
                {
                    let loc = self.source_location(span);
                    self.line(&format!("::dz::rt::unreachable({loc});"));
                } else {
                    self.line("DZ_UNREACHABLE();");
                }
            }
        }
    }

    /// `or return`: hand the failure to the caller in whatever shape this signature has.
    fn propagate(&mut self, error: Option<&str>) {
        let body = self.cur();
        let ret = self.cpp_ty(&body.ret);
        match (body.fallible, error) {
            (true, Some(err)) => self.line(&format!("return ::dz::rt::Res<{ret}>::bad({err});")),
            // A `T?` or `^T` failing inside a `!->` function is not an `Error`, so the
            // only thing to report is success-with-nothing (spec §9.5).
            (true, None) if matches!(body.ret, Ty::Void) => {
                self.line("return ::dz::rt::Res<void>::good();")
            }
            (true, None) => self.line(&format!("return ::dz::rt::Res<{ret}>();")),
            (false, _) => match &body.ret {
                Ty::Optional(_) => self.line(&format!("return {ret}();")),
                Ty::Void | Ty::Error => self.line("return;"),
                _ => self.line(&format!("return {ret}{{}};")),
            },
        }
    }

    // --- builtins and intrinsics -------------------------------------------

    fn builtin(&mut self, name: &str, args: &[ExprId], span: Span) -> String {
        // In order, as any call's are: `error("{} {}", touch(), COUNT.hits)` evaluates
        // `touch()` first (§7.2). A builtin takes its arguments as they are, so nothing is moved
        // into it.
        let mut captured = self.capture_args(args, false);
        if matches!(name, "construct" | "destroy" | "move_out") {
            for a in &mut captured.args {
                a.place = true;
            }
        }
        let rendered = self.emit_args(captured);
        match name {
            // The checker verified the argument counts of everything below (`builtin_arity`),
            // so indexing `rendered` cannot go out of range.
            "construct" => format!("::dz::rt::construct({})", rendered.join(", ")),
            "destroy" => format!("::dz::rt::destroy({})", rendered[0]),
            "move_out" => format!("::dz::rt::move_out({})", rendered[0]),
            // `std`'s, for `Box`: the size and alignment of what was made (D-0104).
            "dyn_sizeof" => format!("::dz::rt::dyn_size({})", rendered[0]),
            "dyn_alignof" => format!("::dz::rt::dyn_align({})", rendered[0]),
            "str_from_utf8" => format!("::dz::rt::str_from_utf8({})", rendered[0]),
            // `std`'s, for `Type`: the table codegen writes (spec §13.5).
            "dz_type_row" => self.type_row(&rendered[0]),
            // Through `void*` (`bytes_of`): a relocation copies a type C++ does not call
            // trivially copyable (D-0105), which g++'s `-Wclass-memaccess` warns of otherwise.
            "memcpy" => format!(
                "::memcpy(::dz::rt::bytes_of({}), ::dz::rt::bytes_of({}), {})",
                rendered[0], rendered[1], rendered[2]
            ),
            // The ranges may overlap: what shifts a list's tail by one slot (spec §14.3).
            "memmove" => {
                format!(
                    "::memmove(::dz::rt::bytes_of({}), ::dz::rt::bytes_of({}), {})",
                    rendered[0], rendered[1], rendered[2]
                )
            }
            // The optimiser barrier a benchmark needs (spec §19 M15).
            "blackbox" => format!("::dz::rt::blackbox({})", rendered[0]),
            // What `panic!` lowers to: its message, already written, and where the panic says
            // it happened when a `SourceLocation` was given in place of its own line — `assert`
            // passes its caller's (spec §9.8, §12.7, §12.9).
            "panic" => {
                let loc = match rendered.get(1) {
                    Some(loc) => loc.clone(),
                    None => self.source_location(span),
                };
                format!("::dz::rt::panic_str({}, {loc})", rendered[0])
            }
            // `error(code?, fmt, args…)` — the code is optional and comes first (§9.1).
            "error" => {
                let loc = self.source_location(span);
                let integral = args
                    .first()
                    .map(|a| self.cur().ty(*a))
                    .is_some_and(|t| t.is_integral() || matches!(t, Ty::Named { .. }));
                let (code, rest) = if integral && rendered.len() > 1 {
                    (format!("::dz::rt::cast<uint32_t>({})", rendered[0]), &rendered[1..])
                } else {
                    ("0u".to_owned(), &rendered[..])
                };
                format!("::dz::rt::make_error({code}, {loc}, {})", rest.join(", "))
            }
            _ => {
                self.unsupported(span, &format!("the builtin `{name}`"), "owed by M11");
                "0".to_owned()
            }
        }
    }

    /// A prelude operator-trait method called on a primitive, lowered back to the machine's
    /// operator (spec §11.2).
    ///
    /// Inside a generic body `a > b` on a `T: Ord` became `a.cmp(&b) == Greater`, because
    /// `T` might be a struct. In the instance for `i32` the receiver is an `int`, which has
    /// no `.cmp` — so the call is spelled as the operator it stands for.
    fn native_trait_call(
        &mut self,
        recv: ExprId,
        owner: SymbolId,
        name: &str,
        args: &[ExprId],
    ) -> Option<String> {
        let recv_ty = self.cur().ty(recv).peeled().clone();
        // `k.name()`: the function written after the enum (D-0130).
        if self.table.is_dazzle_enum(&recv_ty)
            && self.table.prelude_names_of(owner) == Some("Enum")
            && name == "name"
        {
            let k = self.expr(recv);
            return Some(format!("dz_enum_name({k})"));
        }
        // An enum is a named integer, and has `Eq`, `Hash` and `Ord` as one (spec §7.4).
        let builtin = matches!(
            recv_ty,
            Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char | Ty::Str | Ty::ConstStr
        ) || self.table.is_enum(&recv_ty);
        if !builtin || (self.table.is_enum(&recv_ty) && !matches!(name, "eq" | "cmp" | "hash")) {
            return None;
        }
        // The standard library's `Float` and `Integer` on a number: the shim's function of the
        // same name, receiver first (spec §14.4). `abs` and `pow` differ for integers.
        let owner_sym = self.res.symbol(owner);
        if matches!(owner_sym.name.as_str(), "Float" | "Integer" | "Number")
            && owner_sym.module == self.res.prelude
        {
            let f = match (&recv_ty, name) {
                (Ty::Int(_), "abs") => "abs_int",
                (Ty::Int(_), "pow") => "pow_int",
                _ => name,
            };
            let operands: Vec<ExprId> = std::iter::once(recv).chain(args.iter().copied()).collect();
            let places = vec![false; operands.len()];
            let mut values = self.ordered_operands(&operands, &places);
            // The receiver's type picks the shim's instance, and a literal is written without
            // one: `5u8` is `5`, an `int` to C++, which would make `5u8.wrapping_add(255)`
            // 260. So a literal receiver says its type.
            if matches!(self.cur().expr(recv).kind, hir::ExprKind::Int(_) | hir::ExprKind::Float(_))
            {
                let t = self.cpp_ty(&recv_ty);
                values[0] = format!("static_cast<{t}>({})", values[0]);
            }
            return Some(format!("::dz::rt::num::{f}({})", values.join(", ")));
        }
        if self.res.symbol(owner).module != self.res.prelude {
            return None;
        }
        let op = match name {
            "eq" => "==",
            "add" => "+",
            "sub" => "-",
            "mul" => "*",
            "div" => "/",
            "rem" => "%",
            "cmp" | "neg" | "hash" => "",
            _ => return None,
        };
        if name == "neg" || name == "hash" {
            let a = self.expr(recv);
            // `hash` on a primitive is the shim's, which mixes the bits (spec §14.2).
            return Some(if name == "neg" {
                format!("(-{a})")
            } else {
                format!("::dz::rt::hash({a})")
            });
        }
        // `eq` and `cmp` take `&Self`, so the operand arrives as `&b`; the operator wants `b`.
        // The receiver may be written `&a` too, as in `&node.key < key` with `key` a `&K`:
        // a primitive's `&a` is a pointer in C++, and `compare(&a, b)` names no function.
        let unref = |x: ExprId| match self.cur().expr(x).kind {
            hir::ExprKind::Ref { place, .. } => place,
            _ => x,
        };
        let recv = unref(recv);
        let b = match args.first() {
            Some(&x) => unref(x),
            None => return None,
        };
        // In order, as the call it stands for would be (spec §7.2, 18.49).
        let v = self.ordered_operands(&[recv, b], &[false, false]);
        let (a, b) = (v[0].clone(), v[1].clone());
        if name == "cmp" {
            let ordering = self.res.lookup(self.res.prelude, "Ordering")?;
            let ord = self.qualify(ordering);
            return Some(format!("static_cast<{ord}>(::dz::rt::compare({a}, {b}))"));
        }
        Some(format!("({a} {op} {b})"))
    }

    /// `Some(value)` when `e` is decided at compile time by the §5.5 queries it is made of,
    /// possibly combined with `!`, `&&` and `||` (spec §8.3). A condition with no query in
    /// it is left to C++ even when constant, so ordinary code is emitted as written.
    fn fold_condition(&self, e: ExprId) -> Option<bool> {
        let (value, has_query) = self.const_bool(e)?;
        has_query.then_some(value)
    }

    fn const_bool(&self, e: ExprId) -> Option<(bool, bool)> {
        let body = self.cur();
        match &body.expr(e).kind {
            hir::ExprKind::TypeQuery { ty, query } => {
                let v = match query {
                    hir::TypeQuery::IsTriviallyCopyable => self.table.trivially_copyable(ty),
                    hir::TypeQuery::IsRelocatable => self.table.relocatable(ty),
                    hir::TypeQuery::IsCopyable => self.table.copyable(ty),
                    hir::TypeQuery::HasDrop => self.table.needs_drop(ty),
                    _ => return None,
                };
                Some((v, true))
            }
            hir::ExprKind::Bool(b) => Some((*b, false)),
            hir::ExprKind::Unary { op: UnaryOp::Not, operand } => {
                self.const_bool(*operand).map(|(v, q)| (!v, q))
            }
            hir::ExprKind::Binary { op, lhs, rhs }
                if matches!(op, BinaryOp::And | BinaryOp::Or) =>
            {
                let (a, qa) = self.const_bool(*lhs)?;
                let (b, qb) = self.const_bool(*rhs)?;
                let v = if matches!(op, BinaryOp::And) { a && b } else { a || b };
                Some((v, qa || qb))
            }
            _ => None,
        }
    }

    /// Answer a §5.5 query for a concrete type. Size and alignment are left to C++, which
    /// knows the layout exactly; the rest are properties the checker already computes.
    fn type_query(&mut self, ty: &Ty, query: hir::TypeQuery) -> String {
        use hir::TypeQuery::*;
        match query {
            Size => format!("sizeof({})", self.cpp_ty(ty)),
            Align => format!("alignof({})", self.cpp_ty(ty)),
            Name => {
                let n = dz_check::type_name(self.res, ty);
                format!("::dz::rt::str({}, {})", quote_cpp(&n), n.len())
            }
            IsTriviallyCopyable => self.table.trivially_copyable(ty).to_string(),
            IsRelocatable => self.table.relocatable(ty).to_string(),
            IsCopyable => self.table.copyable(ty).to_string(),
            HasDrop => self.table.needs_drop(ty).to_string(),
            // The pack's tuple, by now of known length (spec §8.7).
            Count => format!("size_t({})", tuple_len(ty)),
        }
    }

    fn intrinsic(&mut self, name: &str, span: Span, arg: Option<Span>) -> String {
        match name {
            "line" => {
                let f = self.map.get(self.file);
                format!("{}u", f.location(span.start as usize).line)
            }
            "column" => {
                let f = self.map.get(self.file);
                format!("{}u", f.location(span.start as usize).column)
            }
            "file" => {
                let f = self.map.get(self.file).name().replace('\\', "/");
                format!("::dz::rt::str(\"{f}\", {})", f.len())
            }
            "function" => {
                let n = self.current_fn.clone();
                format!("::dz::rt::str(\"{n}\", {})", n.len())
            }
            "location" => self.source_location(span),
            "module" => {
                let m = self.ws.module(self.module).name.clone();
                format!("::dz::rt::str({}, {})", quote_cpp(&m), m.len())
            }
            "expr_text" => {
                let text = arg
                    .and_then(|a| self.map.get(self.file).text().get(a.range()))
                    .unwrap_or("")
                    .to_owned();
                format!("::dz::rt::str({}, {})", quote_cpp(&text), text.len())
            }
            // Where this body's own value goes: the placement its caller passed, or the heap
            // where it takes none — with regions off, everywhere (spec §14.6).
            "placement" => {
                let owner = &self.cur().owner;
                if self.placements.is_some_and(|p| p.takes_result(owner)) {
                    RESULT_PLACEMENT.to_owned()
                } else {
                    self.heap_placement()
                }
            }
            _ => {
                // The checker types every intrinsic §12.7 lists, and the parser makes any
                // other `#name` a macro invocation, so nothing else reaches here.
                self.unsupported(span, "this intrinsic", "not one the language has");
                "0".to_owned()
            }
        }
    }
}

// ---------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------

/// The constructor a literal that sets its fields one by one is built with, in place
/// (`::dz::rt::build_tag`, T-0260): `T` built from `a`, at its defaults when `a` is empty,
/// then `f` run on it. Every type whose literal can take that form has one: a struct that
/// is not an aggregate, and every union.
fn build_ctor(name: &str) -> String {
    format!(
        "    template <class _dz_F, class... _dz_A>\n    \
         {name}(::dz::rt::build_tag, _dz_F _dz_f, _dz_A... _dz_a) : {name}(_dz_a...) {{ _dz_f(*this); }}"
    )
}

/// The constructor `let v: T` runs: the first that can be called with no arguments
/// (spec §6.2), or `None` when the type has none and C++'s default constructor is used.
fn nullary_ctor(sig: &dz_check::StructSig) -> Option<usize> {
    sig.ctors.iter().position(|c| c.required() == 0)
}

/// Does `Self` appear anywhere in this type?
fn mentions_self(t: &Ty) -> bool {
    match t {
        Ty::SelfTy => true,
        Ty::Named { args, .. } => args.iter().any(mentions_self),
        Ty::Optional(i) | Ty::Fallible(i) | Ty::Range(i) => mentions_self(i),
        Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => {
            mentions_self(inner)
        }
        Ty::Array { elem, .. } | Ty::Slice { elem, .. } => mentions_self(elem),
        Ty::Tuple(parts) => parts.iter().any(mentions_self),
        Ty::Fn { params, ret, .. } => params.iter().any(mentions_self) || mentions_self(ret),
        _ => false,
    }
}

/// Whether `body` makes a pointer with an explicit `as` cast, whose target ties do not
/// follow (spec §6.7): what it points at could be a local moved out of and read after, so
/// such a body keeps every moved-from local at its defaults (see `ExprKind::Move`).
fn makes_pointers_by_cast(body: &hir::Body) -> bool {
    body.exprs.iter().any(|x| {
        matches!(x.kind, hir::ExprKind::Cast { explicit: true, .. })
            && matches!(x.ty, Ty::Ptr { .. } | Ty::OwnPtr { .. })
    })
}

/// Whether `e` is the receiver, `self` or `*self`.
fn is_self_expr(body: &hir::Body, e: hir::ExprId) -> bool {
    use hir::ExprKind as K;
    match body.expr(e).kind {
        K::Local(l) => body.local(l).name == "self",
        K::Deref(inner) => {
            matches!(body.expr(inner).kind, K::Local(l) if body.local(l).name == "self")
        }
        _ => false,
    }
}

/// Whether `body` is a constructor that does nothing but store its parameters into fields,
/// `SliceIter(slice) { m_slice = slice }`: what C++ would write inside the class. Such a
/// body goes in the header, as `#[inline]` would put it, which a constructor cannot be
/// written (spec §12.8): compiled in another file, an iterator's constructor took the
/// iterator's address out of sight of the loop it starts, and clang++ then kept the
/// iterator in memory and did not vectorize the loop (T-0214). Where a body is compiled
/// never changes what it does.
fn only_stores_params(body: &hir::Body) -> bool {
    use hir::ExprKind as K;
    if !matches!(body.owner, BodyOwner::Ctor { .. }) {
        return false;
    }
    let is_self = |e: hir::ExprId| is_self_expr(body, e);
    let param = |e: hir::ExprId| {
        let e = match body.expr(e).kind {
            K::Move(inner) => inner,
            _ => e,
        };
        matches!(body.expr(e).kind, K::Local(l) if body.params.contains(&l))
    };
    let stmts = &body.block(body.root).stmts;
    !stmts.is_empty()
        && stmts.iter().all(|s| match body.stmt(*s).kind {
            hir::StmtKind::Assign { target, value, .. } => {
                matches!(body.expr(target).kind, K::Field { base, .. } if is_self(base))
                    && param(value)
            }
            _ => false,
        })
}

/// The parameters of a constructor that C++ takes by `&&` and the body uses in place
/// (T-0097): a value that owns memory and cannot be copied, named once, by a `move` that
/// every path through the body reaches before any `return`. `Box(value: T)` is the case:
/// by value, C++ moved the value into the parameter, then into the body's own binding,
/// then into the allocation; now it moves once, from the caller's value. Every caller hands
/// such a value over with `move` or as a temporary, so an rvalue reference binds, and
/// since the body moves it out on every path, it is gone by the time the call returns, as
/// it would be by value. Only constructors: no function value or trait names their C++
/// signature.
fn consumed_params(body: &hir::Body, table: &TypeTable) -> Vec<LocalId> {
    if !matches!(body.owner, BodyOwner::Ctor { .. }) {
        return Vec::new();
    }
    let mut params = moved_out_params(body, table);
    params.retain(|p| !table.copyable(&body.local(*p).ty));
    params
}

/// The parameters a body moves out of on every path: a value that owns something, named
/// once, by a `move` that every path through the body reaches before any `return`.
///
/// Such a parameter needs no binding of the body's own, where destroying it empty runs no
/// code of the program's ([`Emitter::drops_silently`]; T-0234). The binding is there so the
/// value drops at the end of the body under every ABI
/// ([`Emitter::take_ownership_of_params`]); one the body always moves out is an empty husk
/// by then, and when its drop prints nothing it does not matter which side destroys it, or
/// when, so the body uses the parameter where it is. `List::push(v: T)` is the case: by
/// value, C++ moved the element into the parameter, then into the body's binding, then into
/// the list; now it is built in the parameter, by the caller, and moved once, into the
/// list. The C++ signature does not change, so this holds for any function, a trait's or a
/// `virtual` one included, and for a value that can be copied; [`consumed_params`] is the
/// further step for a constructor, which takes the caller's own value.
fn moved_out_params(body: &hir::Body, table: &TypeTable) -> Vec<LocalId> {
    let returns: Vec<u32> = body
        .exprs
        .iter()
        .filter(|e| matches!(e.kind, hir::ExprKind::Return(_)))
        .map(|e| e.span.start)
        .collect();
    let ids = || (0..body.exprs.len() as u32).map(hir::ExprId);
    body.params
        .iter()
        .copied()
        .filter(|p| {
            let local = body.local(*p);
            if local.name == "self" || !table.needs_drop(&local.ty) {
                return false;
            }
            let uses: Vec<hir::ExprId> = ids()
                .filter(|e| matches!(body.expr(*e).kind, hir::ExprKind::Local(l) if l == *p))
                .collect();
            let [u] = uses[..] else { return false };
            let Some(m) =
                ids().find(|e| matches!(body.expr(*e).kind, hir::ExprKind::Move(x) if x == u))
            else {
                return false;
            };
            let start = body.expr(m).span.start;
            returns.iter().all(|r| *r > start) && always_reaches_block(body, body.root, m)
        })
        .collect()
}

/// Whether running block `b` always evaluates `target`: through its statements' values and
/// what they are built from, a call's arguments, a literal's fields, and a nested `{ … }`
/// or `unsafe { … }`, but nothing conditional, looped or deferred.
fn always_reaches_block(body: &hir::Body, b: hir::BlockId, target: hir::ExprId) -> bool {
    body.block(b).stmts.iter().any(|s| always_reaches_stmt(body, *s, target))
}

/// Whether running statement `s` always evaluates `target` ([`always_reaches_block`]).
fn always_reaches_stmt(body: &hir::Body, s: StmtId, target: hir::ExprId) -> bool {
    match &body.stmt(s).kind {
        hir::StmtKind::Let { init: Some(e), .. }
        | hir::StmtKind::LetTuple { init: e, .. }
        | hir::StmtKind::Expr(e) => always_reaches(body, *e, target),
        hir::StmtKind::Assign { target: t, value, .. } => {
            always_reaches(body, *value, target) || always_reaches(body, *t, target)
        }
        _ => false,
    }
}

fn always_reaches(body: &hir::Body, e: hir::ExprId, target: hir::ExprId) -> bool {
    use hir::ExprKind as K;
    if e == target {
        return true;
    }
    let any = |xs: &[hir::ExprId]| xs.iter().any(|x| always_reaches(body, *x, target));
    match &body.expr(e).kind {
        K::Move(x)
        | K::Spread { base: x, .. }
        | K::Cast { operand: x, .. }
        | K::Field { base: x, .. }
        | K::Deref(x) => always_reaches(body, *x, target),
        K::Call { callee, args } => {
            let first = match callee {
                hir::Callee::Method { recv, .. } | hir::Callee::BaseMethod { recv, .. } => {
                    Some(*recv)
                }
                hir::Callee::Value(v) => Some(*v),
                _ => None,
            };
            first.is_some_and(|f| always_reaches(body, f, target)) || any(args)
        }
        K::Builtin { args, .. }
        | K::Intrinsic { args, .. }
        | K::Tuple(args)
        | K::ArrayLit(args)
        | K::Expanded(args) => any(args),
        K::StructLit { fields, .. } | K::UnionVariant { payload: fields, .. } => {
            fields.iter().flatten().any(|x| always_reaches(body, *x, target))
        }
        K::Block(b) => always_reaches_block(body, *b, target),
        // The value is evaluated before the `return` leaves, the operand before the clause
        // is considered.
        K::Return(Some(x)) | K::Or { operand: x, .. } => always_reaches(body, *x, target),
        _ => false,
    }
}

/// The C++ name of the incoming parameter, which differs from the Dazzle binding's name
/// only where [`Emitter::take_ownership_of_params`] rebinds it.
fn incoming_name(name: &str, table: &TypeTable, ty: &Ty) -> String {
    if table.needs_drop(ty) {
        format!("{name}__arg")
    } else {
        name.to_owned()
    }
}

/// Does the body's last statement hand control back on its own?
///
/// Only the shallow case is recognised, because that is the only one C++ recognises too:
/// anything deeper (an exhaustive `switch`, an `if`/`else` where both sides return) needs
/// the trap the caller emits.
/// Whether `body` can never return to its caller: there is no `return` anywhere in it, and
/// its last statement never completes, an expression whose type is `!` (`panic!`,
/// `unreachable`) or a `loop` no `break` leaves (D-0102). C++ makes a `[[noreturn]]`
/// function that does return undefined, so anything less certain answers no.
fn never_returns(body: &hir::Body) -> bool {
    if body.exprs.iter().any(|e| matches!(e.kind, hir::ExprKind::Return(_))) {
        return false;
    }
    let Some(last) = body.block(body.root).stmts.last() else { return false };
    match &body.stmt(*last).kind {
        hir::StmtKind::Expr(e) => matches!(body.ty(*e), Ty::Never),
        hir::StmtKind::While { forever, .. } => *forever,
        _ => false,
    }
}

// --- loops with no effect (T-0255) ---------------------------------------------------
//
// C++ lets an optimiser assume that a loop which does nothing the program could see ends
// ([intro.progress]), and Dazzle runs a loop as written (D-0094, T-0133): `while x < 10 {}`
// with `x` unchanged hangs. GCC and Clang are told so with `-fno-finite-loops`. `cl.exe` has
// no such flag, and at `/O2` deleted that loop and returned past it, so a `while` or `loop`
// these find no effect in starts with `DZ_LOOP_ALIVE()`: a compiler barrier there, nothing
// elsewhere. A barrier in every loop would keep `cl.exe` from vectorising ordinary ones.
//
// An effect is a call of any kind (a function, a method, a macro, `println`), or a store to
// anything but a local of the function. Every other node is looked through. Where these are
// unsure, they answer no effect: a barrier too many costs a little speed under `cl.exe`; one
// too few is a loop that is not run.

fn block_effects(body: &hir::Body, block: BlockId) -> bool {
    body.block(block).stmts.iter().any(|s| stmt_effects(body, *s))
}

fn stmt_effects(body: &hir::Body, s: StmtId) -> bool {
    let any = |e: &Option<ExprId>| e.is_some_and(|e| expr_effects(body, e));
    match &body.stmt(s).kind {
        hir::StmtKind::Let { init, .. } => any(init),
        hir::StmtKind::LetTuple { init, .. } => expr_effects(body, *init),
        hir::StmtKind::Assign { target, value, .. } => {
            !local_place(body, *target) || expr_effects(body, *target) || expr_effects(body, *value)
        }
        hir::StmtKind::Expr(e) => expr_effects(body, *e),
        hir::StmtKind::While { cond, body: b, .. } => {
            expr_effects(body, *cond) || block_effects(body, *b)
        }
        // A counting loop over a range ends; any other subject is iterated through calls.
        // A `parallel for` starts and joins threads.
        hir::StmtKind::For { subject, body: b, parallel, .. } => {
            *parallel
                || !matches!(body.expr(*subject).kind, hir::ExprKind::Range { .. })
                || expr_effects(body, *subject)
                || block_effects(body, *b)
        }
        hir::StmtKind::Defer(inner) => stmt_effects(body, *inner),
        // Threads that are started and joined.
        hir::StmtKind::Parallel { .. } => true,
        hir::StmtKind::Item(_) | hir::StmtKind::Error => false,
    }
}

/// A local of the function, or a part of one, not reached through a reference or pointer.
fn local_place(body: &hir::Body, e: ExprId) -> bool {
    match &body.expr(e).kind {
        hir::ExprKind::Local(l) => !matches!(body.local(*l).ty, Ty::Ref { .. }),
        hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. } => {
            local_place(body, *base)
        }
        _ => false,
    }
}

fn expr_effects(body: &hir::Body, e: ExprId) -> bool {
    use hir::ExprKind as K;
    let one = |e: ExprId| expr_effects(body, e);
    let opt = |e: &Option<ExprId>| e.is_some_and(one);
    let all = |es: &[ExprId]| es.iter().any(|e| one(*e));
    let fields = |fs: &[Option<ExprId>]| fs.iter().any(opt);
    let blk = |b: &Option<BlockId>| b.is_some_and(|b| block_effects(body, b));
    match &body.expr(e).kind {
        K::Call { .. } | K::Builtin { .. } | K::Formatted { .. } | K::Guarded { .. } => true,
        K::Error
        | K::SpreadRest { .. }
        | K::Int(_)
        | K::Float(_)
        | K::Bool(_)
        | K::Char(_)
        | K::Str(_)
        | K::Null
        | K::NoneOpt
        | K::Local(_)
        | K::Const(_)
        | K::Static(_)
        | K::AssocConst { .. }
        | K::FnItem { .. }
        | K::MethodItem { .. }
        | K::EnumVariant { .. }
        | K::Break(_)
        | K::Continue(_)
        | K::TypeQuery { .. }
        | K::Reflect { .. }
        | K::DefaultArg(_) => false,
        K::Field { base, .. }
        | K::TupleIndex { base, .. }
        | K::Deref(base)
        | K::Len(base)
        | K::DataPtr(base)
        | K::Move(base)
        | K::Spread { base, .. }
        | K::Cast { operand: base, .. }
        | K::Unary { operand: base, .. }
        | K::Ref { place: base, .. } => one(*base),
        K::Index { base, index } => one(*base) || one(*index),
        K::SliceRange { base, start, end } => one(*base) || opt(start) || opt(end),
        K::Binary { lhs, rhs, .. } => one(*lhs) || one(*rhs),
        K::Range { start, end, .. } => opt(start) || opt(end),
        K::StructLit { fields: fs, .. } | K::UnionVariant { payload: fs, .. } => fields(fs),
        K::Tuple(es) | K::ArrayLit(es) | K::Expanded(es) | K::Intrinsic { args: es, .. } => all(es),
        K::Expand { .. } => true,
        K::Return(v) => opt(v),
        K::Block(b) => block_effects(body, *b),
        K::If { cond, then, else_branch } => {
            one(*cond) || block_effects(body, *then) || blk(else_branch)
        }
        K::IfLet { operand, then, else_branch, .. } => {
            one(*operand) || block_effects(body, *then) || blk(else_branch)
        }
        K::Switch { subject, arms, default } => {
            one(*subject)
                || arms.iter().any(|a| all(&a.values) || block_effects(body, a.body))
                || blk(default)
        }
        K::Or { operand, clause } => {
            one(*operand)
                || match clause {
                    hir::OrClause::Value(v) => one(*v),
                    hir::OrClause::Block { body: b, .. } => block_effects(body, *b),
                    hir::OrClause::Ignore => false,
                    // It panics, a call, in every build that checks it.
                    hir::OrClause::Unreachable => true,
                }
        }
    }
}

/// The value of a body that is one expression: a static's initialiser, a field's default.
fn body_value(body: &hir::Body) -> Option<ExprId> {
    match body.block(body.root).stmts.first().map(|s| &body.stmt(*s).kind) {
        Some(hir::StmtKind::Expr(v)) => Some(*v),
        _ => None,
    }
}

fn ends_in_return(body: &hir::Body) -> bool {
    let Some(last) = body.block(body.root).stmts.last() else { return false };
    match &body.stmt(*last).kind {
        hir::StmtKind::Expr(e) => matches!(body.expr(*e).kind, hir::ExprKind::Return(_)),
        _ => false,
    }
}

/// The C++ name of a block's region. A block's id is unique in its body, and `_dz_` names
/// are never a program's own.
fn region_name(block: BlockId) -> String {
    format!("_dz_region{}", block.index())
}

/// The C++ name of a result function's hidden parameter: where its caller wants the result
/// built (spec §14.6, T-0117 stage 2).
const RESULT_PLACEMENT: &str = "_dz_result";

/// One C++ identifier per local.
///
/// Dazzle lets a `let` shadow an earlier one in the same block and C++ does not, so a name
/// that is *still in scope* when a second local claims it gets its arena index appended.
/// Two loops that both say `for i in …` keep their `i`, because the first one's is gone by
/// the time the second starts — the generated code is meant to be read (spec §16.2), and
/// renaming every repeat would be a steady tax for a rare collision.
/// The functions and methods written `#[inline]` in `files`, by file and name span: the
/// span the checker gives each one's body (spec §12.8).
fn inline_fns<'f>(files: impl IntoIterator<Item = &'f ParsedFile>) -> HashSet<(FileId, Span)> {
    fn marked(attrs: &[dz_ast::Attr]) -> bool {
        attrs.iter().any(|a| a.name.name == "inline")
    }
    let mut found = HashSet::new();
    for pf in files {
        for item in &pf.ast.items {
            let members = match &item.kind {
                ItemKind::Fn(f) => {
                    if marked(&item.attrs) {
                        found.insert((pf.file, f.name.span));
                    }
                    continue;
                }
                ItemKind::Struct(s) => &s.members,
                ItemKind::Union(u) => &u.methods,
                ItemKind::Trait(t) => &t.items,
                ItemKind::Impl(i) => &i.items,
                _ => continue,
            };
            // A method copied into a struct from an `impl World { … }` block is found in the
            // block, in its own file (spec §7.3, D-0139).
            for m in members.iter().filter(|m| m.file.is_none()) {
                if let MemberKind::Fn(f) = &m.kind {
                    if marked(&m.attrs) {
                        found.insert((pf.file, f.name.span));
                    }
                }
            }
        }
    }
    found
}

/// The `#[inline]` bodies every call inlines in an optimised build (spec §12.8, r137): all of
/// them but those that can reach themselves through calls to `#[inline]` bodies. C++ cannot
/// inline a function into itself, and g++ makes forcing one an error, where clang++ quietly
/// does not; such a body stays `inline`, the C++ compiler's choice, as every `#[inline]`
/// body was before r137.
///
/// The calls are followed by what they name, the way it is known before instantiation: a
/// function by its symbol, a constructor by its position, a method by its type and name,
/// and a method of an implementation by its name alone, since which implementation a call
/// reaches can depend on a type argument. That can see a cycle where there is none, which
/// only leaves a body to the C++ compiler; it never misses one.
fn forced_inline(hir: &Hir, inline: &HashSet<(FileId, Span)>) -> HashSet<(FileId, Span)> {
    let key = |b: &hir::Body| (b.file, b.span);
    let marked: Vec<&hir::Body> =
        hir.bodies().map(|(_, b)| b).filter(|b| inline.contains(&key(b))).collect();
    let index: HashMap<(FileId, Span), usize> =
        marked.iter().enumerate().map(|(i, b)| (key(b), i)).collect();
    // Each marked body's calls to marked bodies.
    let edges: Vec<Vec<usize>> = marked
        .iter()
        .map(|b| {
            let mut to = Vec::new();
            for e in &b.exprs {
                let hir::ExprKind::Call { callee, .. } = &e.kind else { continue };
                let reached: Vec<usize> = match callee {
                    hir::Callee::Fn { sym, .. } => hir
                        .find(&BodyOwner::Fn(*sym))
                        .and_then(|t| index.get(&key(t)))
                        .into_iter()
                        .copied()
                        .collect(),
                    hir::Callee::Ctor { owner, index: i } => hir
                        .find(&BodyOwner::Ctor { owner: *owner, index: *i })
                        .and_then(|t| index.get(&key(t)))
                        .into_iter()
                        .copied()
                        .collect(),
                    hir::Callee::Method { owner, name, .. }
                    | hir::Callee::BaseMethod { owner, name, .. }
                    | hir::Callee::Assoc { owner, name, .. }
                    | hir::Callee::TraitFn { trait_sym: owner, name, .. } => marked
                        .iter()
                        .enumerate()
                        .filter(|(_, t)| match &t.owner {
                            BodyOwner::Method { owner: o, name: n }
                            | BodyOwner::TraitDefaults { owner: o, name: n } => {
                                o == owner && n == name
                            }
                            BodyOwner::ImplMethod { name: n, .. } => n == name,
                            _ => false,
                        })
                        .map(|(i, _)| i)
                        .collect(),
                    hir::Callee::Value(_) => Vec::new(),
                };
                to.extend(reached);
            }
            to.sort_unstable();
            to.dedup();
            to
        })
        .collect();
    // A body is in a cycle when it can reach itself.
    let reaches_itself = |start: usize| {
        let mut seen = vec![false; marked.len()];
        let mut stack = edges[start].clone();
        while let Some(n) = stack.pop() {
            if n == start {
                return true;
            }
            if !std::mem::replace(&mut seen[n], true) {
                stack.extend(&edges[n]);
            }
        }
        false
    };
    (0..marked.len()).filter(|&i| !reaches_itself(i)).map(|i| key(marked[i])).collect()
}

fn local_names(body: &hir::Body) -> Vec<String> {
    let mut namer = params_named(body);
    namer.block(body.root);
    // Anything the walk did not reach — a default-argument expression's own bindings,
    // say — still needs a name, and by then nothing it could collide with is in scope.
    for (i, name) in namer.names.iter_mut().enumerate() {
        if name.is_empty() {
            *name = format!("{}__{i}", sanitize(&body.locals[i].name));
        }
    }
    namer.names
}

/// The parameters' names as [`local_names`] gives them, by local, and nothing else's. They
/// are declared before the body is walked, so nothing in it changes them, and a declaration
/// needs only these: walking every method's whole body for each header that declares an
/// instance's methods was a twelfth of a large build's emitting (T-0187).
fn param_names(body: &hir::Body) -> Vec<String> {
    params_named(body).names
}

fn params_named(body: &hir::Body) -> Namer<'_> {
    let mut namer =
        Namer { body, names: vec![String::new(); body.locals.len()], scopes: vec![Vec::new()] };
    for p in &body.params {
        namer.declare(*p);
    }
    namer
}

/// A Dazzle identifier as a C++ one. `double`, `class` and `template` are ordinary names
/// in Dazzle and keywords in C++, so every identifier the generator writes goes through
/// here — a declaration and every reference to it alike, which is what keeps the two
/// spellings in step. Applied unconditionally, including to imported names: a C++ header
/// cannot declare something named after a C++ keyword (or, portably, after a standard
/// macro), so there is nothing to special-case.
/// The C++ member holding the owner arena kept for the field `field` (already sanitized),
/// out of sight of Dazzle code (T-0120).
fn arena_slot_name(field: &str) -> String {
    format!("_dz_arena_{field}")
}

fn sanitize(name: &str) -> String {
    // A local a macro's hygiene renamed is `next·1`, a spelling no Dazzle source can write
    // and so no user name can collide with (spec §12.4). C++ gets `next__m1`: a double
    // underscore is reserved to the implementation in C++, which here is Dazzle.
    if name.contains('·') {
        return name.replace('·', "__m");
    }
    if is_cpp_reserved(name) {
        format!("{name}_")
    } else {
        name.to_owned()
    }
}

/// A module path's segments, each sanitized — a module may be named `class` too.
fn sanitize_path(module: &str) -> String {
    module_parts(module).join("::")
}

/// A module's name as C++ namespaces, each part under `namespace dz`. The runtime shim is
/// in `dz::rt` (T-0034), so no module can collide with a name it declares, as a module
/// called `overflow` once did with the shim's `dz::overflow`; a first part `rt` would
/// reopen the shim's namespace instead, so it gains a `_`, as a C++ keyword does. So does
/// `std`: inside `namespace dz` a `dz::std` would stand in for the C++ library's `std`.
fn module_parts(module: &str) -> Vec<String> {
    module
        .split("::")
        .enumerate()
        .map(|(i, part)| {
            let name = sanitize(part);
            if i == 0 && matches!(name.as_str(), "rt" | "std") {
                format!("{name}_")
            } else {
                name
            }
        })
        .collect()
}

/// Assigns C++ names by walking the body's scopes, so shadowing is detected where it
/// actually happens rather than assumed from a name being seen twice.
struct Namer<'a> {
    body: &'a hir::Body,
    names: Vec<String>,
    scopes: Vec<Vec<String>>,
}

impl Namer<'_> {
    fn declare(&mut self, l: LocalId) {
        if self.body.local(l).name == "self" {
            // A member's `self` is `*this`; an implementation's function takes it as an
            // ordinary first parameter (spec §7.6).
            self.names[l.index()] = match self.body.owner {
                BodyOwner::ImplMethod { .. } => "self".to_owned(),
                _ => "(*this)".to_owned(),
            };
            return;
        }
        let base = sanitize(&self.body.local(l).name);
        let taken = self.scopes.iter().flatten().any(|n| *n == base);
        let name = if taken { format!("{base}__{}", l.0) } else { base };
        if let Some(scope) = self.scopes.last_mut() {
            scope.push(name.clone());
        }
        self.names[l.index()] = name;
    }

    fn scoped(&mut self, f: impl FnOnce(&mut Self)) {
        self.scopes.push(Vec::new());
        f(self);
        self.scopes.pop();
    }

    fn block(&mut self, id: BlockId) {
        let stmts = self.body.block(id).stmts.clone();
        self.scoped(|n| {
            for s in stmts {
                n.stmt(s);
            }
        });
    }

    fn stmt(&mut self, id: StmtId) {
        match &self.body.stmt(id).kind {
            // The local claims its name before its initialiser's own scopes do: `let x = if
            // let x = f() { x } else { 0 }` declares the outer `x` first and assigns it in
            // the branches (`stmt_inner`), where an inner local of the same C++ name would
            // hide it. What the initialiser reads is another local, with its own name.
            hir::StmtKind::Let { local, init } => {
                if let Some(l) = local {
                    self.declare(*l);
                }
                if let Some(e) = init {
                    self.expr(*e);
                }
            }
            hir::StmtKind::LetTuple { locals, init } => {
                self.expr(*init);
                for l in locals.clone().into_iter().flatten() {
                    self.declare(l);
                }
            }
            hir::StmtKind::Assign { target, value, .. } => {
                self.expr(*target);
                self.expr(*value);
            }
            hir::StmtKind::Expr(e) => self.expr(*e),
            hir::StmtKind::While { cond, body, .. } => {
                self.expr(*cond);
                self.block(*body);
            }
            hir::StmtKind::For { bindings, subject, body, .. } => {
                self.expr(*subject);
                let (bindings, body) = (bindings.clone(), *body);
                self.scoped(|n| {
                    for l in bindings.into_iter().flatten() {
                        n.declare(l);
                    }
                    n.block(body);
                });
            }
            hir::StmtKind::Defer(inner) => self.stmt(*inner),
            hir::StmtKind::Parallel { calls } => {
                for c in calls.clone() {
                    self.expr(c);
                }
            }
            hir::StmtKind::Item(_) | hir::StmtKind::Error => {}
        }
    }

    fn expr(&mut self, id: ExprId) {
        // Borrowed from the body, which outlives the walk: cloning each node's kind, with
        // its argument lists, was a tenth of a large build's emitting (T-0187).
        let body: &hir::Body = self.body;
        match &body.expr(id).kind {
            hir::ExprKind::Block(b) => self.block(*b),
            hir::ExprKind::If { cond, then, else_branch } => {
                self.expr(*cond);
                self.block(*then);
                if let Some(b) = else_branch {
                    self.block(*b);
                }
            }
            // Declared in the enclosing scope, where its C++ line lands.
            hir::ExprKind::Guarded { guard, init, value } => {
                self.expr(*init);
                self.declare(*guard);
                self.expr(*value);
            }
            hir::ExprKind::IfLet { binding, operand, then, else_branch } => {
                self.expr(*operand);
                self.scoped(|n| {
                    n.declare(*binding);
                    n.block(*then);
                });
                if let Some(b) = else_branch {
                    self.block(*b);
                }
            }
            hir::ExprKind::Switch { subject, arms, default } => {
                self.expr(*subject);
                for arm in arms {
                    self.scoped(|n| {
                        if let Some(l) = arm.binding {
                            n.declare(l);
                        }
                        n.block(arm.body);
                    });
                }
                if let Some(b) = default {
                    self.block(*b);
                }
            }
            hir::ExprKind::Or { operand, clause } => {
                self.expr(*operand);
                match clause {
                    hir::OrClause::Value(v) => self.expr(*v),
                    hir::OrClause::Block { binding, body } => self.scoped(|n| {
                        if let Some(l) = binding {
                            n.declare(*l);
                        }
                        n.block(*body);
                    }),
                    hir::OrClause::Ignore | hir::OrClause::Unreachable => {}
                }
            }
            hir::ExprKind::Field { base, .. }
            | hir::ExprKind::TupleIndex { base, .. }
            | hir::ExprKind::Deref(base)
            | hir::ExprKind::Ref { place: base, .. }
            | hir::ExprKind::Unary { operand: base, .. }
            | hir::ExprKind::Cast { operand: base, .. }
            | hir::ExprKind::Move(base)
            | hir::ExprKind::Spread { base, .. } => self.expr(*base),
            hir::ExprKind::Index { base, index } => {
                self.expr(*base);
                self.expr(*index);
            }
            hir::ExprKind::SliceRange { base, start, end } => {
                self.expr(*base);
                for x in [start, end].into_iter().flatten() {
                    self.expr(*x);
                }
            }
            hir::ExprKind::Len(base) | hir::ExprKind::DataPtr(base) => self.expr(*base),
            hir::ExprKind::Binary { lhs, rhs, .. } => {
                self.expr(*lhs);
                self.expr(*rhs);
            }
            hir::ExprKind::Range { start, end, .. } => {
                for e in [start, end].into_iter().flatten() {
                    self.expr(*e);
                }
            }
            hir::ExprKind::StructLit { fields, .. } => {
                for f in fields.iter().flatten() {
                    self.expr(*f);
                }
            }
            hir::ExprKind::UnionVariant { payload, .. } => {
                for f in payload.iter().flatten() {
                    self.expr(*f);
                }
            }
            hir::ExprKind::Tuple(parts) | hir::ExprKind::ArrayLit(parts) => {
                for p in parts {
                    self.expr(*p);
                }
            }
            hir::ExprKind::Call { callee, args } => {
                match callee {
                    hir::Callee::Method { recv, .. } | hir::Callee::BaseMethod { recv, .. } => {
                        self.expr(*recv)
                    }
                    hir::Callee::Value(v) => self.expr(*v),
                    _ => {}
                }
                for a in args {
                    self.expr(*a);
                }
            }
            hir::ExprKind::Builtin { args, .. } | hir::ExprKind::Intrinsic { args, .. } => {
                for a in args {
                    self.expr(*a);
                }
            }
            // The parameters of the lambda it becomes, and its body (`Emitter::formatted`).
            hir::ExprKind::Formatted { args, params, body } => {
                for a in args {
                    self.expr(*a);
                }
                self.scoped(|n| {
                    for p in params {
                        n.declare(*p);
                    }
                    n.block(*body);
                });
            }
            hir::ExprKind::Return(Some(v)) => self.expr(*v),
            _ => {}
        }
    }
}

/// Words that are keywords in C++ but ordinary identifiers in Dazzle — and the lowercase
/// names the C standard lets a header define as object-like macros, which the preprocessor
/// rewrites wherever they appear. Windows' `<stdio.h>` makes `stdout` `(__acrt_iob_func(1))`,
/// so std's `Formatter::stdout()` came out as a syntax error there and nowhere else. No
/// portable C header can use these as a field name either, so renaming an imported one too
/// costs nothing.
fn is_cpp_reserved(name: &str) -> bool {
    matches!(
        name,
        "stdin"
            | "stdout"
            | "stderr"
            | "errno"
            | "alignas"
            | "alignof"
            | "and"
            | "and_eq"
            | "asm"
            | "auto"
            | "bitand"
            | "bitor"
            | "bool"
            | "catch"
            | "char"
            | "char8_t"
            | "char16_t"
            | "char32_t"
            | "class"
            | "compl"
            | "concept"
            | "consteval"
            | "constexpr"
            | "constinit"
            | "const_cast"
            | "co_await"
            | "co_return"
            | "co_yield"
            | "decltype"
            | "default"
            | "delete"
            | "do"
            | "double"
            | "dynamic_cast"
            | "explicit"
            | "export"
            | "extern"
            | "float"
            | "friend"
            | "goto"
            | "inline"
            | "int"
            | "long"
            | "mutable"
            | "namespace"
            | "new"
            | "noexcept"
            | "not"
            | "not_eq"
            | "nullptr"
            | "operator"
            | "or"
            | "or_eq"
            | "private"
            | "protected"
            | "public"
            | "register"
            | "reinterpret_cast"
            | "requires"
            | "short"
            | "signed"
            | "sizeof"
            | "static"
            // Not a keyword, but a module segment named `std` would open `dz::std`, and
            // every unqualified `std::` inside `namespace dz` would then find it rather than
            // the C++ standard library (spec §14.4).
            | "std"
            | "static_assert"
            | "static_cast"
            | "template"
            | "this"
            | "thread_local"
            | "throw"
            | "try"
            | "typedef"
            | "typeid"
            | "typename"
            | "unsigned"
            | "using"
            | "virtual"
            | "void"
            | "volatile"
            | "wchar_t"
            | "xor"
            | "xor_eq"
    )
}

/// `t` read-only. After a pointer the `const` goes on the right, which is where C++ reads
/// it as applying to that pointer: a `^cstr` is `const char* const*`, not `const const
/// char**`.
fn const_of(t: &str) -> String {
    if t.ends_with('*') {
        format!("{t} const")
    } else {
        format!("const {t}")
    }
}

fn int_name(i: IntTy) -> &'static str {
    match i {
        IntTy::I8 => "int8_t",
        IntTy::I16 => "int16_t",
        IntTy::I32 => "int32_t",
        IntTy::I64 => "int64_t",
        IntTy::U8 => "uint8_t",
        IntTy::U16 => "uint16_t",
        IntTy::U32 => "uint32_t",
        IntTy::U64 => "uint64_t",
        IntTy::Isize => "intptr_t",
        IntTy::Usize => "size_t",
    }
}

/// The value of an integer literal, negated or not, and `None` for anything else.
/// The operands of a chain of `&&`, `e` itself when it is none.
fn conjuncts(body: &hir::Body, e: ExprId, out: &mut Vec<ExprId>) {
    match body.expr(e).kind {
        hir::ExprKind::Binary { op: BinaryOp::And, lhs, rhs } => {
            conjuncts(body, lhs, out);
            conjuncts(body, rhs, out);
        }
        _ => out.push(e),
    }
}

/// A local, or a field or the target of one: reading it runs nothing.
fn is_place(body: &hir::Body, e: ExprId) -> bool {
    match body.expr(e).kind {
        hir::ExprKind::Local(_) => true,
        hir::ExprKind::Deref(inner) => is_place(body, inner),
        hir::ExprKind::Field { base, .. } => is_place(body, base),
        _ => false,
    }
}

/// Whether two places are written alike, so name the same memory.
fn same_place(body: &hir::Body, a: ExprId, b: ExprId) -> bool {
    match (&body.expr(a).kind, &body.expr(b).kind) {
        (hir::ExprKind::Local(x), hir::ExprKind::Local(y)) => x == y,
        (hir::ExprKind::Deref(x), hir::ExprKind::Deref(y)) => same_place(body, *x, *y),
        (
            hir::ExprKind::Field { base: x, index: i },
            hir::ExprKind::Field { base: y, index: j },
        ) => i == j && same_place(body, *x, *y),
        _ => false,
    }
}

fn literal_value(body: &hir::Body, e: ExprId) -> Option<i128> {
    match &body.expr(e).kind {
        hir::ExprKind::Int(v) => Some(*v),
        hir::ExprKind::Unary { op: UnaryOp::Neg, operand } => {
            literal_value(body, *operand)?.checked_neg()
        }
        _ => None,
    }
}

/// The width of an integer type in bits. `isize` and `usize` count as 32, the narrowest
/// they are, so a literal shift count is only trusted below that.
fn int_bits(i: IntTy) -> i128 {
    match i {
        IntTy::I8 | IntTy::U8 => 8,
        IntTy::I16 | IntTy::U16 => 16,
        IntTy::I32 | IntTy::U32 | IntTy::Isize | IntTy::Usize => 32,
        IntTy::I64 | IntTy::U64 => 64,
    }
}

/// The unsigned type `+`, `-` and `*` on `i` are done in, or `None` where C++'s own operator
/// already wraps (T-0255). Dazzle's arithmetic wraps (spec §5.1, 18.63); C++'s signed
/// arithmetic is undefined on overflow, and an `i8`, `u8`, `i16` or `u16` is promoted to
/// `int` first, where `u16 * u16` can overflow too. `-fwrapv` made that defined for GCC and
/// Clang, but `cl.exe` has no such flag and at `/O2` folded `x * 2 / 2` to `x`. Done in the
/// unsigned type, the result is the same instruction on every compiler.
fn wrapping_unsigned(i: IntTy) -> Option<&'static str> {
    match i {
        IntTy::I8 | IntTy::U8 | IntTy::I16 | IntTy::U16 | IntTy::I32 => Some("uint32_t"),
        IntTy::I64 => Some("uint64_t"),
        IntTy::Isize => Some("size_t"),
        IntTy::U32 | IntTy::U64 | IntTy::Usize => None,
    }
}

/// For `+`, `-` or `*` on a type `wrapping_unsigned` routes: the type's C++ name, and the
/// unsigned type to compute in.
fn wrapping_op(op: BinaryOp, ty: &Ty) -> Option<(&'static str, &'static str)> {
    let Ty::Int(i) = ty else { return None };
    if !matches!(op, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul) {
        return None;
    }
    Some((int_name(*i), wrapping_unsigned(*i)?))
}

/// An operand in the unsigned type `wide`: a literal `k` that is not negative as one of that
/// type's (`1u`), anything else cast.
fn as_unsigned(text: &str, k: Option<i128>, wide: &str) -> String {
    match k {
        Some(k) if k >= 0 => unsigned_literal(k, wide),
        _ => format!("static_cast<{wide}>({text})"),
    }
}

fn unsigned_literal(k: i128, wide: &str) -> String {
    match wide {
        "uint32_t" => format!("{k}u"),
        "uint64_t" => format!("{k}ull"),
        _ => format!("static_cast<{wide}>({k})"),
    }
}

/// A float literal that is zero, `0.0` or `-0.0`.
fn float_zero(body: &hir::Body, e: ExprId) -> bool {
    match &body.expr(e).kind {
        hir::ExprKind::Float(v) => *v == 0.0,
        hir::ExprKind::Int(0) => true,
        hir::ExprKind::Unary { op: UnaryOp::Neg, operand } => float_zero(body, *operand),
        _ => false,
    }
}

/// A C++ name and nothing else, so that writing it twice evaluates nothing twice.
fn is_identifier(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|c| c == '_' || c.is_ascii_alphabetic())
        && chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

/// A literal, with the suffix its type needs so C++ does not narrow or wrap it.
fn int_literal(v: i128, ty: &Ty) -> String {
    match ty {
        Ty::Int(IntTy::U64 | IntTy::Usize) => format!("{v}ull"),
        Ty::Int(IntTy::I64) => format!("{v}ll"),
        Ty::Int(IntTy::U32) => format!("{v}u"),
        Ty::Float(FloatTy::F32) => format!("{v}.0f"),
        Ty::Float(FloatTy::F64) => format!("{v}.0"),
        _ => v.to_string(),
    }
}

fn float_literal(v: f64, ty: &Ty) -> String {
    let mut text = format!("{v:?}");
    if !text.contains('.') && !text.contains('e') && !text.contains("inf") && !text.contains("NaN")
    {
        text.push_str(".0");
    }
    if matches!(ty, Ty::Float(FloatTy::F32)) {
        text.push('f');
    }
    text
}

fn unary_op(op: UnaryOp) -> &'static str {
    match op {
        UnaryOp::Not => "!",
        UnaryOp::Neg => "-",
        UnaryOp::BitNot => "~",
    }
}

/// The C++ label `break outer` or `continue outer` jumps to, by the loop's id within its
/// body — ids, not names, since two sibling loops may carry the same Dazzle label.
fn loop_label_name(what: &str, id: u32) -> String {
    format!("_dz_{what}_{id}")
}

/// Parameter `a{i}`, of C++ type `t`, passed on by a function that only delegates: moved
/// when it is a value, as it is when it is a reference. `static_cast<T&&>` with `T` already
/// a reference is `Rng&&&`, which C++ rejects outside a template.
fn forward(t: &str, i: usize) -> String {
    if t.ends_with('&') {
        format!("a{i}")
    } else {
        format!("static_cast<{t}&&>(a{i})")
    }
}

/// Drop one layer of parentheses when they wrap the whole expression, so conditions do
/// not come out as `if ((a == b))` and trip `-Wparentheses-equality`.
fn unwrap_parens(text: &str) -> &str {
    let bytes = text.as_bytes();
    if bytes.first() != Some(&b'(') || bytes.last() != Some(&b')') {
        return text;
    }
    let mut depth = 0i32;
    for (i, b) in bytes.iter().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                // The opening parenthesis closes before the end, so it does not wrap
                // the whole expression: `(a) && (b)` must be left alone.
                if depth == 0 && i + 1 != bytes.len() {
                    return text;
                }
            }
            _ => {}
        }
    }
    &text[1..text.len() - 1]
}

/// `"c++17"` → 17, `"gnu++20"` → 20, `"c++2b"` → 23. Unknown spellings fall back to 17,
/// which only costs readability, never correctness.
fn cpp_standard_version(text: &str) -> u32 {
    let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
    match digits.as_str() {
        "20" | "2" => 20,
        "23" | "2b" => 23,
        "26" => 26,
        _ => match text.trim_end_matches(['a', 'b', 'c']).chars().last() {
            // `c++2a` is C++20 and `c++2b` is C++23 under their old names.
            Some('2') if text.ends_with('a') => 20,
            Some('2') if text.ends_with('b') => 23,
            _ => 17,
        },
    }
}

/// Statics build in dependency order and drop in the reverse order (spec §7.7).
fn static_module_order(ws: &Workspace) -> Vec<ModuleId> {
    fn visit(ws: &Workspace, m: ModuleId, seen: &mut HashSet<ModuleId>, order: &mut Vec<ModuleId>) {
        if !seen.insert(m) || ws.module(m).foreign.is_some() {
            return;
        }
        for dep in &ws.module(m).deps {
            visit(ws, dep.module, seen, order);
        }
        order.push(m);
    }
    let (mut seen, mut order) = (HashSet::from([ws.prelude]), vec![ws.prelude]);
    visit(ws, ws.root, &mut seen, &mut order);
    order
}

fn static_calls(ws: &Workspace, order: impl Iterator<Item = ModuleId>, hook: &str) -> String {
    let mut calls = String::new();
    for m in order {
        let _ = writeln!(calls, "    {}::{hook}();", qualified_namespace(&ws.module(m).name));
    }
    calls
}

/// Keep the process exit hook for the primary thread, including libraries. Process and
/// thread-local statics on that thread are dropped together in reverse declaration order.
fn drop_all_statics(ws: &Workspace) -> String {
    let calls = static_calls(ws, static_module_order(ws).into_iter().rev(), "dz_drop_statics__");
    format!(
        "static thread_local bool dz_thread_statics_started__ = false;\n\n\
         static void dz_drop_all_statics__() {{\n{calls}}}\n\
         [[maybe_unused]] static const int dz_statics_dropped_at_exit__ = [] {{\n    \
         dz_thread_statics_started__ = true;\n    \
         return ::atexit(&dz_drop_all_statics__);\n}}();\n"
    )
}

/// The root module's `dz_build_all_statics__()` (spec §7.7, T-0166): every module's statics
/// that take code to build, a module's after those of the modules it uses, so a value can
/// read what its module depends on, and `std`'s first of all; within a module, in order of
/// declaration. The order `drop_all_statics` drops them in, reversed. Called first thing by
/// the generated `main` and the test and bench harness.
fn build_all_statics(ws: &Workspace) -> String {
    let calls = static_calls(ws, static_module_order(ws).into_iter(), "dz_build_statics__");
    format!("void dz_build_all_statics__() {{\n{calls}}}\n")
}

/// The C++ thread exit hook covers native and Dazzle workers alike (spec §22.5).
fn thread_statics(ws: &Workspace) -> String {
    let order = static_module_order(ws);
    let build = static_calls(ws, order.iter().copied(), "dz_build_thread_statics__");
    let drop = static_calls(ws, order.into_iter().rev(), "dz_drop_thread_statics__");
    let root = qualified_namespace(&ws.module(ws.root).name);
    format!(
        "static void dz_drop_worker_statics__() {{\n{drop}}}\n\n\
         void dz::rt::use_thread_statics() {{\n    \
         if ({root}::dz_thread_statics_started__) {{ return; }}\n    \
         {root}::dz_thread_statics_started__ = true;\n    \
         static constexpr auto cleanup = &dz_drop_worker_statics__;\n    \
         register_thread_cleanup(cleanup);\n{build}}}\n"
    )
}

/// An absolute C++ name for a Dazzle module, for example `::dz::engine::render`.
fn qualified_namespace(module: &str) -> String {
    format!("::dz::{}", sanitize_path(module))
}

fn namespace_open(module: &str) -> String {
    let mut s = String::from("namespace dz {\n");
    for part in module_parts(module) {
        let _ = writeln!(s, "namespace {part} {{");
    }
    s
}

fn namespace_close(module: &str) -> String {
    let mut s = String::new();
    for part in module_parts(module).into_iter().rev() {
        let _ = writeln!(s, "}}  // namespace {part}");
    }
    s.push_str("}  // namespace dz\n");
    s
}

fn file_stem(module: &str) -> String {
    module.replace("::", "_")
}

/// Quote already-decoded bytes as a C++ string literal.
///
/// The HIR holds the string's *value*, escapes applied, so this escapes rather than
/// re-escapes: whatever the source spelled, the bytes here are what the program means.
fn quote_cpp(text: &str) -> String {
    let mut out = String::from("\"");
    for b in text.bytes() {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x20..=0x7e => out.push(b as char),
            other => {
                // Hex escapes are greedy in C++, so close the literal after each one.
                let _ = write!(out, "\\x{other:02x}\"\"");
            }
        }
    }
    out.push('"');
    out
}

/// Order types so a struct is emitted after anything it stores by value.
/// Joins the elements a spread writes, so `emit_args` can tell them apart: a character no
/// C++ the emitter writes contains.
const SPREAD_SEP: &str = "\u{1f}";

/// How many elements a tuple type has, through references.
fn tuple_len(t: &Ty) -> usize {
    match t.peeled_refs() {
        Ty::Tuple(parts) => parts.len(),
        _ => 0,
    }
}

/// The member path to element `i` of a tuple of `n` elements: `.v3`, or past sixteen,
/// through the runtime's nested `more`, `.more.v1` (spec §5.4, §8.7).
fn tuple_member(mut i: usize, mut n: usize) -> String {
    let mut path = String::new();
    while n > 16 && i >= 16 {
        path.push_str(".more");
        i -= 16;
        n -= 16;
    }
    format!("{path}.v{i}")
}

/// A tuple's initialiser, its values in order: past sixteen, the rest in braces of their own
/// for the nested `more`.
fn tuple_braces(values: &[String]) -> String {
    if values.len() <= 16 {
        return values.join(", ");
    }
    format!("{}, {{{}}}", values[..16].join(", "), tuple_braces(&values[16..]))
}

/// Every named type `t` holds **by value**, with its arguments: what a declaration of `t`
/// needs declared first. A pointer or reference does not count — a forward declaration
/// would do — but an array, a tuple and an optional all store their element in place.
fn by_value_named(t: &Ty, out: &mut Vec<(SymbolId, Vec<Ty>)>) {
    match t {
        Ty::Named { sym, args } => out.push((*sym, args.clone())),
        Ty::Array { elem, .. } | Ty::Optional(elem) => by_value_named(elem, out),
        Ty::Tuple(parts) => {
            for p in parts {
                by_value_named(p, out);
            }
        }
        _ => {}
    }
}
