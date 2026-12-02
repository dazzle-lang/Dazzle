//! C11 code generation: the prototype that measures C against C++ (T-0338, D-0145).
//!
//! Not a copy of `dz_cpp`: almost every line there is shaped by what C++ does by itself
//! (destructors, references, methods, templates), so `dz_c` reads the same checked and
//! instantiated program and does those things itself, with `dz_cpp` as the reference for
//! what each construct means.
//!
//! **What it emits.** Every function reachable from `main`, found by following calls from
//! it, each once: a generic one at each set of arguments a call reaches it with, from the
//! concrete bodies `dz_mono` made. Standard C11 with no GNU extensions, so that any C
//! compiler takes it, TCC and MSVC included.
//!
//! **How it is laid out**, as the C++ build is (T-0338's like-for-like): a file per module
//! of the functions it declares, `<module>.c`, and one of the generic instances made from
//! its generics, `<module>.inst.c`; `dz_glue.c` for what is made per type (drops, copies,
//! defaults, trait tables) and the statics and `main`; and `dz_program.h`, the types and
//! every prototype, which each includes. The header lists them sorted and names a string
//! literal by its text, so an edit to one body changes that body's file and nothing else.
//!
//! **What it leaves out** (the prototype's limits, T-0338): whatever it meets that it does
//! not handle yet is listed by [`Emitted::unsupported`], and the build stops there.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Write;

use dz_check::{ItemSig, TypeTable};
use dz_hir::ty::Ty;
use dz_hir::{Body, BodyOwner, Hir};
use dz_project::{ModuleId, Workspace};
use dz_resolve::{Resolution, SymbolId};
use dz_span::SourceMap;

mod dyns;
mod glue;
mod ir;
mod lower;
mod num;
mod poly;
mod reflect;
mod runtime;
mod types;

use types::{sanitize, Types};

pub struct Emitted {
    /// Each file's name, relative to the output directory, and its text.
    pub files: Vec<(String, String)>,
    /// The `.c` files to compile.
    pub sources: Vec<String>,
    /// What the program uses that the prototype does not handle yet, once each.
    pub unsupported: Vec<String>,
}

/// A function to emit: its C name and the concrete body it is made from.
struct Request {
    name: String,
    body: Body,
    /// The file it goes in: its module's, or its module's instances file.
    file: String,
    /// The body is a method whose receiver is passed by pointer.
    kind: FnKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FnKind {
    Plain,
}

pub struct Gen<'a> {
    ws: &'a Workspace,
    res: &'a Resolution,
    table: &'a TypeTable,
    hir: &'a Hir,
    mono: &'a dz_mono::Mono,
    map: &'a SourceMap,
    types: Types,
    queue: VecDeque<Request>,
    requested: HashSet<String>,
    /// Every body asked for, by C name, so a call can read its callee's parameters.
    bodies: HashMap<String, Body>,
    /// Prototypes of every function, so any may call any.
    protos: Vec<String>,
    /// Each function's file, name and definition.
    defs: Vec<(String, String, String)>,
    /// The natives (`extern fn` of `std`) the program calls, by name.
    natives: HashSet<String>,
    /// Drop glue and other helpers made per type, by name.
    helpers: HashSet<String>,
    /// Functions made from one expression of another body, a default argument's: their
    /// value is their root, as a constant's is.
    value_fns: HashSet<String>,
    helper_protos: String,
    helper_defs: String,
    /// The trait tables, after the functions they point at are declared.
    vtable_defs: String,
    unsupported: Vec<String>,
    /// String literals, deduplicated.
    strings: HashMap<String, String>,
    /// Each literal's name and its text as C writes it.
    string_texts: HashMap<String, String>,
    line_directives: bool,
    /// The program's `static`s, and the statements that set them before `main`.
    statics: String,
    /// Every static: its getter, and what drops it at exit, if anything does.
    static_list: Vec<(SymbolId, String, Option<String>)>,
    /// The C headers the program calls into (spec §15.1), included as `import cpp` names
    /// them.
    headers: std::collections::BTreeSet<String>,
    /// The `parallel` blocks' calls so far, each a thunk and an argument struct of its own.
    jobs: usize,
    /// The types `typeof` has named, for the type table (spec §13).
    reflect: reflect::Reflection,
    /// Resets being made, and those found to be all zero (`reset_fn`).
    resets_zero: HashSet<String>,
}

#[allow(clippy::too_many_arguments)]
pub fn emit(
    ws: &Workspace,
    res: &Resolution,
    table: &TypeTable,
    hir: &Hir,
    mono: &dz_mono::Mono,
    map: &SourceMap,
    files: &HashMap<ModuleId, Vec<dz_resolve::ParsedFile>>,
    line_directives: bool,
) -> Emitted {
    let mut g = Gen {
        ws,
        res,
        table,
        hir,
        mono,
        map,
        types: Types::default(),
        queue: VecDeque::new(),
        requested: HashSet::new(),
        bodies: HashMap::new(),
        protos: Vec::new(),
        defs: Vec::new(),
        natives: HashSet::new(),
        helpers: HashSet::new(),
        value_fns: HashSet::new(),
        helper_protos: String::new(),
        helper_defs: String::new(),
        vtable_defs: String::new(),
        unsupported: Vec::new(),
        strings: HashMap::new(),
        string_texts: HashMap::new(),
        line_directives,
        statics: String::new(),
        static_list: Vec::new(),
        headers: Default::default(),
        jobs: 0,
        reflect: Default::default(),
        resets_zero: HashSet::new(),
    };
    let root = ws.root;
    let all_types = ws.module(root).build.type_info == dz_project::TypeInfo::All;
    reflect::read_facts(&mut g, files, all_types);
    let entry = res.lookup(root, "main").and_then(|sym| g.fn_name(sym, &[]));
    if entry.is_none() {
        g.unsupported(format!("module `{}` has no `main`", ws.module(root).name));
    }
    // A module of the program's own is emitted whole, as the C++ build emits it: every
    // function it declares, called or not, so that a module's file is the same size under
    // either backend and an edit is measured like for like (T-0338). `std` keeps to what is
    // reached; the C++ build compiles it once, into the user cache.
    let own: Vec<ModuleId> = (0..ws.modules().count())
        .map(|i| ModuleId(i as u32))
        .filter(|&m| m != ws.prelude && ws.module(m).foreign.is_none())
        .collect();
    g.request_modules(&own);
    // Every static of the program is built and dropped, read or not: its value may run
    // code, a `drop` that reports at exit, say (spec §7.7).
    let order = static_order(ws, res, hir);
    for &sym in &order {
        let ty = match table.get(sym) {
            Some(ItemSig::Static(t)) => t.clone(),
            _ => continue,
        };
        let _ = g.static_place(sym, &ty);
    }
    while let Some(req) = g.queue.pop_front() {
        g.function(req);
        g.define_pending();
    }
    // The type table, once every `typeof` is known; the types it holds are defined with the
    // rest.
    let type_table = reflect::table(&mut g);
    g.define_pending();

    // The header: what every file needs to call any function, in an order that does not
    // move when a body changes.
    let mut header = String::new();
    header.push_str("// Generated by the Dazzle compiler's C backend (T-0338). Do not edit.\n");
    header.push_str("#ifndef DZ_PROGRAM_H\n#define DZ_PROGRAM_H\n#include \"dz_rt.h\"\n");
    for h in &g.headers {
        let _ = writeln!(header, "#include <{h}>");
    }
    header.push_str("\n// --- types\n");
    header.push_str(&g.types.forward);
    header.push('\n');
    header.push_str(&g.types.definitions);
    header.push_str(&g.types.late);
    header.push_str("\n// --- functions\n");
    let mut protos = g.protos.clone();
    protos.sort();
    protos.dedup();
    for p in &protos {
        let _ = writeln!(header, "{p}");
    }
    // What is made per type lives in `dz_glue.c`, called from every file, so it is not
    // `static` once the program is more than one file.
    let helper_protos: Vec<String> = g
        .helper_protos
        .lines()
        .map(|l| l.strip_prefix("static ").unwrap_or(l).to_owned())
        .collect();
    let mut sorted = helper_protos.clone();
    sorted.sort();
    for p in &sorted {
        let _ = writeln!(header, "{p}");
    }
    let mut natives: Vec<&String> = g.natives.iter().collect();
    natives.sort();
    for n in natives {
        match runtime::native_proto(n) {
            Some(p) => {
                let _ = writeln!(header, "{p}");
            }
            None => g.unsupported.push(format!("the native function `{n}`")),
        }
    }
    // The trait tables, defined in `dz_glue.c`.
    let mut tables: Vec<String> = Vec::new();
    let mut table_defs = String::new();
    for l in g.vtable_defs.lines() {
        let l = l.strip_prefix("static ").unwrap_or(l);
        if let Some((decl, _)) = l.split_once(" = ") {
            tables.push(format!("extern {decl};"));
        }
        let _ = writeln!(table_defs, "{l}");
    }
    tables.sort();
    for t in &tables {
        let _ = writeln!(header, "{t}");
    }
    header.push_str("\n#endif\n");

    // The glue: per-type helpers, the trait tables, the statics, `main`.
    let mut glue = String::from("// --- statics\n");
    glue.push_str(&g.statics);
    glue.push('\n');
    for l in g.helper_defs.lines() {
        let l = if l.starts_with("static ") && l.ends_with('{') {
            l.strip_prefix("static ").unwrap_or(l)
        } else {
            l
        };
        let _ = writeln!(glue, "{l}");
    }
    glue.push_str(&table_defs);
    glue.push_str(&type_table);
    // Built in `static_order`; dropped in reverse, after `main` returns or on `exit`.
    let rank: HashMap<SymbolId, usize> = order.iter().enumerate().map(|(i, s)| (*s, i)).collect();
    let mut list = g.static_list.clone();
    list.sort_by_key(|(sym, ..)| rank.get(sym).copied().unwrap_or(usize::MAX));
    // A thread's own statics, dropped as it ends (spec §7.7): the runtime calls this from
    // every thread that built one, but the main thread, whose go with the rest at exit.
    glue.push_str("\nvoid dz_thread_statics_drop(void) {\n");
    for (sym, _, drop) in list.iter().rev() {
        if let (true, Some(d)) = (g.table.is_thread_local(*sym), drop) {
            let _ = writeln!(glue, "    {d}");
        }
    }
    glue.push_str("}\n");
    if let Some(entry) = entry {
        glue.push_str("\nstatic void dz_statics_init(void) {\n");
        for (_, get, _) in &list {
            let _ = writeln!(glue, "    (void){get}();");
        }
        glue.push_str("}\n\nstatic void dz_statics_drop(void) {\n");
        for (_, _, drop) in list.iter().rev() {
            if let Some(d) = drop {
                let _ = writeln!(glue, "    {d}");
            }
        }
        glue.push_str("}\n");
        let _ = write!(
            glue,
            "\nint main(int argc, char** argv) {{\n    dz_process_start(argc, argv);\n    dz_statics_init();\n    atexit(dz_statics_drop);\n    {entry}();\n    return 0;\n}}\n"
        );
    }

    // Each module's file and instances file: its functions, sorted by name.
    let mut by_file: std::collections::BTreeMap<String, Vec<(String, String)>> = Default::default();
    for (file, name, def) in std::mem::take(&mut g.defs) {
        by_file.entry(file).or_default().push((name, def));
    }
    // A program that runs anything at the same time counts `Rc`s with atomics (spec §22.4).
    let rt_c = if dz_check::runs_in_parallel(res, hir) {
        runtime::RT_C.replacen("#define DZ_PARALLEL 0\n", "#define DZ_PARALLEL 1\n", 1)
    } else {
        runtime::RT_C.to_owned()
    };
    let mut files = vec![
        ("dz_rt.h".to_owned(), runtime::RT_H.to_owned()),
        ("dz_rt.c".to_owned(), rt_c),
        ("dz_program.h".to_owned(), header),
    ];
    let mut sources = vec!["dz_rt.c".to_owned()];
    let prelude = "// Generated by the Dazzle compiler's C backend (T-0338). Do not edit.\n#include \"dz_program.h\"\n";
    let with_strings = |body: String| -> String {
        let mut text = String::from(prelude);
        // The literals this file names, each defined once in it.
        let mut used: Vec<&str> = Vec::new();
        let mut rest = body.as_str();
        while let Some(i) = rest.find("dz_s_") {
            let name = &rest[i..(i + 21).min(rest.len())];
            if name.len() == 21 && g.string_texts.contains_key(name) && !used.contains(&name) {
                used.push(name);
            }
            rest = &rest[i + 5..];
        }
        used.sort();
        for n in used {
            let _ = writeln!(text, "static const char {n}[] = \"{}\";", g.string_texts[n]);
        }
        text.push('\n');
        text.push_str(&body);
        text
    };
    for (file, mut fns) in by_file {
        fns.sort_by(|a, b| a.0.cmp(&b.0));
        let mut body = String::new();
        for (_, def) in fns {
            body.push_str(&def);
            body.push('\n');
        }
        files.push((file.clone(), with_strings(body)));
        sources.push(file);
    }
    files.push(("dz_glue.c".to_owned(), with_strings(glue)));
    sources.push("dz_glue.c".to_owned());

    let mut unsupported = g.unsupported;
    let mut seen = HashSet::new();
    unsupported.retain(|u| seen.insert(u.clone()));
    Emitted { files, sources, unsupported }
}

/// Whether `b` names no type parameter: its parameters, locals, result and expressions.
fn concrete(b: &Body) -> bool {
    !b.ret.has_params()
        && b.locals.iter().all(|l| !l.ty.has_params())
        && b.exprs.iter().all(|e| !e.ty.has_params())
}

/// The program's statics in the order they are built (spec §7.7): `std`'s first, then a
/// module's after those of the modules it uses, and within a module in order of declaration.
fn static_order(ws: &Workspace, res: &Resolution, hir: &Hir) -> Vec<SymbolId> {
    fn visit(ws: &Workspace, m: ModuleId, seen: &mut HashSet<ModuleId>, order: &mut Vec<ModuleId>) {
        if !seen.insert(m) || ws.module(m).foreign.is_some() {
            return;
        }
        for dep in &ws.module(m).deps {
            visit(ws, dep.module, seen, order);
        }
        order.push(m);
    }
    let (mut seen, mut modules) = (HashSet::from([ws.prelude]), vec![ws.prelude]);
    visit(ws, ws.root, &mut seen, &mut modules);
    let rank: HashMap<ModuleId, usize> = modules.iter().enumerate().map(|(i, m)| (*m, i)).collect();
    let mut statics: Vec<SymbolId> = hir
        .bodies()
        .filter_map(|(_, b)| match b.owner {
            BodyOwner::Static(sym) => Some(sym),
            _ => None,
        })
        .filter(|sym| rank.contains_key(&res.symbol(*sym).module))
        .collect();
    statics.sort_by_key(|sym| {
        let s = res.symbol(*sym);
        (rank[&s.module], s.file, s.span.start)
    });
    statics
}

impl<'a> Gen<'a> {
    /// Asks for every function, method, constructor and implementation method declared in
    /// `modules` that is not generic: one with type parameters is emitted per instance, when
    /// a call reaches it.
    fn request_modules(&mut self, modules: &[ModuleId]) {
        let hir = self.hir;
        for (_, b) in hir.bodies() {
            let Some(m) = self.res.module_of_file(b.file) else { continue };
            if !modules.contains(&m) || !concrete(b) {
                continue;
            }
            match &b.owner {
                BodyOwner::Fn(sym) => {
                    let _ = self.fn_name(*sym, &[]);
                }
                BodyOwner::Method { owner, name } if !self.table.is_generic(*owner) => {
                    // A `virtual` with no body has nothing to emit: only its overrides are
                    // ever called (spec §7.3).
                    let abstract_method = self
                        .table
                        .struct_sig(*owner)
                        .and_then(|s| s.methods.get(name))
                        .is_some_and(|m| !m.has_body);
                    if !abstract_method {
                        let _ = self.member_name(*owner, &[], &b.owner, &sanitize(name));
                    }
                }
                BodyOwner::Ctor { owner, index } if !self.table.is_generic(*owner) => {
                    let _ = self.member_name(*owner, &[], &b.owner, &format!("new{index}"));
                }
                BodyOwner::ImplMethod { imp, name } => {
                    let imp = *imp as usize;
                    if self.table.impls()[imp].generics.is_empty() {
                        let _ = self.impl_fn_name(imp, &HashMap::new(), name, &[]);
                    }
                }
                _ => {}
            }
        }
    }

    fn unsupported(&mut self, what: String) {
        self.unsupported.push(what);
    }

    /// A module's name as part of a C identifier.
    fn module_c(&self, m: ModuleId) -> String {
        sanitize(&self.ws.module(m).name.replace("::", "_"))
    }

    /// The name of a type's functions: its module, its name and its arguments.
    fn owner_c(&self, owner: SymbolId, args: &[Ty]) -> String {
        self.mangle(&Ty::Named { sym: owner, args: args.to_vec() })
    }

    /// Asks for `body` to be emitted under `name`, once.
    fn request(&mut self, name: String, body: &Body) -> String {
        if self.requested.insert(name.clone()) {
            // A body the checker wrote is the module's own; one `dz_mono` made from a
            // generic is an instance.
            let own = self.hir.find(&body.owner).is_some_and(|b| std::ptr::eq(b, body));
            let module = self.res.module_of_file(body.file).unwrap_or(self.ws.root);
            let stem = self.ws.module(module).name.replace("::", "_");
            let file = if own { format!("{stem}.c") } else { format!("{stem}.inst.c") };
            self.bodies.insert(name.clone(), body.clone());
            self.queue.push_back(Request {
                name: name.clone(),
                body: body.clone(),
                file,
                kind: FnKind::Plain,
            });
        }
        name
    }

    /// The C function for free function `sym` at `args`, asking for it to be emitted.
    /// `None` when it has no body to emit.
    fn fn_name(&mut self, sym: SymbolId, args: &[Ty]) -> Option<String> {
        let s = self.res.symbol(sym);
        // A function of an imported header is the header's own, by its own name (spec §15.1).
        if let Some(f) = &self.ws.module(s.module).foreign {
            self.headers.extend(f.header.requested.iter().cloned());
            return Some(s.name.clone());
        }
        if let Some(ItemSig::Fn(sig)) = self.table.get(sym) {
            if !sig.has_body {
                // An `extern fn` of `std` is a native of the runtime's (spec §7.2, §16.4);
                // any other is C's own function, by its own name.
                if s.module == self.ws.prelude {
                    self.natives.insert(s.name.clone());
                    return Some(format!("dz_native_{}", s.name));
                }
                return Some(s.name.clone());
            }
        }
        let base = format!("{}__{}", self.module_c(s.module), sanitize(&s.name));
        if args.is_empty() {
            let body = self.hir.find(&BodyOwner::Fn(sym))?;
            Some(self.request(base, body))
        } else {
            let name = format!(
                "{base}__{}",
                args.iter().map(|a| self.mangle(a)).collect::<Vec<_>>().join("_")
            );
            let inst = self.mono.instance(sym, args)?;
            let body = inst.find(&BodyOwner::Fn(sym))?;
            Some(self.request(name, body))
        }
    }

    /// The C function for member `owner` of type `owner_sym` at `args`: a method, a
    /// constructor, `drop` or `copy`.
    fn member_name(
        &mut self,
        owner_sym: SymbolId,
        args: &[Ty],
        member: &BodyOwner,
        suffix: &str,
    ) -> Option<String> {
        let name = format!("{}__{}", self.owner_c(owner_sym, args), suffix);
        if self.requested.contains(&name) {
            return Some(name);
        }
        let body = if args.is_empty() || !self.table.is_generic(owner_sym) {
            self.hir.find(member)?
        } else {
            self.mono.instance(owner_sym, args)?.find(member)?
        };
        Some(self.request(name, body))
    }

    /// A method with type parameters of its own, at `method_args`.
    fn method_instance_name(
        &mut self,
        owner: SymbolId,
        owner_args: &[Ty],
        name: &str,
        method_args: &[Ty],
    ) -> Option<String> {
        let margs: Vec<String> = method_args.iter().map(|a| self.mangle(a)).collect();
        let cname =
            format!("{}__{}__{}", self.owner_c(owner, owner_args), sanitize(name), margs.join("_"));
        if self.requested.contains(&cname) {
            return Some(cname);
        }
        let inst = self.mono.method_instance(owner, owner_args, name, method_args)?;
        let body = inst.body.clone();
        Some(self.request(cname, &body))
    }

    /// The function implementation `imp` has for `method`, with the implementation's
    /// parameters at `map`.
    fn impl_fn_name(
        &mut self,
        imp: usize,
        map: &HashMap<u32, Ty>,
        method: &str,
        method_args: &[Ty],
    ) -> Option<String> {
        let sig = &self.table.impls()[imp];
        let self_ty = self.table.subst(&sig.self_ty, map);
        let trait_name = sanitize(&self.res.symbol(sig.trait_ref.trait_sym).name);
        let trait_args: Vec<String> = sig
            .trait_ref
            .args
            .iter()
            .map(|a| self.mangle(&self.table.subst_with(a, map, Some(&self_ty))))
            .collect();
        let impl_args: Vec<Ty> = sig
            .generics
            .iter()
            .map(|g| map.get(&g.param.id).cloned().unwrap_or(Ty::Error))
            .collect();
        let mut name = format!(
            "{}__{}{}__{}",
            self.mangle(&self_ty),
            trait_name,
            if trait_args.is_empty() {
                String::new()
            } else {
                format!("_{}", trait_args.join("_"))
            },
            sanitize(method)
        );
        if !method_args.is_empty() {
            let margs: Vec<String> = method_args.iter().map(|a| self.mangle(a)).collect();
            let _ = write!(name, "__{}", margs.join("_"));
        }
        if self.requested.contains(&name) {
            return Some(name);
        }
        let owner = BodyOwner::ImplMethod { imp: imp as u32, name: method.to_owned() };
        let body = if !method_args.is_empty() {
            let mi = self.mono.module(sig.module).and_then(|m| {
                m.impl_methods.iter().find(|i| {
                    i.imp == imp
                        && i.name == method
                        && i.impl_args == impl_args
                        && i.args == method_args
                })
            });
            let mi = match mi {
                Some(mi) => mi,
                None => {
                    self.mono.by_module.values().flat_map(|m| m.impl_methods.iter()).find(|i| {
                        i.imp == imp
                            && i.name == method
                            && i.impl_args == impl_args
                            && i.args == method_args
                    })?
                }
            };
            mi.body.clone()
        } else if sig.generics.is_empty() {
            match self.hir.find(&owner) {
                Some(b) => b.clone(),
                // A default the implementation inherits from its trait (spec §7.6).
                None => self
                    .mono
                    .by_module
                    .values()
                    .flat_map(|m| m.defaults.iter())
                    .find(|b| b.owner == owner)?
                    .clone(),
            }
        } else {
            self.mono.impl_instance(imp, &impl_args)?.find(&owner)?.clone()
        };
        Some(self.request(name, &body))
    }

    /// Emits one function: its prototype, and its definition lowered from its body.
    fn function(&mut self, req: Request) {
        let _ = req.kind;
        let lowered = lower::lower(self, &req.body, &req.name);
        self.protos.push(format!("{};", lowered.proto));
        self.defs.push((req.file, req.name, lowered.def));
    }

    /// A string literal's bytes as a static array, shared by every use of the same text in
    /// a file. Named by its text, so the name does not depend on what else the program says.
    fn string_literal(&mut self, bytes: &str) -> String {
        if let Some(n) = self.strings.get(bytes) {
            return n.clone();
        }
        // FNV-1a: the same in every build, unlike `std`'s hasher.
        let mut h: u64 = 0xCBF2_9CE4_8422_2325;
        for b in bytes.bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01B3);
        }
        let name = format!("dz_s_{h:016x}");
        let mut lit = String::new();
        for b in bytes.bytes() {
            match b {
                b'"' => lit.push_str("\\\""),
                b'\\' => lit.push_str("\\\\"),
                b'\n' => lit.push_str("\\n"),
                b'\t' => lit.push_str("\\t"),
                b'\r' => lit.push_str("\\r"),
                0x20..=0x7e => lit.push(b as char),
                _ => {
                    let _ = write!(lit, "\\{b:03o}");
                }
            }
        }
        self.string_texts.insert(name.clone(), lit);
        self.strings.insert(bytes.to_owned(), name.clone());
        name
    }
}
