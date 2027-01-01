//! Monomorphization (spec §8.4, §17.1).
//!
//! Generic bodies were checked once, at their definition, against their bounds (§8.1).
//! What remains is to decide which instantiations exist and to produce a concrete copy of
//! each body for codegen — and that is all this crate does. It reports nothing about the
//! bodies themselves: a mistake inside a generic was reported where it was written, and
//! reporting it again per instantiation is exactly what §8.6 rules out.
//!
//! The copies are ordinary [`Body`] values with every type substituted, so codegen emits an
//! instance with the same code it uses for any other body and never has to know it is
//! looking at one. A `#for` over a type's fields is written out here too, since here the type
//! is known (`fields.rs`, spec §13.6). What this crate reports is what only an instance can
//! answer: instantiation that would never end (DZ0536), a default a type has not (DZ0590), and
//! a field a `#for` cannot go over.
//!
//! Instances are collected **per module**: each module gets every instantiation reachable
//! from its own non-generic code. Two modules that both use `Buffer<f32>` therefore both
//! list it, and codegen emits it once per header under an include guard in the generic's
//! own namespace, so the two agree on one type.
//!
//! Four things are instantiated: generic types, generic functions, generic implementations
//! (`impl<T: Inspect> Inspect for Buffer<T>`, spec §7.6) — because an implementation's
//! methods are free functions of their own in the output — and methods with type parameters
//! of their own (`fn fold<A>(&self, …)`, §8.1), one per call's arguments.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use dz_check::{NoDefault, TraitRef, TypeTable};
use dz_diag::{codes, Diagnostic, Diagnostics};
use dz_hir::ty::{self, Ty};
use dz_hir::{Body, BodyOwner, Callee, ExprKind, Hir, StmtKind};
use dz_project::ModuleId;
use dz_resolve::{Resolution, SymbolId, SymbolKind};
use dz_span::{FileId, SourceMap, Span};

mod fields;
mod graph;
mod main_thread;

use dz_check::walk::endless;
pub use dz_check::walk::{MAX_DEPTH, MAX_PARTS};

/// One generic declaration applied to concrete arguments, with the concrete copy of every
/// body it needs: a function's one body, or all of a type's members.
pub struct Instance {
    pub sym: SymbolId,
    pub args: Vec<Ty>,
    pub bodies: Vec<Body>,
    /// The program's text that asked for it first, through `std`'s or not.
    pub at: (FileId, Span),
}

impl Instance {
    pub fn find(&self, owner: &BodyOwner) -> Option<&Body> {
        self.bodies.iter().find(|b| &b.owner == owner)
    }
}

/// One generic implementation applied to concrete arguments — one per parameter of the
/// `impl`, in declaration order — with its methods and the trait's defaults it inherits.
pub struct ImplInstance {
    pub imp: usize,
    pub args: Vec<Ty>,
    pub bodies: Vec<Body>,
    /// As [`Instance::at`].
    pub at: (FileId, Span),
}

impl ImplInstance {
    pub fn find(&self, owner: &BodyOwner) -> Option<&Body> {
        self.bodies.iter().find(|b| &b.owner == owner)
    }
}

/// A method with type parameters of its own, `fn map<U>(&self, …)`, applied to concrete
/// arguments: the type's (`owner_args`, empty unless the type is generic) and the method's
/// (`args`). One body, owned by the method as the template is (spec §8.1, §8.4).
pub struct MethodInstance {
    pub owner: SymbolId,
    pub owner_args: Vec<Ty>,
    pub name: String,
    pub args: Vec<Ty>,
    pub body: Body,
    /// As [`Instance::at`].
    pub at: (FileId, Span),
}

/// A trait's method with type parameters of its own, `fn write<T>(&mut self, v: T)`, as one
/// implementation has it at concrete arguments: the implementation's (`impl_args`, empty
/// unless the `impl` is generic) and the method's (`args`). The body is the implementation's
/// own method, or the trait's default for that implementer (D-0108, spec §8.4).
pub struct ImplMethodInstance {
    pub imp: usize,
    pub impl_args: Vec<Ty>,
    pub name: String,
    pub args: Vec<Ty>,
    pub body: Body,
    /// As [`Instance::at`].
    pub at: (FileId, Span),
}

#[derive(Default)]
pub struct ModuleInstances {
    /// Generic structs, in discovery order. Codegen orders them by layout dependency.
    pub types: Vec<Instance>,
    pub fns: Vec<Instance>,
    pub impls: Vec<ImplInstance>,
    pub methods: Vec<MethodInstance>,
    pub impl_methods: Vec<ImplMethodInstance>,
    /// The trait defaults each of the module's non-generic implementations inherits rather
    /// than writing (spec §7.6), one concrete body each, owned by the implementation.
    pub defaults: Vec<Body>,
    /// The module's bodies that are not generic and have a `#for` over a type's fields, with
    /// it written out: what codegen reads in place of the ones that were checked (§13.6).
    pub unrolled: Vec<Body>,
}

pub struct Mono {
    pub by_module: HashMap<ModuleId, ModuleInstances>,
    pub diagnostics: Diagnostics,
    /// The methods of generic structs the program calls; an instance outside `std` has
    /// only those (T-0199).
    pub called: Called,
    /// Where each instance is in `by_module`, by its declaration, so codegen can find the
    /// instance a call reaches without scanning every module's: that scan, for each body
    /// emitted, grew with the square of the program (T-0187).
    index: Index,
    /// Only some modules were instantiated.
    partial: bool,
    /// What codegen asked for was not among them ([`Mono::missed`]).
    missed: std::sync::atomic::AtomicBool,
}

/// An instance of a function or type: its arguments, its module, whether it is a type, and
/// its position there.
type At = (Vec<Ty>, ModuleId, bool, usize);

/// Positions in `by_module`, by the declaration (or implementation) each instance is of.
#[derive(Default)]
struct Index {
    /// A generic function's or type's instances, the first at each of its arguments:
    /// (arguments, module, is it a type, position). The arguments are here so that finding
    /// one looks no module up until it is found, which was a twentieth of a 100-module
    /// front end.
    instances: HashMap<SymbolId, Vec<At>>,
    impls: HashMap<usize, Vec<(ModuleId, usize)>>,
    methods: HashMap<SymbolId, Vec<(ModuleId, usize)>>,
}

impl Index {
    fn of(by_module: &HashMap<ModuleId, ModuleInstances>) -> Index {
        let mut ix = Index::default();
        let mut add = |inst: &Instance, at: (ModuleId, bool, usize)| {
            let list = ix.instances.entry(inst.sym).or_default();
            if !list.iter().any(|(args, ..)| *args == inst.args) {
                list.push((inst.args.clone(), at.0, at.1, at.2));
            }
        };
        for (&m, mi) in by_module {
            for (i, inst) in mi.fns.iter().enumerate() {
                add(inst, (m, false, i));
            }
            for (i, inst) in mi.types.iter().enumerate() {
                add(inst, (m, true, i));
            }
        }
        for (&m, mi) in by_module {
            for (i, inst) in mi.impls.iter().enumerate() {
                ix.impls.entry(inst.imp).or_default().push((m, i));
            }
            for (i, inst) in mi.methods.iter().enumerate() {
                ix.methods.entry(inst.owner).or_default().push((m, i));
            }
        }
        ix
    }
}

impl Mono {
    pub fn module(&self, m: ModuleId) -> Option<&ModuleInstances> {
        self.by_module.get(&m)
    }

    /// Whether an instance was asked for and not found while only some modules were
    /// instantiated: it may be one of another module's, so what was lowered from these is
    /// wrong or missing something, and is lowered again from every module's (T-1141).
    pub fn missed(&self) -> bool {
        self.missed.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// `found`, noted if there is none ([`Mono::missed`]).
    fn noted<T>(&self, found: Option<T>) -> Option<T> {
        if found.is_none() && self.partial {
            self.missed.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        found
    }

    /// The instance of generic function or type `sym` at `args`, from whichever module asked
    /// for it.
    pub fn instance(&self, sym: SymbolId, args: &[Ty]) -> Option<&Instance> {
        let at = self.index.instances.get(&sym);
        let at = self.noted(at.and_then(|at| at.iter().find(|(a, ..)| a == args)));
        let (_, m, is_type, i) = at?;
        let mi = &self.by_module[m];
        Some(if *is_type { &mi.types[*i] } else { &mi.fns[*i] })
    }

    /// The instance of implementation `imp` at `args`.
    pub fn impl_instance(&self, imp: usize, args: &[Ty]) -> Option<&ImplInstance> {
        let mut at = self.index.impls.get(&imp).into_iter().flatten();
        self.noted(at.find_map(|&(m, i)| {
            let inst = &self.by_module[&m].impls[i];
            (inst.args == args).then_some(inst)
        }))
    }

    /// The instance of implementation `imp`'s generic method `name`, the implementation at
    /// `impl_args` and the method at `args`: from the implementation's module if it has one.
    pub fn impl_method_instance(
        &self,
        (imp, home): (usize, ModuleId),
        impl_args: &[Ty],
        name: &str,
        args: &[Ty],
    ) -> Option<&ImplMethodInstance> {
        let of = |m: &&ImplMethodInstance| {
            m.imp == imp && m.name == name && m.impl_args == impl_args && m.args == args
        };
        let own = self.module(home).and_then(|m| m.impl_methods.iter().find(of));
        let any = || self.by_module.values().flat_map(|m| &m.impl_methods).find(of);
        self.noted(own.or_else(any))
    }

    /// The body `owner`, a method an implementation that is not generic inherits from its
    /// trait.
    pub fn inherited(&self, owner: &BodyOwner) -> Option<&Body> {
        self.noted(self.by_module.values().flat_map(|m| &m.defaults).find(|b| b.owner == *owner))
    }

    /// The instance of `owner`'s generic method `name`, the type at `owner_args` and the
    /// method at `args`.
    pub fn method_instance(
        &self,
        owner: SymbolId,
        owner_args: &[Ty],
        name: &str,
        args: &[Ty],
    ) -> Option<&MethodInstance> {
        let mut at = self.index.methods.get(&owner).into_iter().flatten();
        self.noted(at.find_map(|&(m, i)| {
            let inst = &self.by_module[&m].methods[i];
            (inst.name == name && inst.owner_args == owner_args && inst.args == args)
                .then_some(inst)
        }))
    }
}

/// Whether a rule the checker asks of a generic body once, not knowing its `T`, has to be asked of
/// the program's instances ([`check_instances`]).
pub fn instances_concerned(res: &Resolution, table: &TypeTable) -> bool {
    main_thread::concerns(res, table)
}

/// The constructors that run a default of the main thread's and do not say so (spec §22.5), where
/// [`instances_concerned`].
pub fn check_constructors(res: &Resolution, table: &TypeTable, hir: &Hir) -> Diagnostics {
    main_thread::constructors(res, table, hir)
}

/// Whether the program may have an instance [`check_instances`] would blame. It is a quick look, for
/// a check that would otherwise write every instance out to ask; a build has them.
pub fn instances_suspected(res: &Resolution, table: &TypeTable, hir: &Hir) -> bool {
    main_thread::may_be_chosen(res, table, hir)
}

/// What only an instance can answer of the thread it runs on (spec §22). `mono` holds every
/// instance the modules in `only` reach, with its bodies, so it is not [`diagnose_only`]'s.
pub fn check_instances(
    res: &Resolution,
    table: &TypeTable,
    hir: &Hir,
    mono: &Mono,
    only: Option<&HashSet<ModuleId>>,
) -> Diagnostics {
    main_thread::check(&graph::Graph::of(res, table, hir, mono, only))
}

/// Collect every instantiation each module needs (spec §8.4).
pub fn monomorphize(res: &Resolution, table: &TypeTable, hir: &Hir) -> Mono {
    monomorphize_only(res, table, hir, None)
}

/// [`monomorphize`], for the modules in `only`, or every module for `None`. Each module's
/// instances are found from its own bodies and the templates they reach, so a module whose
/// C++ is not written again needs none (T-0197).
pub fn monomorphize_only(
    res: &Resolution,
    table: &TypeTable,
    hir: &Hir,
    only: Option<&std::collections::HashSet<ModuleId>>,
) -> Mono {
    monomorphize_with(res, table, hir, only, None, None)
}

/// [`monomorphize_only`], for the editor: what instantiation says, without the concrete
/// copies it makes for codegen, which are not kept, and asking again for what walks of
/// `std`'s templates kept in `memo` asked for rather than making them (T-0023). The caller
/// has started `memo` with [`Memo::begin`]. Given the program's `texts`, the program's own
/// walks are kept too, each under its body's text (T-0428).
pub fn diagnose_only(
    res: &Resolution,
    table: &TypeTable,
    hir: &Hir,
    only: Option<&std::collections::HashSet<ModuleId>>,
    memo: &mut Memo,
    texts: Option<&SourceMap>,
) -> Mono {
    let cell = RefCell::new(std::mem::take(memo));
    let mono = monomorphize_with(res, table, hir, only, Some(&cell), texts);
    *memo = cell.into_inner();
    mono
}

fn monomorphize_with(
    res: &Resolution,
    table: &TypeTable,
    hir: &Hir,
    only: Option<&std::collections::HashSet<ModuleId>>,
    memo: Option<&RefCell<Memo>>,
    texts: Option<&SourceMap>,
) -> Mono {
    let std_files: HashSet<FileId> =
        res.symbols.iter().filter(|s| s.module == res.prelude).map(|s| s.file).collect();
    // A type's member bodies, by type, and an implementation's, by implementation, so an
    // instance can find all of them at once.
    let mut members: HashMap<SymbolId, Vec<&Body>> = HashMap::new();
    let mut impl_members: HashMap<usize, Vec<&Body>> = HashMap::new();
    for (_, b) in hir.bodies() {
        match &b.owner {
            // A trait's default arguments are read by the trait object's handle, never
            // instantiated as a member.
            BodyOwner::Fn(_)
            | BodyOwner::Const(_)
            | BodyOwner::Static(_)
            | BodyOwner::TraitDefaults { .. }
            | BodyOwner::AssocConst { .. } => {}
            BodyOwner::ImplMethod { imp, .. } => {
                impl_members.entry(*imp as usize).or_default().push(b)
            }
            other => {
                if let Some(sym) = owner_sym(other) {
                    members.entry(sym).or_default().push(b);
                }
            }
        }
    }

    // From the whole program whatever `only` says, since every module's headers must agree.
    let called = called_methods(res, table, hir);
    // In the editor, a module's instances are made again only when what they depend on
    // changed: its seeds, which methods instances have, or a generic body (T-0428).
    let context = memo.zip(texts).map(|(_, texts)| {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for (_, b) in hir.bodies() {
            if is_template(table, &b.owner) && !std_files.contains(&b.file) {
                program_key(texts, b).hash(&mut h);
            }
        }
        (called.fingerprint(res), h.finish())
    });
    let same_context = match (memo, &context) {
        (Some(memo), Some(context)) => {
            let mut memo = memo.borrow_mut();
            let same = memo.context == *context;
            memo.context = context.clone();
            same
        }
        _ => false,
    };
    let mut by_module = HashMap::new();
    let mut diagnostics = Diagnostics::new();
    let modules: Vec<ModuleId> = {
        let mut ms: Vec<ModuleId> = res.symbols.iter().map(|s| s.module).collect();
        ms.sort_by_key(|m| m.0);
        ms.dedup();
        ms
    };

    for m in modules.into_iter().filter(|m| only.is_none_or(|only| only.contains(m))) {
        let make = || Worklist {
            table,
            hir,
            res,
            members: &members,
            impl_members: &impl_members,
            called: (m != res.prelude).then_some(&called),
            only,
            outside: HashSet::new(),
            outside_impls: HashSet::new(),
            out: ModuleInstances::default(),
            requested: Vec::new(),
            requested_by: HashMap::new(),
            memo,
            recording: None,
            std_files: &std_files,
            texts,
            asked_at: None,
            requested_impls: Vec::new(),
            requested_methods: Vec::new(),
            requested_impl_methods: Vec::new(),
            queue: Vec::new(),
            diags: Diagnostics::new(),
            too_deep: false,
            dry: false,
        };
        let mut w = make();
        // Where the module may be left as it was, its seeds are first only listed, not asked
        // for: asked for again only if they differ, in the order a fresh walk asks (T-0428).
        w.dry = same_context;

        // What the seeds ask for, where it may be compared with last time's.
        if context.is_some() {
            w.recording = Some(Vec::new());
        }
        w.seed(m);

        // Seeds asked the same as last time, when they and what came of them said nothing:
        // nothing new is made, and nothing is said.
        let seeds = w.recording.take().filter(|_| w.diags.is_empty()).map(|mut asked| {
            for a in &mut asked {
                *a.place() = (FileId(0), Span::DUMMY);
            }
            asked
        });
        if let (Some(memo), Some(seeds)) = (memo, &seeds) {
            if same_context && memo.borrow().seeds.get(&m) == Some(seeds) {
                memo.borrow_mut().unchanged += 1;
                continue;
            }
        }
        if w.dry {
            w = make();
            w.seed(m);
        }
        w.drain();
        if let Some(memo) = memo {
            let mut memo = memo.borrow_mut();
            match seeds.filter(|_| w.diags.is_empty()) {
                Some(seeds) => memo.seeds.insert(m, seeds),
                None => memo.seeds.remove(&m),
            };
        }
        diagnostics.extend(w.diags);
        let o = &w.out;
        if !o.types.is_empty()
            || !o.fns.is_empty()
            || !o.impls.is_empty()
            || !o.methods.is_empty()
            || !o.impl_methods.is_empty()
            || !o.defaults.is_empty()
            || !o.unrolled.is_empty()
        {
            by_module.insert(m, w.out);
        }
    }

    let index = Index::of(&by_module);
    let partial = only.is_some();
    Mono { by_module, diagnostics, called, index, partial, missed: Default::default() }
}

/// Which methods of generic structs the program calls (T-0199).
///
/// An instance used to have every method of its generic, declared in each header that needs
/// it and defined in one module's file, whatever the program called. A `List<T>` has about
/// forty-five, and a module file's headers can hold hundreds of instances: in a 100-module
/// project, parsing those declarations was two thirds of what each file spent on classes.
/// C++ parses `std::vector` once and instantiates the members a file uses.
///
/// So an instance has the methods something calls, found from the whole program, whatever
/// the type arguments: every body but those methods' own is a root, and a method's body
/// counts once the method is called, from a root or from a method already counted. A
/// method is named by the struct that declares it and its name, overloads together, so a
/// call through a derived struct counts for its base.
///
/// Kept whatever is called: a `virtual` or `override` method, which a table of them names;
/// constructors, `drop`, `copy` and constants, which are not methods here; a method with
/// type parameters of its own, instantiated per call already (§8.1); and every method of an
/// instance `std` itself holds, since `std`'s files are shared by every program (T-0182).
///
/// The set is the same in every module, since the header of each one that uses an instance
/// carries the instance, under one include guard, and the first one a file includes is the
/// one it gets. A change to it changes those headers, which the incremental build knows from
/// `fingerprint` (`crates/dz/src/reuse.rs`).
#[derive(Default)]
pub struct Called {
    /// The methods called, by the struct declaring the method and its name before any `#n`
    /// of an overload.
    names: std::collections::HashSet<(SymbolId, String)>,
    /// The methods an instance has only if they are called, named the same way.
    counted: std::collections::HashSet<(SymbolId, String)>,
}

impl Called {
    /// Does an instance of `owner` outside `std` have its method `key` (an overload key,
    /// `name` or `name#n`)?
    pub fn keeps(&self, owner: SymbolId, key: &str) -> bool {
        let named = (owner, base_name(key).to_owned());
        !self.counted.contains(&named) || self.names.contains(&named)
    }

    /// The whole set, for telling whether it changed since a build: the methods kept, by
    /// struct name and method, in order.
    pub fn fingerprint(&self, res: &Resolution) -> Vec<u8> {
        let mut kept: Vec<String> = self
            .names
            .iter()
            .filter(|named| self.counted.contains(*named))
            .map(|(owner, name)| {
                let s = res.symbol(*owner);
                format!("{}::{}::{name}", s.module.0, s.name)
            })
            .collect();
        kept.sort();
        kept.join("\n").into_bytes()
    }
}

/// An overload key, `push#1`, without its number.
fn base_name(key: &str) -> &str {
    key.split('#').next().unwrap_or(key)
}

/// Is `owner` a method whose instances have it only if it is called (see `Called`)?
fn counted_method(res: &Resolution, table: &TypeTable, owner: &BodyOwner) -> bool {
    let BodyOwner::Method { owner, name } = owner else { return false };
    if res.symbol(*owner).kind != SymbolKind::Struct || !table.is_generic(*owner) {
        return false;
    }
    let Some(sig) = table.methods_sig(*owner).and_then(|s| s.methods.get(name)) else {
        return false;
    };
    !sig.is_generic() && sig.dispatch == dz_ast::Dispatch::Static
}

/// [`Called`] for the whole program.
pub fn called_methods(res: &Resolution, table: &TypeTable, hir: &Hir) -> Called {
    let mut called = Called::default();
    let mut queue: Vec<&Body> = Vec::new();
    for (_, b) in hir.bodies() {
        if counted_method(res, table, &b.owner) {
            if let BodyOwner::Method { owner, name } = &b.owner {
                called.counted.insert((*owner, base_name(name).to_owned()));
            }
        } else {
            queue.push(b);
        }
    }
    while let Some(b) = queue.pop() {
        queue.extend(b.closures.iter());
        for e in &b.exprs {
            let (owner, name) = match &e.kind {
                ExprKind::Call {
                    callee:
                        Callee::Method { owner, name, .. }
                        | Callee::BaseMethod { owner, name, .. }
                        | Callee::Assoc { owner, name, .. },
                    ..
                } => (*owner, base_name(name)),
                // Taken as a value, it may be called through it (spec §8.1, T-0261).
                ExprKind::MethodItem { owner, name, .. } => (*owner, base_name(name)),
                _ => continue,
            };
            let named = (owner, name.to_owned());
            if !called.counted.contains(&named) || !called.names.insert(named) {
                continue;
            }
            // Every overload of the name, and from it, what it calls.
            let keys = table.methods_sig(owner).map(|s| s.method_keys.clone()).unwrap_or_default();
            for key in keys.into_iter().filter(|k| base_name(k) == name) {
                if let Some(body) = hir.find(&BodyOwner::Method { owner, name: key }) {
                    queue.push(body);
                }
            }
        }
    }
    called
}

/// The declaration a body belongs to — `None` for an implementation's method, since an
/// implementation has no name.
pub fn owner_sym(owner: &BodyOwner) -> Option<SymbolId> {
    match owner {
        BodyOwner::Fn(s)
        | BodyOwner::Copy(s)
        | BodyOwner::Drop(s)
        | BodyOwner::Const(s)
        | BodyOwner::Static(s) => Some(*s),
        BodyOwner::Method { owner, .. }
        | BodyOwner::Ctor { owner, .. }
        | BodyOwner::FieldDefault { owner, .. }
        | BodyOwner::PayloadDefault { owner, .. }
        | BodyOwner::TraitDefaults { owner, .. }
        | BodyOwner::AssocConst { owner, .. } => Some(*owner),
        BodyOwner::ImplMethod { .. } => None,
        BodyOwner::Closure { parent, .. } => owner_sym(parent),
    }
}

/// The module a body is written in.
pub fn owner_module(res: &Resolution, table: &TypeTable, owner: &BodyOwner) -> ModuleId {
    match (owner_sym(owner), owner) {
        (Some(s), _) => res.symbol(s).module,
        (None, BodyOwner::ImplMethod { imp, .. }) => table.impls()[*imp as usize].module,
        (None, _) => ModuleId(0),
    }
}

/// A body is a template when it mentions a parameter nobody has chosen: a generic
/// function's, a generic type's member, a generic implementation's method, or a trait's
/// default method (generic in `Self`). Only instances of these are ever emitted.
pub fn is_template(table: &TypeTable, owner: &BodyOwner) -> bool {
    if let BodyOwner::ImplMethod { imp, name } = owner {
        let imp = &table.impls()[*imp as usize];
        return !imp.generics.is_empty() || imp.methods.get(name).is_some_and(|m| m.is_generic());
    }
    let Some(sym) = owner_sym(owner) else { return false };
    if table.is_generic(sym) {
        return true;
    }
    is_generic_method(table, owner)
}

/// Whether other modules may emit `body` again, in their own C, though it is no template: what a
/// field, a payload or a parameter left out is given, and a constant's value. A build that places
/// only some modules places these of every module, as it does the templates (T-1545).
pub fn is_emitted_elsewhere(body: &Body) -> bool {
    use dz_hir::ExprKind;
    let plain = |d: &dz_hir::ExprId| {
        matches!(
            body.expr(*d).kind,
            ExprKind::Int(_)
                | ExprKind::Float(_)
                | ExprKind::Bool(_)
                | ExprKind::Char(_)
                | ExprKind::Str(_)
                | ExprKind::Null
                | ExprKind::NoneOpt
        )
    };
    matches!(
        body.owner,
        BodyOwner::FieldDefault { .. }
            | BodyOwner::PayloadDefault { .. }
            | BodyOwner::TraitDefaults { .. }
            | BodyOwner::Const(_)
            | BodyOwner::AssocConst { .. }
    ) || body.param_defaults.iter().flatten().any(|d| !plain(d))
}

/// A type's method with type parameters of its own (spec §8.1): a template even in a
/// non-generic type, and instantiated per call rather than with its type.
pub fn is_generic_method(table: &TypeTable, owner: &BodyOwner) -> bool {
    let BodyOwner::Method { owner, name } = owner else { return false };
    table.methods_sig(*owner).and_then(|s| s.methods.get(name)).is_some_and(|m| m.is_generic())
}

enum Pending {
    Type(SymbolId, Vec<Ty>),
    Fn(SymbolId, Vec<Ty>),
    Impl(usize, Vec<Ty>),
    Method { owner: SymbolId, owner_args: Vec<Ty>, name: String, args: Vec<Ty> },
    ImplMethod { imp: usize, impl_args: Vec<Ty>, name: String, args: Vec<Ty> },
}

/// A trait's generic method on a concrete receiver, resolved: the implementation, its
/// arguments, the method and the method's own arguments.
type WantedImplMethod = (usize, Vec<Ty>, String, Vec<Ty>);

/// One thing a walk of a concrete body asked for, as [`Worklist::ask`] asks it again.
#[derive(Clone, PartialEq)]
enum Asked {
    Want(bool, SymbolId, Vec<Ty>, (FileId, Span)),
    Method(SymbolId, Vec<Ty>, String, Vec<Ty>, (FileId, Span)),
    Impl(usize, Vec<Ty>, SymbolId, (FileId, Span)),
    ImplMethod(WantedImplMethod, SymbolId, (FileId, Span)),
}

/// The memo's key for a program body: its file's name, its owner, and its text's hash.
fn program_key(texts: &SourceMap, b: &Body) -> Option<ProgramKey> {
    use std::hash::{Hash, Hasher};
    let source = texts.try_get(b.file)?;
    let text = source.text().get(extent(b).range())?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    Some((source.name(), b.owner.clone(), h.finish()))
}

/// Where a body's text is, as far as its walk reads it: from its name to the end of its
/// block, which holds its parameters, its result and its closures. A body keeps no span of its
/// whole text (its own is its name's). What comes before the name, its attributes, is the
/// interface's. Where the block is not after the name, as for a body the compiler made, it is
/// from the first to the last place anything in the body is at.
fn extent(b: &Body) -> Span {
    let block = b.blocks.get(b.root.0 as usize).map_or(Span::DUMMY, |r| r.span);
    if block != Span::DUMMY && block.start >= b.span.end {
        return Span { start: b.span.start, end: block.end };
    }
    b.spans()
        .filter(|s| *s != Span::DUMMY)
        .fold(b.span, |e, s| Span { start: e.start.min(s.start), end: e.end.max(s.end) })
}

impl Asked {
    /// Where it was asked.
    fn place(&mut self) -> &mut (FileId, Span) {
        match self {
            Asked::Want(.., at)
            | Asked::Method(.., at)
            | Asked::Impl(.., at)
            | Asked::ImplMethod(.., at) => at,
        }
    }
}

/// One walk a [`Memo`] keeps: the template's arguments, by parameter, and what it asked for.
type Walk = (Vec<(u32, Ty)>, Vec<Asked>);

/// What the editor keeps of instantiation between analyses (T-0023): for each concrete
/// copy of a `std` template walked without a word to say, what the walk asked for, in order.
///
/// The editor instantiates only for the two diagnostics instantiation gives, and most of
/// its time went on copying `std`'s templates at the program's types and walking the
/// copies, the same ones on every keystroke. A walk reads the template, its arguments and
/// the type table; `std`'s templates never change, and the table does not while the
/// program's interface does not, which is the key the caller gives [`Memo::begin`]. So the
/// walk asks for the same instances again, and asking again is all it is replaced by.
///
/// The program's own bodies change, but a body walks the same while its own text and the
/// interface do: so its walks are kept under its text, as type checking keeps a body
/// (`dz_check::reuse`), and each place a walk asked at is kept counted from the body's start,
/// to be moved with it (T-0428). A body that is not generic, a root, is walked with no
/// arguments.
#[derive(Default)]
pub struct Memo {
    interface: u64,
    walks: HashMap<BodyOwner, Vec<Walk>>,
    /// The program's walks this instantiation asked again or made.
    program: HashMap<ProgramKey, Vec<Walk>>,
    /// The program's walks the last one kept, until this one asks for them: what it does not
    /// ask for, a body since edited, is dropped at the next [`Memo::begin`].
    program_before: HashMap<ProgramKey, Vec<Walk>>,
    /// For each module whose instances said nothing last time, what its seeds asked for,
    /// with no places: asked again the same, under the same [`Memo::context`], they make
    /// the same instances, which say nothing again.
    seeds: HashMap<ModuleId, Vec<Asked>>,
    /// What else a module's instances depend on: which methods an instance has, and the
    /// text of every generic body of the program.
    context: (Vec<u8>, u64),
    /// Modules the last instantiation left as they were, by their seeds.
    pub unchanged: usize,
    /// Walks the last instantiation asked again from the memo, and walks it made.
    pub replayed: usize,
    pub walked: usize,
}

/// A program body, by its file's name, its owner and its text's hash.
type ProgramKey = (String, BodyOwner, u64);

impl Memo {
    /// Start an instantiation under `interface`: what was kept under another is dropped.
    pub fn begin(&mut self, interface: u64) {
        if self.interface != interface {
            self.walks.clear();
            self.program.clear();
            self.seeds.clear();
            self.interface = interface;
        }
        self.program_before = std::mem::take(&mut self.program);
        self.replayed = 0;
        self.walked = 0;
        self.unchanged = 0;
    }

    /// What the program's walk of `key` at `args` asked for, if one was kept, with its places
    /// counted from the body's start.
    fn find_program(&mut self, key: &ProgramKey, args: &[(u32, Ty)]) -> Option<Vec<Asked>> {
        if let Some((_, asked)) =
            self.program.get(key).and_then(|w| w.iter().find(|(a, _)| a == args))
        {
            return Some(asked.clone());
        }
        let before = self.program_before.get_mut(key)?;
        let at = before.iter().position(|(a, _)| a == args)?;
        let walk = before.swap_remove(at);
        let asked = walk.1.clone();
        self.program.entry(key.clone()).or_default().push(walk);
        Some(asked)
    }

    fn find(&self, owner: &BodyOwner, args: &[(u32, Ty)]) -> Option<&[Asked]> {
        let kept = self.walks.get(owner)?;
        kept.iter().find(|(a, _)| a == args).map(|(_, asked)| asked.as_slice())
    }
}

struct Worklist<'a> {
    table: &'a TypeTable,
    hir: &'a Hir,
    res: &'a Resolution,
    members: &'a HashMap<SymbolId, Vec<&'a Body>>,
    impl_members: &'a HashMap<usize, Vec<&'a Body>>,
    /// Which methods an instance has; `None` for every method, in `std`.
    called: Option<&'a Called>,
    /// The modules instantiated, when not every module is.
    only: Option<&'a HashSet<ModuleId>>,
    /// The types of modules left out of `only` whose fields were visited here, and the
    /// implementations of theirs whose inherited methods were ([`Worklist::left_out`]).
    outside: HashSet<SymbolId>,
    outside_impls: HashSet<usize>,
    out: ModuleInstances,
    /// Everything ever asked for, so each instance is produced once. `Ty` has no `Hash`,
    /// and a module has few instances, so a list is the simple answer.
    requested: Vec<(bool, SymbolId, Vec<Ty>)>,
    /// Where in `requested` each symbol's instances are, by whether it is a type.
    requested_by: HashMap<(bool, SymbolId), Vec<usize>>,
    /// The editor's: what walks of `std`'s templates asked for before. With it, no
    /// concrete copy is kept ([`Worklist::walk`]).
    memo: Option<&'a RefCell<Memo>>,
    /// What the walk under way has asked for, while it is one the memo will keep.
    recording: Option<Vec<Asked>>,
    /// The files of `std`, whose templates never change within a process.
    std_files: &'a HashSet<FileId>,
    /// The program's texts, which key its walks in the memo; none where nothing is kept.
    texts: Option<&'a SourceMap>,
    /// Where the instance being made was first asked for: what a mistake inside `std`'s body
    /// is reported at, since the program wrote that call and not the body (invariant 5,
    /// D-0141).
    asked_at: Option<(FileId, Span)>,
    requested_impls: Vec<(usize, Vec<Ty>)>,
    requested_methods: Vec<(SymbolId, Vec<Ty>, String, Vec<Ty>)>,
    requested_impl_methods: Vec<(usize, Vec<Ty>, String, Vec<Ty>)>,
    /// The instances still to make, each with where it was first asked for.
    queue: Vec<(Pending, (FileId, Span))>,
    diags: Diagnostics,
    /// Set after the first DZ0536, so one runaway instantiation is one diagnostic.
    too_deep: bool,
    /// While a module's seeds are only listed: a kept walk's requests are added to the
    /// recording and not asked for (T-0428).
    dry: bool,
}

impl Worklist<'_> {
    /// `p` to be made, for `at`: where that is `std`'s text, for the program's that asked for the
    /// instance it is in.
    fn enqueue(&mut self, p: Pending, at: (FileId, Span)) {
        let asked = self.asked_at.filter(|_| self.std_files.contains(&at.0));
        self.queue.push((p, asked.unwrap_or(at)));
    }

    /// Where the instance being made was asked for.
    fn asked(&self) -> (FileId, Span) {
        self.asked_at.unwrap_or((FileId(0), Span::DUMMY))
    }

    fn drain(&mut self) {
        while let Some((p, at)) = self.queue.pop() {
            self.asked_at = Some(at);
            match p {
                Pending::Type(sym, args) => self.instantiate_type(sym, args),
                Pending::Fn(sym, args) => self.instantiate_fn(sym, args),
                Pending::Impl(idx, args) => self.instantiate_impl(idx, args),
                Pending::Method { owner, owner_args, name, args } => {
                    self.instantiate_method(owner, owner_args, name, args)
                }
                Pending::ImplMethod { imp, impl_args, name, args } => {
                    self.instantiate_impl_method(imp, impl_args, name, args)
                }
            }
        }
    }

    fn instantiate_method(
        &mut self,
        owner: SymbolId,
        owner_args: Vec<Ty>,
        name: String,
        args: Vec<Ty>,
    ) {
        let key = BodyOwner::Method { owner, name: name.clone() };
        let Some(template) = self.hir.find(&key) else { return };
        let Some(sig) = self.table.methods_sig(owner).and_then(|s| s.methods.get(&name)) else {
            return;
        };
        let mut map = self.params_map(owner, &owner_args);
        map.extend(sig.generics.iter().map(|g| g.param.id).zip(args.iter().cloned()));
        if let Some(body) = self.walk(template, &map) {
            let at = self.asked();
            self.out.methods.push(MethodInstance { owner, owner_args, name, args, body, at });
        }
    }

    /// A call of a trait's generic method on a concrete receiver: the implementation it
    /// reaches, at the call's method arguments (D-0108).
    fn want_impl_method(
        &mut self,
        trait_sym: SymbolId,
        recv: &Ty,
        name: &str,
        args: &[Ty],
        (arg, ret): (Option<&Ty>, &Ty),
        at: (FileId, Span),
    ) {
        if recv.has_params() || args.iter().any(Ty::has_params) {
            return; // reached again, concretely, through each instance
        }
        let Some((idx, map)) = self.table.resolve_impl(trait_sym, recv, name, arg, Some(ret))
        else {
            return;
        };
        if args.is_empty() && !self.table.inherited_per_call(idx, name) {
            return; // made with its implementation
        }
        let imp = &self.table.impls()[idx];
        let impl_args: Vec<Ty> = imp
            .generics
            .iter()
            .map(|g| map.get(&g.param.id).cloned().unwrap_or(Ty::Error))
            .collect();
        let wanted = (idx, impl_args, name.to_owned(), args.to_vec());
        self.impl_method_wanted(wanted, trait_sym, at);
    }

    /// A trait's generic method, once its call has been resolved to an implementation.
    fn impl_method_wanted(
        &mut self,
        wanted: WantedImplMethod,
        trait_sym: SymbolId,
        at: (FileId, Span),
    ) {
        if let Some(r) = &mut self.recording {
            r.push(Asked::ImplMethod(wanted.clone(), trait_sym, at));
        }
        if self.requested_impl_methods.contains(&wanted) {
            return;
        }
        let name = &wanted.2;
        if endless(wanted.1.iter().chain(&wanted.3)) {
            self.too_deep(format!("{}::{name}", self.res.symbol(trait_sym).name), at);
            return;
        }
        self.requested_impl_methods.push(wanted.clone());
        let (imp, impl_args, name, args) = wanted;
        self.enqueue(Pending::ImplMethod { imp, impl_args, name, args }, at);
    }

    fn instantiate_impl_method(
        &mut self,
        idx: usize,
        impl_args: Vec<Ty>,
        name: String,
        args: Vec<Ty>,
    ) {
        let imp = &self.table.impls()[idx];
        let mut map: HashMap<u32, Ty> =
            imp.generics.iter().map(|g| g.param.id).zip(impl_args.iter().cloned()).collect();
        let body = match imp.methods.get(&name) {
            Some(sig) => {
                let key = BodyOwner::ImplMethod { imp: idx as u32, name: name.clone() };
                let Some(template) = self.hir.find(&key) else { return };
                map.extend(sig.generics.iter().map(|g| g.param.id).zip(args.iter().cloned()));
                self.walk(template, &map)
            }
            None => {
                let Some(b) = impl_default(self.table, self.hir, idx, &map, &name, &args) else {
                    return;
                };
                let b = self.visit_whole(Cow::Owned(b));
                self.memo.is_none().then(|| b.into_owned())
            }
        };
        if let Some(body) = body {
            let at = self.asked();
            self.out.impl_methods.push(ImplMethodInstance {
                imp: idx,
                impl_args,
                name,
                args,
                body,
                at,
            });
        }
    }

    /// A call of a generic method with concrete arguments (spec §8.4).
    fn want_method(
        &mut self,
        owner: SymbolId,
        owner_args: Vec<Ty>,
        name: &str,
        args: &[Ty],
        at: (FileId, Span),
    ) {
        if let Some(r) = &mut self.recording {
            r.push(Asked::Method(owner, owner_args.clone(), name.to_owned(), args.to_vec(), at));
        }
        if owner_args.iter().chain(args).any(Ty::has_params) {
            return; // reached again, concretely, through each instance
        }
        let wanted = (owner, owner_args, name.to_owned(), args.to_vec());
        if self.requested_methods.contains(&wanted) {
            return;
        }
        if endless(wanted.1.iter().chain(args)) {
            self.too_deep(format!("{}::{name}", self.res.symbol(owner).name), at);
            return;
        }
        for a in wanted.1.iter().chain(args) {
            self.visit_ty(a, at);
        }
        self.requested_methods.push(wanted.clone());
        let (owner, owner_args, name, args) = wanted;
        self.enqueue(Pending::Method { owner, owner_args, name, args }, at);
    }

    fn params_map(&self, sym: SymbolId, args: &[Ty]) -> HashMap<u32, Ty> {
        self.table.type_params(sym).iter().map(|p| p.param.id).zip(args.iter().cloned()).collect()
    }

    fn instantiate_type(&mut self, sym: SymbolId, args: Vec<Ty>) {
        let map = self.params_map(sym, &args);
        let self_ty = Ty::Named { sym, args: args.clone() };
        let copyable = self.table.copyable(&self_ty);
        let mut bodies = Vec::new();
        let members: Vec<&Body> = self.members.get(&sym).cloned().unwrap_or_default();
        for b in members {
            // A method with parameters of its own is instantiated per call, with this
            // instance's arguments and the call's (`instantiate_method`).
            if is_generic_method(self.table, &b.owner) {
                continue;
            }
            // A method nothing calls is not part of the instance (T-0199).
            if let (BodyOwner::Method { owner, name }, Some(called)) = (&b.owner, self.called) {
                if !called.keeps(*owner, name) {
                    continue;
                }
            }
            // `Drop` and `Copy` are implementations, written in terms of the implementation's
            // own parameters, so they are read through it rather than through the struct's
            // (spec §6.1). An instance its `impl Copy` does not cover has no `copy` at all.
            let special = match b.owner {
                BodyOwner::Drop(_) => Some(self.table.drop_impl(sym)),
                BodyOwner::Copy(_) if !copyable => continue,
                BodyOwner::Copy(_) => Some(self.table.copy_impl(sym)),
                _ => None,
            };
            let special_map;
            let m = match special {
                Some(Some(idx)) => {
                    let imp = &self.table.impls()[idx];
                    special_map = self.table.impl_applies(imp, &self_ty).unwrap_or_default();
                    &special_map
                }
                _ => &map,
            };
            // A constructor taking an abstract value can never be called, since no such
            // value exists (spec §7.3): `Rc<Shape>`'s `Rc(value: Shape)`. Codegen leaves it
            // out of the instance, so what only it uses is not instantiated either:
            // `RcBlock<Shape>` would hold a `Shape` (T-0232).
            let abstract_param = |p: &dz_hir::LocalId| {
                matches!(self.table.subst_with(&b.local(*p).ty, m, None), Ty::Named { sym, .. }
                    if self.table.abstract_method(sym).is_some())
            };
            if matches!(b.owner, BodyOwner::Ctor { .. }) && b.params.iter().any(abstract_param) {
                if self.memo.is_none() {
                    bodies.push(table_body(self.table, b, m, None));
                }
                continue;
            }
            if let Some(concrete) = self.walk(b, m) {
                bodies.push(concrete);
            }
        }
        // Fields matter even with no body: `Pair<Buffer<f32>>` needs `Buffer<f32>`.
        let s = self.res.symbol(sym);
        let at = (s.file, s.span);
        if let Some(sig) = self.table.struct_sig(sym) {
            for t in self.table.field_types(sym, &args, &sig.fields) {
                self.visit_ty(&t, at);
            }
            // `Slider<f32> : Panel<f32>` needs that instance of its base (T-0035).
            if let Some(base) = sig.base {
                let base_args = self.table.args_as(sym, &args, base);
                self.visit_ty(&Ty::Named { sym: base, args: base_args }, at);
            }
        }
        let at = self.asked();
        // What new code runs for it once it is in (spec §17.6).
        if self.table.holds_reload(&self_ty) {
            for (of, method) in self.table.reload_traits().into_iter().flatten() {
                self.want_impl(of, &self_ty, method, None, None, at);
            }
        }
        if let Some(of) = self.table.reshapes(sym) {
            for method in ["look_items", "reshape_items"] {
                self.want_impl(of, &self_ty, method, None, None, at);
            }
        }
        self.out.types.push(Instance { sym, args, bodies, at });
    }

    fn instantiate_fn(&mut self, sym: SymbolId, args: Vec<Ty>) {
        let Some(body) = self.hir.find(&BodyOwner::Fn(sym)) else { return };
        let map = self.params_map(sym, &args);
        if let Some(concrete) = self.walk(body, &map) {
            let at = self.asked();
            self.out.fns.push(Instance { sym, args, bodies: vec![concrete], at });
        }
    }

    fn instantiate_impl(&mut self, idx: usize, args: Vec<Ty>) {
        let imp = &self.table.impls()[idx];
        let map: HashMap<u32, Ty> =
            imp.generics.iter().map(|g| g.param.id).zip(args.iter().cloned()).collect();
        let mut bodies = Vec::new();
        for b in self.impl_members.get(&idx).cloned().unwrap_or_default() {
            // A method with type parameters of its own is instantiated per call (D-0108).
            if let BodyOwner::ImplMethod { name, .. } = &b.owner {
                if imp.methods.get(name).is_some_and(|m| m.is_generic()) {
                    continue;
                }
            }
            if let Some(concrete) = self.walk(b, &map) {
                bodies.push(concrete);
            }
        }
        for b in impl_defaults(self.table, self.hir, idx, &map) {
            bodies.push(self.visit_whole(Cow::Owned(b)).into_owned());
        }
        if self.memo.is_none() {
            let at = self.asked();
            self.out.impls.push(ImplInstance { imp: idx, args, bodies, at });
        }
    }

    /// [`Self::visit_body`] of `b` as codegen is given it: with each `#for` over a type's
    /// fields written out, which `T`, or `Self`, being known here makes possible (§13.6).
    fn visit_whole<'b>(&mut self, b: Cow<'b, Body>) -> Cow<'b, Body> {
        let b = if b.has_field_loop() {
            let fields = fields::Fields { res: self.res, table: self.table };
            let (b, said) = fields.unrolled(&b, self.asked_at);
            for d in said {
                self.diags.push(d);
            }
            Cow::Owned(b)
        } else {
            b
        };
        self.visit_body(&b);
        b
    }

    /// Everything a concrete body mentions: the types of its locals and expressions, the
    /// generic functions it calls, and the generic implementations its calls reach.
    fn visit_body(&mut self, b: &Body) {
        // A closure's body is emitted with the body it is written in (spec §7.8).
        for c in &b.closures {
            self.visit_body(c);
        }
        let at = (b.file, b.span);
        self.visit_ty(&b.ret, at);
        for l in &b.locals {
            self.visit_ty(&l.ty, (b.file, l.span));
        }
        for e in &b.exprs {
            let here = (b.file, e.span);
            self.visit_ty(&e.ty, here);
            if let ExprKind::Call { callee: Callee::Method { recv, owner, name, .. }, .. } = &e.kind
            {
                self.refuse_no_default(b.ty(*recv), *owner, name, here);
            }
            match &e.kind {
                ExprKind::TypeQuery { ty, .. } | ExprKind::Reflect { ty, open: false } => {
                    self.visit_ty(ty, here)
                }
                // Called, or taken as a value: either way the instance must exist (§8.4).
                ExprKind::Call { callee: Callee::Fn { sym, type_args }, .. }
                | ExprKind::FnItem { sym, type_args }
                    if !type_args.is_empty() =>
                {
                    for t in type_args {
                        self.visit_ty(t, here);
                    }
                    if type_args.iter().all(|t| !t.has_params()) {
                        self.want(false, *sym, type_args, here);
                    }
                }
                // `Buffer<f32>::with_capacity(8)` needs the instance whose function it is,
                // whatever the call returns (spec §7.3, §8.4).
                ExprKind::Call {
                    callee: Callee::Assoc { owner, type_args, name, method_args },
                    ..
                } => {
                    if !type_args.is_empty() {
                        self.visit_ty(&Ty::Named { sym: *owner, args: type_args.clone() }, here);
                    }
                    if !method_args.is_empty() {
                        self.want_method(*owner, type_args.clone(), name, method_args, here);
                    }
                }
                // A method taken as a value needs what a call of it would (T-0261).
                ExprKind::MethodItem { owner, owner_args, name, method_args } => {
                    if !owner_args.is_empty() {
                        self.visit_ty(&Ty::Named { sym: *owner, args: owner_args.clone() }, here);
                    }
                    if !method_args.is_empty() {
                        for t in method_args {
                            self.visit_ty(t, here);
                        }
                        if method_args.iter().all(|t| !t.has_params()) {
                            self.want_method(*owner, owner_args.clone(), name, method_args, here);
                        }
                    }
                }
                // A trait's method on a concrete receiver reaches one implementation, which
                // may be generic (spec §7.6).
                ExprKind::Call {
                    callee: Callee::Method { recv, owner, name, method_args },
                    args,
                } if self.res.symbol(*owner).kind == SymbolKind::Trait => {
                    let recv_ty = b.ty(*recv).peeled().clone();
                    let arg = args.first().map(|a| b.ty(*a).clone());
                    self.want_impl(*owner, &recv_ty, name, arg.as_ref(), Some(&e.ty), here);
                    for t in method_args {
                        self.visit_ty(t, here);
                    }
                    self.want_impl_method(
                        *owner,
                        &recv_ty,
                        name,
                        method_args,
                        (arg.as_ref(), &e.ty),
                        here,
                    );
                }
                // `T::zero()`: the implementation for the type, as for a trait method.
                ExprKind::Call {
                    callee: Callee::TraitFn { trait_sym, self_ty, name, method_args },
                    args,
                } => {
                    self.visit_ty(self_ty, here);
                    let arg = args.first().map(|a| b.ty(*a).clone());
                    self.want_impl(*trait_sym, self_ty, name, arg.as_ref(), Some(&e.ty), here);
                    for t in method_args {
                        self.visit_ty(t, here);
                    }
                    self.want_impl_method(
                        *trait_sym,
                        self_ty,
                        name,
                        method_args,
                        (arg.as_ref(), &e.ty),
                        here,
                    );
                }
                // A type's own generic method: the type's arguments come from the receiver,
                // unless the method is a base's, which is never generic (DZ0541).
                ExprKind::Call {
                    callee: Callee::Method { recv, owner, name, method_args },
                    ..
                } if !method_args.is_empty() => {
                    let owner_args = match b.ty(*recv).peeled() {
                        Ty::Named { sym, args } if sym == owner => args.clone(),
                        _ => Vec::new(),
                    };
                    self.want_method(*owner, owner_args, name, method_args, here);
                }
                _ => {}
            }
        }
        // What a tuple of defaults holds: no tuple a program writes has a `Defaults` in it.
        fn defaults(b: &Body, e: dz_hir::ExprId) -> bool {
            match &b.expr(e).kind {
                ExprKind::Defaults => true,
                ExprKind::Tuple(parts) => parts.iter().any(|p| defaults(b, *p)),
                _ => false,
            }
        }
        for s in &b.stmts {
            // `let x: T` for a type parameter is a `Defaults` expression (T-0566).
            match &s.kind {
                StmtKind::Let { local: Some(l), init: None } => self.refuse_default_binding(b, *l),
                StmtKind::Let { local: Some(l), init: Some(e) } if defaults(b, *e) => {
                    self.refuse_default_binding(b, *l)
                }
                _ => {}
            }
        }
        // `for x in it` calls the iterator's `valid`, `get` and `advance` (spec §10.4).
        if let Some(iterate) = self.table.prelude_trait_named("Iterate") {
            for s in &b.stmts {
                if let StmtKind::For { subject, .. } = &s.kind {
                    let t = b.ty(*subject).peeled().clone();
                    self.want_impl(iterate, &t, "valid", None, None, (b.file, s.span));
                }
            }
        }
        // `parallel for` also splits it, with `passes` and `part` (spec §22.3).
        if let Some(split) = self.table.prelude_trait_named("ParallelIterate") {
            for s in &b.stmts {
                if let StmtKind::For { subject, parallel: true, .. } = &s.kind {
                    let t = b.ty(*subject).peeled().clone();
                    if matches!(t, Ty::Named { .. }) {
                        self.want_impl(split, &t, "passes", None, None, (b.file, s.span));
                    }
                }
            }
        }
    }

    fn want_impl(
        &mut self,
        trait_sym: SymbolId,
        recv: &Ty,
        method: &str,
        arg: Option<&Ty>,
        ret: Option<&Ty>,
        at: (FileId, Span),
    ) {
        if recv.has_params() {
            return; // reached again, concretely, through each instance
        }
        let Some((idx, map)) = self.table.resolve_impl(trait_sym, recv, method, arg, ret) else {
            return;
        };
        let imp = &self.table.impls()[idx];
        if imp.generics.is_empty() {
            // Emitted with the module that declares it, which has the bodies it inherits,
            // unless it is left out.
            if self.left_out(imp.module) && self.outside_impls.insert(idx) {
                self.inherited(idx);
            }
            return;
        }
        let args: Vec<Ty> = imp
            .generics
            .iter()
            .map(|g| map.get(&g.param.id).cloned().unwrap_or(Ty::Error))
            .collect();
        self.impl_wanted(idx, args, trait_sym, at);
    }

    /// The generic implementation `idx` at `args`, once its call has been resolved to it.
    fn impl_wanted(&mut self, idx: usize, args: Vec<Ty>, trait_sym: SymbolId, at: (FileId, Span)) {
        if let Some(r) = &mut self.recording {
            r.push(Asked::Impl(idx, args.clone(), trait_sym, at));
        }
        if self.requested_impls.iter().any(|(i, a)| *i == idx && *a == args) {
            return;
        }
        if endless(args.iter()) {
            self.too_deep(self.res.symbol(trait_sym).name.clone(), at);
            return;
        }
        for a in &args {
            self.visit_ty(a, at);
        }
        self.requested_impls.push((idx, args.clone()));
        self.enqueue(Pending::Impl(idx, args), at);
    }

    fn visit_ty(&mut self, t: &Ty, at: (FileId, Span)) {
        match t {
            // Its own module asks for what its fields need, unless it is left out.
            Ty::Named { sym, args }
                if args.is_empty()
                    && self.left_out(self.res.symbol(*sym).module)
                    && self.outside.insert(*sym) =>
            {
                self.visit_fields(*sym);
                self.visit_allocator(*sym);
            }
            Ty::Named { sym, args } if !args.is_empty() => {
                for a in args {
                    self.visit_ty(a, at);
                }
                // A body reached only through a template still mentions its parameters;
                // it will be visited again, concretely, through each instance.
                if args.iter().all(|a| !a.has_params()) {
                    self.want(true, *sym, args, at);
                }
            }
            Ty::Optional(i) | Ty::Fallible(i) | Ty::Range(i) => self.visit_ty(i, at),
            Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => {
                self.visit_ty(inner, at)
            }
            Ty::Array { elem, .. } | Ty::Slice { elem, .. } => self.visit_ty(elem, at),
            Ty::Tuple(parts) => {
                for p in parts {
                    self.visit_ty(p, at);
                }
            }
            Ty::Fn { params, ret, .. } => {
                for p in params {
                    self.visit_ty(p, at);
                }
                self.visit_ty(ret, at);
            }
            _ => {}
        }
    }

    /// Whether module `m` is not instantiated in a build that goes on to codegen: what a
    /// kept module would ask for, and one lowered now uses through it, is asked for here
    /// (T-1141).
    fn left_out(&self, m: ModuleId) -> bool {
        self.memo.is_none() && self.only.is_some_and(|only| !only.contains(&m))
    }

    /// What a concrete type holds: a struct with a `Buffer<f32>` needs that instance declared
    /// whether or not any body touches it.
    fn visit_fields(&mut self, sym: SymbolId) {
        let s = self.res.symbol(sym);
        let at = (s.file, s.span);
        match s.kind {
            SymbolKind::Struct => {
                if let Some(sig) = self.table.struct_sig(sym) {
                    for f in &sig.fields {
                        self.visit_ty(&f.ty, at);
                    }
                    // `Button : Panel<i32>` holds a `Panel<i32>` as its first part.
                    if let Some(base) = sig.base {
                        self.visit_ty(&Ty::Named { sym: base, args: sig.base_args.clone() }, at);
                    }
                }
            }
            SymbolKind::Union => {
                if let Some(dz_check::ItemSig::Union { variants, .. }) = self.table.get(sym) {
                    for f in variants.iter().flat_map(|v| &v.fields) {
                        self.visit_ty(&f.ty, at);
                    }
                }
            }
            _ => {}
        }
    }

    /// What the allocator `sym`, if it is one, inherits: a value of it holds the table of its methods
    /// (D-0103), so to make one asks for them all.
    fn visit_allocator(&mut self, sym: SymbolId) {
        let Some(allocator) = self.res.lookup(self.res.prelude, "Allocator") else { return };
        for (idx, imp) in self.table.impls().iter().enumerate() {
            let of = matches!(&imp.self_ty, Ty::Named { sym: s, .. } if *s == sym);
            if of
                && imp.trait_ref.trait_sym == allocator
                && self.left_out(imp.module)
                && self.outside_impls.insert(idx)
            {
                self.inherited(idx);
            }
        }
    }

    /// The methods implementation `idx`, which is not generic, inherits from its trait.
    fn inherited(&mut self, idx: usize) {
        for b in impl_defaults(self.table, self.hir, idx, &HashMap::new()) {
            let b = self.visit_whole(Cow::Owned(b)).into_owned();
            self.out.defaults.push(b);
        }
    }

    /// Where in `requested` the instance of `sym` at `args` is, if it was asked for.
    fn requested_at_args(&self, is_type: bool, sym: SymbolId, args: &[Ty]) -> Option<usize> {
        let found = self.requested_by.get(&(is_type, sym))?;
        found.iter().copied().find(|i| self.requested[*i].2 == args)
    }

    /// Ask for the instance of `sym` at `args`, once. Every expression's type comes through
    /// here, so what was asked for is found by its symbol before any type is compared, and
    /// the arguments are copied only when they are new.
    fn want(&mut self, is_type: bool, sym: SymbolId, args: &[Ty], at: (FileId, Span)) {
        if let Some(r) = &mut self.recording {
            r.push(Asked::Want(is_type, sym, args.to_vec(), at));
        }
        if self.requested_at_args(is_type, sym, args).is_some() {
            return;
        }
        if endless(args.iter()) {
            self.too_deep(self.res.symbol(sym).name.clone(), at);
            return;
        }
        self.requested_by.entry((is_type, sym)).or_default().push(self.requested.len());
        self.requested.push((is_type, sym, args.to_vec()));
        let args = args.to_vec();
        let p = if is_type { Pending::Type(sym, args) } else { Pending::Fn(sym, args) };
        self.enqueue(p, at);
    }

    /// The concrete copy of `template` at `map`, walked for what it needs, and kept for
    /// codegen. In the editor, which needs only what it asks for and what it says, no copy
    /// is kept, and a copy of a `std` template walked before is not made at all: what its
    /// walk asked for is asked again ([`Memo`], T-0023).
    fn walk(&mut self, template: &Body, map: &HashMap<u32, Ty>) -> Option<Body> {
        let Some(memo) = self.memo else {
            let concrete = table_body(self.table, template, map, None);
            return Some(self.visit_whole(Cow::Owned(concrete)).into_owned());
        };
        let kept = self.std_files.contains(&template.file);
        let key: Vec<(u32, Ty)> = {
            let mut k: Vec<(u32, Ty)> = map.iter().map(|(p, t)| (*p, t.clone())).collect();
            k.sort_by_key(|(p, _)| *p);
            k
        };
        if kept {
            let asked = memo.borrow().find(&template.owner, &key).map(<[Asked]>::to_vec);
            if let Some(asked) = asked {
                memo.borrow_mut().replayed += 1;
                for a in asked {
                    self.ask(a);
                }
                return None;
            }
            let concrete = table_body(self.table, template, map, None);
            if let Some(asked) = self.recorded(&concrete) {
                memo.borrow_mut()
                    .walks
                    .entry(template.owner.clone())
                    .or_default()
                    .push((key, asked));
            }
            return None;
        }
        // The program's own template, kept under its text (T-0428).
        let program = self.program_key(template);
        if self.replay_program(program.as_ref(), &key, template) {
            return None;
        }
        let concrete = table_body(self.table, template, map, None);
        self.walk_program(&concrete, program, key);
        None
    }

    /// What a module's instances start from: every concrete body it owns, the defaults its
    /// concrete implementations inherit, and the fields of its concrete types.
    fn seed(&mut self, m: ModuleId) {
        // Seeds: every concrete body the module owns...
        for (_, b) in self.hir.bodies() {
            if owner_module(self.res, self.table, &b.owner) == m
                && !is_template(self.table, &b.owner)
            {
                self.visit_root(b);
            }
        }
        // ...the defaults its concrete implementations inherit...
        for (idx, imp) in self.table.impls().iter().enumerate() {
            if imp.module == m && imp.generics.is_empty() {
                self.inherited(idx);
            }
        }
        // ...and every field of every concrete type it declares.
        for (i, s) in self.res.symbols.iter().enumerate() {
            let sym = SymbolId(i as u32);
            if s.module == m && !self.table.is_generic(sym) {
                self.visit_fields(sym);
            }
        }
        let first = self.only.and_then(|only| only.iter().map(|m| m.0).min());
        if first == Some(m.0) && self.memo.is_none() {
            self.seed_statics();
        }
    }

    /// What the statics of the modules left out are of, and what sets them: the code of every build makes and
    /// drops every static of the program.
    fn seed_statics(&mut self) {
        for (i, s) in self.res.symbols.iter().enumerate() {
            if let (true, Some(dz_check::ItemSig::Static(t))) =
                (self.left_out(s.module), self.table.get(SymbolId(i as u32)))
            {
                self.visit_ty(t, (s.file, s.span));
            }
        }
        for (_, b) in self.hir.bodies() {
            if matches!(b.owner, BodyOwner::Static(s) if self.left_out(self.res.symbol(s).module)) {
                self.visit_root(b);
            }
        }
    }

    /// The roots, the program's bodies that are not generic: walked as a template is, with
    /// no arguments, and kept the same way in the editor (T-0428).
    fn visit_root(&mut self, b: &Body) {
        if self.memo.is_none() || self.std_files.contains(&b.file) {
            if let Cow::Owned(whole) = self.visit_whole(Cow::Borrowed(b)) {
                self.out.unrolled.push(whole);
            }
            return;
        }
        let program = self.program_key(b);
        if self.replay_program(program.as_ref(), &[], b) {
            return;
        }
        self.walk_program(b, program, Vec::new());
    }

    /// Ask again for what the kept walk of `body`'s `key` at `args` asked for, its places
    /// moved to where the body is now: whether there was one.
    fn replay_program(
        &mut self,
        key: Option<&ProgramKey>,
        args: &[(u32, Ty)],
        body: &Body,
    ) -> bool {
        let (Some(memo), Some(key)) = (self.memo, key) else { return false };
        let Some(asked) = memo.borrow_mut().find_program(key, args) else { return false };
        memo.borrow_mut().replayed += 1;
        let start = extent(body).start;
        // A request asks for what its arguments need in turn, which the list holds already:
        // the seeds' recording takes the list as it is, as a fresh walk would have made it.
        let outer = self.recording.take();
        let dry = self.dry && outer.is_some();
        for a in asked.iter().filter(|_| !dry) {
            let mut a = a.clone();
            let at = a.place();
            *at = (body.file, Span { start: at.1.start + start, end: at.1.end + start });
            self.ask(a);
        }
        self.recording = outer;
        if let Some(outer) = &mut self.recording {
            outer.extend(asked);
        }
        true
    }

    /// Walk the program's `body` (a concrete copy, or a root) and keep what it asked for
    /// under `key` at `args`, each place counted from the body's start. Not kept when it
    /// said something, which is walked again so that it is said where the program now is,
    /// nor when it asked at a place outside the body's own text: a macro's code is placed at
    /// its invocation, which does not move with the body.
    fn walk_program(&mut self, body: &Body, key: Option<ProgramKey>, args: Vec<(u32, Ty)>) {
        let Some(asked) = self.recorded(body) else { return };
        let (Some(memo), Some(key)) = (self.memo, key) else { return };
        let extent = extent(body);
        let mut kept = Vec::with_capacity(asked.len());
        for mut a in asked {
            let at = a.place();
            if at.0 != body.file || at.1.start < extent.start || at.1.end > extent.end {
                return;
            }
            at.1 = Span { start: at.1.start - extent.start, end: at.1.end - extent.start };
            kept.push(a);
        }
        memo.borrow_mut().program.entry(key).or_default().push((args, kept));
    }

    /// `body` walked, and what it asked for, if it said nothing.
    fn recorded(&mut self, body: &Body) -> Option<Vec<Asked>> {
        let said = self.diags.len();
        // A root's walk records inside the module's seeds' own recording, and adds to it.
        let outer = self.recording.replace(Vec::new());
        self.visit_whole(Cow::Borrowed(body));
        let asked = std::mem::replace(&mut self.recording, outer);
        if let (Some(outer), Some(asked)) = (&mut self.recording, &asked) {
            outer.extend(asked.iter().cloned());
        }
        if let Some(memo) = self.memo {
            memo.borrow_mut().walked += 1;
        }
        asked.filter(|_| self.diags.len() == said)
    }

    fn program_key(&self, b: &Body) -> Option<ProgramKey> {
        program_key(self.texts?, b)
    }

    /// Ask again for what a walk asked for.
    fn ask(&mut self, a: Asked) {
        match a {
            Asked::Want(is_type, sym, args, at) => self.want(is_type, sym, &args, at),
            Asked::Method(owner, owner_args, name, args, at) => {
                self.want_method(owner, owner_args, &name, &args, at)
            }
            Asked::Impl(idx, args, trait_sym, at) => self.impl_wanted(idx, args, trait_sym, at),
            Asked::ImplMethod(wanted, trait_sym, at) => {
                self.impl_method_wanted(wanted, trait_sym, at)
            }
        }
    }

    /// A call of `owner`'s method `name` on a `recv` whose type arguments include an
    /// imported class with no default, where the method builds an element of that parameter at
    /// its default: `DZ0590` at the call (T-0230). The C++ compiles either way, since the
    /// runtime builds a default only for a type that has one; this is where a program learns
    /// it asked for one that does not.
    fn refuse_no_default(&mut self, recv: &Ty, owner: SymbolId, name: &str, at: (FileId, Span)) {
        let Ty::Named { sym, args } = recv.peeled() else { return };
        if *sym != owner || args.is_empty() {
            return;
        }
        let Some(template) = self.hir.find(&BodyOwner::Method { owner, name: name.to_owned() })
        else {
            return;
        };
        let params = self.table.type_params(owner);
        for id in defaults_built(template) {
            let Some(i) = params.iter().position(|p| p.param.id == id) else { continue };
            let Some(arg) = args.get(i) else { continue };
            let module = self.res.symbol(owner).module;
            let missing = self.table.missing_default(self.res, arg, module, Some(owner));
            let Some(missing) = missing.filter(NoDefault::is_certain) else { continue };
            let shown = dz_check::type_name(self.res, arg);
            let tname = self.res.symbol(owner).name.clone();
            self.diags.push(
                Diagnostic::error(
                    codes::NO_DEFAULT_TO_BUILD,
                    format!("`{tname}::{name}` builds a `{shown}` at its default, and it has none"),
                )
                .at(at.0, at.1, format!("`{shown}` has no default `{tname}` can build"))
                .with_help(
                    nothing_to_start_as(self.res, &missing, &shown).unwrap_or_else(|| {
                        format!(
                            "`{shown}` has no public constructor taking no arguments; build each \
                     element with a constructor and add it (`push`, `insert`), or give it \
                     such a constructor (spec §6.2, §15.2)"
                        )
                    }),
                ),
            );
            return;
        }
    }

    /// `let x: T` in a generic body, in an instance whose `T` has no default that body can
    /// build: `DZ0590` at the binding (spec §6.2). The checker has already judged every
    /// binding whose type names no parameter.
    fn refuse_default_binding(&mut self, b: &Body, l: dz_hir::LocalId) {
        let Some(template) = self.hir.find(&b.owner) else { return };
        // A local of a `#for`'s copy was checked as the one it is a copy of (§13.6).
        if !template.local(b.copies.local(l)).ty.has_params() {
            return;
        }
        let Some(module) = self.res.module_of_file(b.file) else { return };
        let within = match &b.owner {
            BodyOwner::Method { owner, .. }
            | BodyOwner::Ctor { owner, .. }
            | BodyOwner::Copy(owner)
            | BodyOwner::Drop(owner) => Some(*owner),
            BodyOwner::ImplMethod { imp, .. } => match &self.table.impls()[*imp as usize].self_ty {
                Ty::Named { sym, .. } => Some(*sym),
                _ => None,
            },
            _ => None,
        };
        let local = b.local(l);
        let missing = self.table.missing_default(self.res, &local.ty, module, within);
        let Some(missing) = missing.filter(NoDefault::is_certain) else { return };
        let shown = dz_check::type_name(self.res, &local.ty);
        // In `std`'s body, `take(&mut s)` say: the call the program wrote is where it learns
        // it, since the body is the same for every program (invariant 5, D-0141).
        let in_std = match &b.owner {
            BodyOwner::Fn(sym) => self.res.symbol(*sym).module == self.res.prelude,
            _ => false,
        };
        if let (true, Some((file, span)), BodyOwner::Fn(sym)) = (in_std, self.asked_at, &b.owner) {
            let name = self.res.symbol(*sym).name.clone();
            self.diags.push(
                Diagnostic::error(
                    codes::NO_DEFAULT_TO_BUILD,
                    format!("`{name}` builds a `{shown}` at its default, and it has none here"),
                )
                .at(file, span, format!("`{shown}` has no default `{name}` can build"))
                .with_help(
                    nothing_to_start_as(self.res, &missing, &shown).unwrap_or_else(|| {
                        "a type with constructors is default-built only through one that takes no \
                     arguments and is visible where it is built; give it one, or use a \
                     function that takes the value to put in its place, such as \
                     `replace(&mut x, value)` for `take(&mut x)` (spec §6.2, D-0141)"
                            .to_owned()
                    }),
                ),
            );
            return;
        }
        self.diags.push(
            Diagnostic::error(
                codes::NO_DEFAULT_TO_BUILD,
                format!("this instance builds a `{shown}` at its default, and it has none here"),
            )
            .at(b.file, local.span, format!("`{shown}` has no default this function can build"))
            .with_help(nothing_to_start_as(self.res, &missing, &shown).unwrap_or_else(
                || {
                    "a type with constructors is default-built only through one that takes no \
                 arguments and is visible where it is built; instantiate this with another \
                 type, or give the binding a value (spec §6.2)"
                        .to_owned()
                },
            )),
        );
    }

    fn too_deep(&mut self, name: String, at: (FileId, Span)) {
        if self.too_deep {
            return;
        }
        self.too_deep = true;
        self.diags.push(
            Diagnostic::error(
                codes::RECURSIVE_INSTANTIATION,
                format!("instantiating `{name}` does not terminate"),
            )
            .at(at.0, at.1, "each instantiation here asks for a deeper one")
            .with_help(format!(
                "type arguments nested more than {MAX_DEPTH} deep, or made of more than \
                 {MAX_PARTS} types; a generic that instantiates itself with a larger type never \
                 reaches a concrete end (spec §8.4)"
            )),
        );
    }
}

/// The trait defaults an implementation inherits rather than writing (spec §7.6), as
/// concrete bodies owned by the implementation. `map` gives the implementation's own
/// parameters, empty for a non-generic one.
///
/// The trait's body was checked once, with `Self` unknown. Here `Self` becomes the type
/// implemented for, the trait's parameters become the implementation's arguments, and its
/// associated types become the implementation's choices — the same three substitutions a
/// call through the trait already sees. Methods are taken in declaration order so the
/// output is deterministic.
pub fn impl_defaults(
    table: &TypeTable,
    hir: &Hir,
    idx: usize,
    map: &HashMap<u32, Ty>,
) -> Vec<Body> {
    let imp = &table.impls()[idx];
    let self_ty = table.subst(&imp.self_ty, map);
    let r = TraitRef {
        trait_sym: imp.trait_ref.trait_sym,
        args: imp.trait_ref.args.iter().map(|a| table.subst_with(a, map, Some(&self_ty))).collect(),
        span: imp.trait_ref.span,
    };
    let Some(spec) = table.struct_sig(r.trait_sym) else { return Vec::new() };
    let mut out = Vec::new();
    for name in &spec.method_keys {
        if !spec.methods[name].has_body || imp.methods.contains_key(name) {
            continue;
        }
        // A method with type parameters of its own is instantiated per call (D-0108).
        // So is one that would ask for a larger instance of the same kind each time.
        if spec.methods[name].is_generic() || table.inherited_per_call(idx, name) {
            continue;
        }
        out.extend(impl_default(table, hir, idx, map, name, &[]));
    }
    out
}

/// One trait default as implementation `idx` inherits it, at `map` (the implementation's
/// arguments) and `method_args` (the method's own, for a generic one): see [`impl_defaults`].
fn impl_default(
    table: &TypeTable,
    hir: &Hir,
    idx: usize,
    map: &HashMap<u32, Ty>,
    name: &String,
    method_args: &[Ty],
) -> Option<Body> {
    let imp = &table.impls()[idx];
    let self_ty = table.subst(&imp.self_ty, map);
    let r = TraitRef {
        trait_sym: imp.trait_ref.trait_sym,
        args: imp.trait_ref.args.iter().map(|a| table.subst_with(a, map, Some(&self_ty))).collect(),
        span: imp.trait_ref.span,
    };
    let spec = table.struct_sig(r.trait_sym)?;
    let sig = spec.methods.get(name)?;
    {
        let template = hir.find(&BodyOwner::Method { owner: r.trait_sym, name: name.clone() })?;
        let mut tmap: HashMap<u32, Ty> = table
            .type_params(r.trait_sym)
            .iter()
            .map(|p| p.param.id)
            .zip(r.args.iter().cloned())
            .collect();
        tmap.extend(table.assoc_bindings(&r, &self_ty));
        tmap.extend(sig.generics.iter().map(|g| g.param.id).zip(method_args.iter().cloned()));
        let body = table_body(table, template, &tmap, Some(&self_ty));
        // The copy says the implementer where the default body says `Self`.
        let as_trait = Ty::own_self(r.trait_sym, r.args.clone());
        let mut body = dz_hir::map_body_types(&body, |t| {
            table.normalize(&ty::replace(t, &as_trait, &self_ty))
        });
        body.owner = BodyOwner::ImplMethod { imp: idx as u32, name: name.clone() };
        Some(body)
    }
}

/// A concrete copy of `body`: every parameter in `map` substituted, and then every
/// projection that substitution made concrete — `T::Item` once `T` is `SliceIter<i32>` —
/// replaced by what its implementation chose (spec §8.4, §8.5). Codegen never sees one.
fn table_body(
    table: &TypeTable,
    body: &Body,
    map: &HashMap<u32, Ty>,
    self_ty: Option<&Ty>,
) -> Body {
    dz_hir::map_body_types(body, |t| table.subst_with(t, map, self_ty))
}

/// What to do about a `shown` with no default because nothing stands for a value that was not
/// given: a function value, a reference, or an enum with no variant that is 0 (D-0192). `None`
/// for one whose constructors take arguments.
fn nothing_to_start_as(res: &Resolution, missing: &NoDefault, shown: &str) -> Option<String> {
    match missing {
        NoDefault::NeverNull => Some(format!(
            "`{shown}` is or holds a function value or a reference, which is never null; add or \
             put in a value of your own (`push`, `insert`, `replace`), or make it optional, such \
             as `(fn())?`, which starts as `none` (spec §5.4, §6.2)"
        )),
        NoDefault::Enum(sym) => {
            let name = &res.symbol(*sym).name;
            Some(format!(
                "an enum starts as its variant that is 0, and `{name}` has none; add or put in a \
                 value of your own (`push`, `insert`, `replace`), make it optional, `{name}?`, \
                 which starts as `none`, or give `{name}` a variant that is 0 (spec §6.2, §7.4)"
            ))
        }
        NoDefault::Struct(_) | NoDefault::Param => None,
    }
}

/// The type parameters a body builds at their default, `construct(x)` with no value.
fn defaults_built(body: &Body) -> Vec<u32> {
    let mut out = Vec::new();
    for e in &body.exprs {
        if let ExprKind::Builtin { name, args } = &e.kind {
            if name == "construct" && args.len() == 1 {
                if let Ty::Param(p) = body.ty(args[0]) {
                    out.push(p.id);
                }
            }
        }
    }
    out
}
