//! Everything reached from what the runtime calls, compiled into one object. Functions are
//! lowered one after another, as each may ask for more, and compiled on the other cores; one the
//! last build left the code of is neither (`kept.rs`).

use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use cranelift_codegen::binemit::Reloc;
use cranelift_codegen::control::ControlPlane;
use cranelift_codegen::ir;
use cranelift_codegen::isa::OwnedTargetIsa;
use cranelift_codegen::settings::{self, Configurable};
use cranelift_codegen::Context;
use cranelift_frontend::FunctionBuilderContext;
use cranelift_module::{
    DataDescription, DataId, FuncId, Linkage, Module, ModuleReloc, ModuleRelocTarget,
};
use cranelift_object::object::write::{MachOBuildVersion, Relocation, Symbol, SymbolSection};
use cranelift_object::object::{
    elf, macho, RelocationFlags, SectionKind, SymbolFlags, SymbolKind, SymbolScope,
};
use cranelift_object::{ObjectBuilder, ObjectModule, ObjectProduct};
use target_lexicon::{BinaryFormat, Triple};

use crate::abi::{self, Abi, Convention};
use crate::ast::{Body, Expr, Stmt};
use crate::data::{self, Const, Leaf, Target};
use crate::debug::{self, Info, Notes};
use crate::kept::{Ask, Asked, Code, Kept, Layouts};
use crate::lower;
use crate::plain::Plain;
use crate::program::{Entity, Global, Owner, Program};
use crate::read::Reader;
use crate::token::{FastMap, Sym};
use crate::types::{FnTy, Kind, Ty};
use crate::Refused;

/// What the runtime calls by name, and `WinMain`, by which a program with no console starts.
const ROOTS: &[&str] = &["main", "dz_thread_statics_drop", "dz_reflect_entry", "WinMain"];

/// The same of a program whose code can be swapped, which is a library: the runtime finds it there.
const HOT_ROOT: &str = "dz_hot_code_here";

/// TCC's mark on a symbol that a DLL exports, `ST_PE_EXPORT`, in what an ELF symbol has of its
/// `st_other` beyond its visibility.
const EXPORTED: u8 = 0x10;

/// How many bytes of statics a thread may have: an offset into them is an `i32`.
const THREAD_BYTES: u64 = i32::MAX as u64;

#[derive(Clone)]
pub struct Known {
    pub id: FuncId,
    pub ty: Rc<FnTy>,
    pub abi: Rc<Abi>,
    pub noreturn: bool,
}

pub struct Emit<'p> {
    pub prog: Program<'p>,
    pub module: ObjectModule,
    pub conv: Convention,
    funcs: FastMap<Sym, Known>,
    /// The number of each function asked for, those whose types nothing has asked for too.
    ids: FastMap<Sym, FuncId>,
    data: FastMap<Sym, DataId>,
    texts: FastMap<Rc<[u8]>, DataId>,
    /// Which functions called do no more than give a number.
    numbers: FastMap<Sym, Option<(Const, Ty)>>,
    /// Asked for and not yet made.
    todo: Vec<Sym>,
    todo_data: Vec<(Sym, Option<Plain<'p>>)>,
    /// Where each static of a thread's own is among them, and what each starts as.
    threads: FastMap<Sym, u64>,
    thread_size: u64,
    thread_order: Vec<Sym>,
    kept: Option<Kept<'p>>,
    /// What the function being lowered has asked for, while one that may be kept is.
    asked: Option<Vec<Asked>>,
    /// The functions whose code is the last build's.
    again: Vec<Code<'p>>,
    /// Whether a debugger is told of the program, and what of the function being lowered.
    told: bool,
    pub notes: Option<Notes>,
    /// Whether code finds a thread's variable of the runtime's by itself: not in a library that
    /// `dz dev` swaps, whose runtime is another library's, nor yet on Linux or macOS.
    pub reaches_threads: bool,
}

/// A function lowered, on its way to be compiled.
type Lowered = (FuncId, ir::Function, Option<Notes>);

fn backend(e: impl std::fmt::Display) -> Refused {
    Refused::new(format!("Cranelift says: {e}"))
}

/// The machine code is for: the host, in the object format of what links it.
fn target(optimize: bool) -> Result<OwnedTargetIsa, Refused> {
    let mut triple = Triple::host();
    // On Windows that is the TCC shipped with `dz`, which reads ELF alone.
    if cfg!(windows) {
        triple.binary_format = BinaryFormat::Elf;
    }
    let mut flags = settings::builder();
    for (name, value) in [
        ("opt_level", if optimize { "speed" } else { "none" }),
        // A frame of more than a page is touched a page at a time, so that running out of
        // stack is found at its end (T-0393).
        ("enable_probestack", "true"),
        ("probestack_strategy", "inline"),
        ("enable_verifier", if cfg!(debug_assertions) { "true" } else { "false" }),
        // A program is loaded anywhere on every other system, and so is a library.
        ("is_pic", if cfg!(windows) { "false" } else { "true" }),
        ("unwind_info", "false"),
        ("preserve_frame_pointers", "true"),
        ("tls_model", if cfg!(windows) { "coff" } else { "none" }),
    ] {
        flags.set(name, value).map_err(backend)?;
    }
    if let Ok(more) = std::env::var("DZ_CLIF_FLAGS") {
        for pair in more.split_whitespace() {
            let (name, value) = pair.split_once('=').unwrap_or((pair, "true"));
            flags.set(name, value).map_err(backend)?;
        }
    }
    let isa = cranelift_codegen::isa::lookup(triple).map_err(backend)?;
    isa.finish(settings::Flags::new(flags)).map_err(backend)
}

pub struct Made {
    pub object: Vec<u8>,
    pub foreign: Option<String>,
    pub imports: Vec<String>,
    pub functions: usize,
    pub again: usize,
    pub code_bytes: usize,
    pub kept: Option<Vec<u8>>,
}

pub fn program<'p>(
    prog: Program<'p>,
    kept: Option<Kept<'p>>,
    windows: bool,
    optimize: bool,
    hot: bool,
    files: Option<&HashMap<String, String>>,
) -> Result<Made, Refused> {
    let isa = target(optimize)?;
    let builder =
        ObjectBuilder::new(isa.clone(), "dazzle", cranelift_module::default_libcall_names())
            .map_err(backend)?;
    let mut em = Emit {
        prog,
        module: ObjectModule::new(builder),
        conv: Convention::HERE,
        funcs: FastMap::default(),
        ids: FastMap::default(),
        data: FastMap::default(),
        texts: FastMap::default(),
        numbers: FastMap::default(),
        todo: Vec::new(),
        todo_data: Vec::new(),
        threads: FastMap::default(),
        thread_size: 0,
        thread_order: Vec::new(),
        kept,
        asked: None,
        again: Vec::new(),
        told: files.is_some(),
        notes: None,
        reaches_threads: windows && !hot,
    };
    for r in if hot { &[HOT_ROOT][..] } else { ROOTS } {
        let s = em.prog.names.sym(r);
        if *r != "WinMain" || em.prog.entities.contains_key(&s) {
            em.func(s)?;
        }
    }
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
    let (send, take) = mpsc::channel::<Lowered>();
    let take = Arc::new(Mutex::new(take));
    let codes = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                let (take, isa) = (take.clone(), isa.clone());
                scope.spawn(move || {
                    let mut made: Vec<Result<Code<'static>, Refused>> = Vec::new();
                    let mut ctx = Context::new();
                    loop {
                        let next = take.lock().map(|t| t.recv());
                        let Ok(Ok((id, func, notes))) = next else { return made };
                        ctx.clear();
                        ctx.func = func;
                        made.push(compile(&mut ctx, id, &isa, notes.as_ref()));
                    }
                })
            })
            .collect();
        let lowered = em.lower_all(&send);
        drop(send);
        let mut codes = Vec::new();
        for h in handles {
            codes.extend(h.join().map_err(|_| Refused::new("a function Cranelift stopped at"))?);
        }
        lowered.map(|()| codes)
    })?;
    let mut codes: Vec<Code<'p>> = codes.into_iter().collect::<Result<_, _>>()?;
    let again = em.again.len();
    codes.append(&mut em.again);
    // The same object for the same program, whichever core was first.
    codes.sort_unstable_by_key(|c| c.id.as_u32());
    let mut code_bytes = 0;
    let mut relocs = Vec::new();
    for c in &codes {
        code_bytes += c.bytes.len();
        relocs.clear();
        relocs.extend(c.relocs.iter().filter(|r| !of_thread(r)).cloned());
        em.module.define_function_bytes(c.id, c.align, &c.bytes, &relocs).map_err(backend)?;
    }
    let foreign = em.prog.foreign.source();
    let made = em.module.declarations().get_functions();
    let mut imports: Vec<String> = made
        .filter(|(_, f)| f.linkage == Linkage::Import)
        .filter_map(|(_, f)| f.name.clone())
        .collect();
    imports.sort_unstable();
    let root = em.prog.names.sym(HOT_ROOT);
    let root = em.ids.get(&root).copied();
    let mut product = em.module.finish();
    if let Some((symbol, _)) = root.filter(|_| windows).and_then(|id| product.functions[id]) {
        let st_info = elf::STB_GLOBAL << 4 | elf::STT_FUNC;
        product.object.symbol_mut(symbol).flags = SymbolFlags::Elf { st_info, st_other: EXPORTED };
    }
    if windows {
        reach_threads(&mut product, &codes)?;
        unwinding(&mut product, &codes)?;
    }
    if cfg!(target_os = "macos") {
        // Without it the linker warns that it has to guess. macOS 11 is the first on ARM.
        let mut version = MachOBuildVersion::default();
        (version.platform, version.minos) = (macho::PLATFORM_MACOS, 11 << 16);
        product.object.set_macho_build_version(version);
    }
    let mut layouts = Layouts::new();
    if let Some(files) = files {
        let mut data: Vec<(DataId, Sym)> = em.data.iter().map(|(s, d)| (*d, *s)).collect();
        data.sort_unstable_by_key(|(d, _)| d.as_u32());
        layouts = tell(&mut product, &codes, files, &mut em.prog, em.kept.as_ref(), &data)?;
    }
    // Two files, neither of which is made from the other.
    let (kept, object) = dz_span::share::both(
        || em.kept.as_ref().and_then(|k| k.write(&codes, &em.prog.names, &layouts)),
        || product.emit().map_err(backend),
    );
    let object = object?;
    Ok(Made { object, foreign, imports, functions: codes.len(), again, code_bytes, kept })
}

/// Whether `r` is one of the two in the code that finds a thread's variable on Windows.
fn of_thread(r: &ModuleReloc) -> bool {
    r.kind == Reloc::X86SecRel || matches!(r.name, ModuleRelocTarget::KnownSymbol(_))
}

/// Those two, as TCC's linker reads them, where `cranelift-object` writes them as Microsoft's does:
/// the number of the program's block among a thread's, and where in the block the variable is.
fn reach_threads(p: &mut ObjectProduct, codes: &[Code<'_>]) -> Result<(), Refused> {
    const NUMBER: RelocationFlags = RelocationFlags::Elf { r_type: elf::R_X86_64_PC32 };
    const PLACE: RelocationFlags = RelocationFlags::Elf { r_type: elf::R_X86_64_TPOFF32 };
    let mut number = None;
    for c in codes {
        for r in c.relocs.iter().filter(|r| of_thread(r)) {
            let f = p.functions[c.id].ok_or_else(|| Refused::new("a function with no symbol"))?.0;
            let o = &mut p.object;
            let (symbol, flags) = match r.name {
                ModuleRelocTarget::User { index, .. } => {
                    let of = p.data_objects[DataId::from_u32(index)];
                    (of.ok_or_else(|| Refused::new("a thread's variable with no symbol"))?.0, PLACE)
                }
                _ => {
                    let named = || Symbol {
                        name: b"__tls_index".to_vec(),
                        value: 0,
                        size: 0,
                        kind: SymbolKind::Data,
                        scope: SymbolScope::Unknown,
                        weak: false,
                        section: SymbolSection::Undefined,
                        flags: SymbolFlags::None,
                    };
                    (*number.get_or_insert_with(|| o.add_symbol(named())), NUMBER)
                }
            };
            let (text, from) = (o.symbol(f).section.id(), o.symbol(f).value);
            let text = text.ok_or_else(|| Refused::new("a function in no section"))?;
            let offset = from + u64::from(r.offset);
            let r = Relocation { offset, symbol, addend: r.addend, flags };
            o.add_relocation(text, r).map_err(backend)?;
        }
    }
    Ok(())
}

/// How every function here begins, as `preserve_frame_pointers` has it: `push rbp; mov rbp, rsp`.
const START: &[u8] = &[0x55, 0x48, 0x89, 0xe5];

/// That, as Windows asks to be told it (`UNWIND_INFO`): version 1, 4 bytes, two codes, the frame
/// in `rbp`; at 4 the frame was set, at 1 `rbp` was pushed.
const UNWIND: &[u8] = &[1, 4, 2, 5, 4, 3, 1, 5 << 4];

/// `.pdata`: Windows calls the runtime's handler of a stack overflow (T-0393) only once it has
/// walked the stack to its end, and it walks by these. The registers a function saves are left
/// out: nothing is ever resumed at the end of such a walk.
fn unwinding(p: &mut ObjectProduct, codes: &[Code<'_>]) -> Result<(), Refused> {
    // TCC's linker reads this one as an offset from the start of the program.
    const FROM_IMAGE: RelocationFlags = RelocationFlags::Elf { r_type: elf::R_X86_64_RELATIVE };
    let o = &mut p.object;
    let info = o.add_section(Vec::new(), b".xdata".to_vec(), SectionKind::ReadOnlyData);
    o.append_section_data(info, UNWIND, 4);
    let info = o.section_symbol(info);
    let table = o.add_section(Vec::new(), b".pdata".to_vec(), SectionKind::ReadOnlyData);
    for c in codes.iter().filter(|c| c.bytes.starts_with(START)) {
        let f = p.functions[c.id].ok_or_else(|| Refused::new("a function with no symbol"))?.0;
        let Some((text, from)) = o.symbol_section_and_offset(f) else { continue };
        let at = o.append_section_data(table, &[0; 12], 4);
        let to = from + c.bytes.len() as u64;
        for (offset, symbol, addend) in [(at, text, from), (at + 4, text, to), (at + 8, info, 0)] {
            let r = Relocation { offset, symbol, addend: addend as i64, flags: FROM_IMAGE };
            o.add_relocation(table, r).map_err(backend)?;
        }
    }
    Ok(())
}

/// What a debugger is told of the program: its functions, its statics, and the types of both. Gives
/// how each struct is laid out, for the next build.
fn tell<'p>(
    p: &mut ObjectProduct,
    codes: &[Code<'_>],
    files: &HashMap<String, String>,
    prog: &mut Program<'p>,
    kept: Option<&Kept<'p>>,
    data: &[(DataId, Sym)],
) -> Result<Layouts, Refused> {
    let mut at = Vec::with_capacity(codes.len());
    let (mut text, mut size) = (None, 0);
    for c in codes {
        let f = p.functions[c.id].ok_or_else(|| Refused::new("a function with no symbol"))?.0;
        let Some((section, from)) = p.object.symbol_section_and_offset(f) else { continue };
        text = Some(section);
        size = size.max(from + c.bytes.len() as u64);
        at.push((from, &c.told));
    }
    let Some(text) = text else { return Ok(Layouts::new()) };
    at.sort_unstable_by_key(|(from, _)| *from);
    let mut info = Info::new(files, size);
    for (from, told) in at {
        info.function(from, told).ok_or_else(|| Refused::new("what a function told of itself"))?;
    }
    for (d, s) in data {
        let name = prog.names.name(*s).clone();
        let Some(Entity::Global(g)) = prog.entities.get(s) else { continue };
        let own = !g.external && g.owner == Owner::Program && !g.thread_local;
        if !own || debug::shown(&name).is_none() || name.contains('.') {
            continue;
        }
        if let Some((symbol, _)) = p.data_objects[*d] {
            info.global(&name, &debug::type_text(&prog.types, g.ty), symbol);
        }
    }
    let mut layouts = Layouts::new();
    let mut layout = |name: &str| -> Option<Rc<[u8]>> {
        let sign = kept.and_then(|k| k.type_sign(name));
        let had = sign.and_then(|s| kept?.layout(name, s));
        let layout = match had {
            Some(l) => l.into(),
            None => prog.layout(name)?,
        };
        if let Some(sign) = sign {
            layouts.push((name.to_owned(), sign, layout.clone()));
        }
        Some(layout)
    };
    info.finish(&mut p.object, text, &mut layout).map_err(backend)?;
    Ok(layouts)
}

fn compile(
    ctx: &mut Context,
    id: FuncId,
    isa: &OwnedTargetIsa,
    notes: Option<&Notes>,
) -> Result<Code<'static>, Refused> {
    if let Err(e) = ctx.compile(&**isa, &mut ControlPlane::default()) {
        return Err(backend(format!("{:?}", e.inner)));
    }
    let Some(code) = ctx.compiled_code() else { return Err(backend("no code")) };
    let relocs =
        code.buffer.relocs().iter().map(|r| ModuleReloc::from_mach_reloc(r, &ctx.func, id));
    Ok(Code {
        id,
        align: u64::from(code.buffer.alignment),
        bytes: Cow::Owned(code.buffer.data().to_vec()),
        relocs: relocs.collect(),
        told: Cow::Owned(notes.map_or(Vec::new(), |n| n.told(code))),
    })
}

impl<'p> Emit<'p> {
    fn lower_all(&mut self, send: &mpsc::Sender<Lowered>) -> Result<(), Refused> {
        let mut ctx = FunctionBuilderContext::new();
        loop {
            if let Some(s) = self.todo.pop() {
                let name = self.prog.names.name(s).clone();
                let func = self.function(s, &mut ctx).map_err(|r| r.within(&name))?;
                // A compiler thread that stopped says why when it is joined.
                if let Some(func) = func {
                    let _ = send.send(func);
                }
            } else if let Some((s, plain)) = self.todo_data.pop() {
                let name = self.prog.names.name(s).clone();
                match plain {
                    Some(plain) => self.define_plain(s, plain),
                    None => self.define(s),
                }
                .map_err(|r| r.within(&name))?;
            } else {
                break;
            }
        }
        self.thread_statics()?;
        // What the threads' statics start as may name more.
        if self.todo.is_empty() && self.todo_data.is_empty() {
            return Ok(());
        }
        Err(Refused::new("a thread's static that starts as a function's address"))
    }

    /// The last build's code for the function `s`, whose key is `key`, where that is still what
    /// lowering it would make. What it asked for is asked for again, in its order.
    fn last(&mut self, s: Sym, key: u64) -> Result<Option<Code<'p>>, Refused> {
        let Some(kept) = &mut self.kept else { return Ok(None) };
        let Some(was) = kept.has(self.prog.names.name(s), key) else { return Ok(None) };
        let Some(asks) = kept.asked(was, &mut self.prog.names) else { return Ok(None) };
        let mut asked = Vec::with_capacity(asks.len());
        for a in asks {
            asked.push(match a {
                Ask::Func(s) => {
                    let id = match self.ids.get(&s) {
                        Some(id) => *id,
                        None => {
                            let Ok(has_body) = self.prog.has_body(s) else { return Ok(None) };
                            self.declared(s, has_body)?
                        }
                    };
                    Asked::Func(s, id)
                }
                // A static of the function's own is there only once the function is read.
                Ask::Global(s) => {
                    let id = match self.data.get(&s) {
                        Some(id) => *id,
                        None => match self.global_of(s) {
                            Ok(id) => id,
                            Err(_) => return Ok(None),
                        },
                    };
                    Asked::Global(s, id)
                }
                Ask::Text(bytes) => Asked::Text(bytes.into(), self.literal(bytes)?),
                Ask::Thread(s, at) => {
                    let Ok(Entity::Global(g)) = self.prog.entity(s) else { return Ok(None) };
                    if self.thread_place(s, &g)? != at {
                        return Ok(None);
                    }
                    Asked::Thread(s, at)
                }
            });
        }
        let id = self.declared(s, true)?;
        Ok(self.kept.as_mut().and_then(|k| k.code(was, (s, id, key), asked)))
    }

    /// Lowers the function `s`, unless the last build's code for it holds.
    fn function(
        &mut self,
        s: Sym,
        ctx: &mut FunctionBuilderContext,
    ) -> Result<Option<Lowered>, Refused> {
        let key = self.kept.as_ref().and_then(|k| k.key(self.prog.names.name(s)));
        if let Some(key) = key {
            if let Some(code) = self.last(s, key)? {
                self.again.push(code);
                return Ok(None);
            }
        }
        let known = self.func(s)?;
        let Entity::Func(f) = self.prog.entity(s)? else { return Err(Refused::new("no body")) };
        let Some((toks, at, params)) = &f.body else { return Err(Refused::new("no body")) };
        let body = Reader::new(&mut self.prog, toks.clone(), *at).function(s, &f.ty, params)?;
        let mut func = ir::Function::with_name_signature(
            ir::UserFuncName::user(0, known.id.as_u32()),
            ir::Signature::new(self.conv.cranelift()),
        );
        self.asked = key.map(|_| Vec::new());
        self.notes = self.told.then(|| {
            let c = self.prog.names.name(s).clone();
            let mut notes = Notes::new(self.prog.traced(&c).unwrap_or(&c));
            if f.ty.ret != Ty::VOID {
                notes.result(debug::type_text(&self.prog.types, f.ty.ret));
            }
            notes
        });
        lower::lower(self, &mut func, ctx, &body, &f.ty)?;
        if let (Some(kept), Some(key), Some(asked)) = (&mut self.kept, key, self.asked.take()) {
            kept.lowered((s, known.id, key), asked);
        }
        if std::env::var_os("DZ_CLIF_DUMP").is_some() {
            eprintln!("; {}\n{func}", self.prog.names.name(s));
        }
        Ok(Some((known.id, func, self.notes.take())))
    }

    /// The number that the function `s` gives, and its type, where that is all it does.
    pub fn number(&mut self, s: Sym) -> Option<(Const, Ty)> {
        if let Some(known) = self.numbers.get(&s) {
            return *known;
        }
        let number = self.read_number(s);
        self.numbers.insert(s, number);
        number
    }

    fn read_number(&mut self, s: Sym) -> Option<(Const, Ty)> {
        if !self.prog.gives_a_number(s) {
            return None;
        }
        let Entity::Func(f) = self.prog.entity(s).ok()? else { return None };
        let (toks, at, params) = f.body.as_ref()?;
        let body =
            Reader::new(&mut self.prog, toks.clone(), *at).function(s, &f.ty, params).ok()?;
        let given = body.stmts.iter().find_map(|s| match s {
            Stmt::Return(e) => *e,
            _ => None,
        })?;
        let (number, of) = data::constant(&mut self.prog, &body, given).ok()?;
        let number = data::cast(&self.prog, number, of, f.ty.ret).ok()?;
        (!matches!(number, Const::Addr(..))).then_some((number, f.ty.ret))
    }

    /// Notes something the function being lowered asks for, the first time it does.
    fn ask(&mut self, a: Asked) {
        if let Some(asked) = &mut self.asked {
            if !asked.iter().any(|b| a.is(b)) {
                asked.push(a);
            }
        }
    }

    /// The number of the function `s`, which is made if it is the program's. Its types are not
    /// said: the module compares what each function is declared with, and what is used again was
    /// never read.
    fn declared(&mut self, s: Sym, has_body: bool) -> Result<FuncId, Refused> {
        if let Some(id) = self.ids.get(&s) {
            return Ok(*id);
        }
        let name = self.prog.names.name(s);
        let linkage = match has_body {
            false => Linkage::Import,
            true if ROOTS.contains(&&**name) || &**name == HOT_ROOT => Linkage::Export,
            true => Linkage::Local,
        };
        let untold = ir::Signature::new(self.conv.cranelift());
        let id = self.module.declare_function(name, linkage, &untold).map_err(backend)?;
        self.ids.insert(s, id);
        if has_body {
            self.todo.push(s);
        }
        Ok(id)
    }

    /// The function `s`, made if it is the program's.
    pub fn func(&mut self, s: Sym) -> Result<Known, Refused> {
        let known = self.known(s)?;
        self.ask(Asked::Func(s, known.id));
        Ok(known)
    }

    fn known(&mut self, s: Sym) -> Result<Known, Refused> {
        if let Some(k) = self.funcs.get(&s) {
            return Ok(k.clone());
        }
        let name = self.prog.names.name(s).clone();
        let Entity::Func(f) = self.prog.entity(s)? else {
            return Err(Refused::new(format!("`{name}` as a function")));
        };
        let abi = Rc::new(abi::of(&mut self.prog, &f.ty, self.conv)?);
        let id = self.declared(s, f.body.is_some())?;
        let known = Known { id, ty: f.ty.clone(), abi, noreturn: f.noreturn };
        self.funcs.insert(s, known.clone());
        Ok(known)
    }

    /// The pointer to the header's function `s` that the C file beside the program has.
    pub fn foreign(&mut self, s: Sym) -> Result<DataId, Refused> {
        self.ask(Asked::Other);
        let name = self.prog.foreign_pointer(s);
        self.module.declare_data(&name, Linkage::Import, false, false).map_err(backend)
    }

    pub fn global(&mut self, s: Sym) -> Result<DataId, Refused> {
        let id = self.global_of(s)?;
        self.ask(Asked::Global(s, id));
        Ok(id)
    }

    fn global_of(&mut self, s: Sym) -> Result<DataId, Refused> {
        if let Some(d) = self.data.get(&s) {
            return Ok(*d);
        }
        let name = self.prog.names.name(s).clone();
        if let Some(plain) = self.prog.plain(s) {
            let made = self.module.declare_data(&name, Linkage::Local, false, false);
            let id = made.map_err(backend)?;
            self.data.insert(s, id);
            self.todo_data.push((s, Some(plain)));
            return Ok(id);
        }
        let Entity::Global(g) = self.prog.entity(s)? else {
            return Err(Refused::new(format!("`{name}` as a global")));
        };
        let linkage = if g.external { Linkage::Import } else { Linkage::Local };
        let made = self.module.declare_data(&name, linkage, g.writable, g.thread_local);
        let id = made.map_err(backend)?;
        self.data.insert(s, id);
        if !g.external {
            self.todo_data.push((s, None));
        }
        Ok(id)
    }

    /// A string literal's bytes, and the zero after them.
    pub fn text(&mut self, n: u32) -> Result<DataId, Refused> {
        let text = self.prog.names.texts[n as usize].clone();
        let id = self.literal(&text)?;
        self.ask(Asked::Text(text, id));
        Ok(id)
    }

    /// Those of `text`, once for all that are the same.
    fn literal(&mut self, text: &[u8]) -> Result<DataId, Refused> {
        if let Some(d) = self.texts.get(text) {
            return Ok(*d);
        }
        let mut bytes = text.to_vec();
        bytes.push(0);
        let id = self.module.declare_anonymous_data(false, false).map_err(backend)?;
        let mut d = DataDescription::new();
        d.define(bytes.into());
        self.module.define_data(id, &d).map_err(backend)?;
        self.texts.insert(text.into(), id);
        Ok(id)
    }

    /// Where the static `s` of a thread's own is among the thread's.
    pub fn thread_local(&mut self, s: Sym, g: &Global) -> Result<u64, Refused> {
        let at = self.thread_place(s, g)?;
        self.ask(Asked::Thread(s, at));
        Ok(at)
    }

    fn thread_place(&mut self, s: Sym, g: &Global) -> Result<u64, Refused> {
        if let Some(at) = self.threads.get(&s) {
            return Ok(*at);
        }
        let (size, align) = self.prog.size_align(g.ty)?;
        let at = self.thread_size.next_multiple_of(align.max(g.align));
        if at + size > THREAD_BYTES || align > 16 {
            return Err(Refused::new(
                "`#[thread_local]` statics of more than 2 GiB, or aligned past 16 bytes",
            ));
        }
        self.thread_size = at + size;
        self.threads.insert(s, at);
        self.thread_order.push(s);
        Ok(at)
    }

    /// What every thread's statics start as, which `rt.c` copies for each thread.
    fn thread_statics(&mut self) -> Result<(), Refused> {
        let (mut bytes, mut d) = (vec![0; 8], DataDescription::new());
        for s in std::mem::take(&mut self.thread_order) {
            let Entity::Global(g) = self.prog.entity(s)? else { continue };
            // One that the program does not say starts as zeros, which need not be in the program.
            if g.init.is_some() {
                let at = self.threads[&s];
                let end = at + self.prog.size_align(g.ty)?.0;
                bytes.resize(bytes.len().max(end as usize), 0);
                self.write(&g, at, &mut bytes, &mut d)?;
            }
        }
        let told = bytes.len() as u64;
        let size = self.thread_size.max(told);
        d.define(bytes.into());
        d.set_align(16);
        self.keep("dz_clif_thread_start", &d)?;
        let mut n = DataDescription::new();
        n.define([size.to_le_bytes(), told.to_le_bytes()].concat().into());
        self.keep("dz_clif_thread_size", &n)
    }

    /// Data `rt.c` names.
    fn keep(&mut self, name: &str, d: &DataDescription) -> Result<(), Refused> {
        let id = self.module.declare_data(name, Linkage::Export, false, false).map_err(backend)?;
        self.module.define_data(id, d).map_err(backend)
    }

    /// The constant `s`, which is `plain`, as [`Emit::define`] makes it from its C.
    fn define_plain(&mut self, s: Sym, plain: Plain<'p>) -> Result<(), Refused> {
        let mut d = DataDescription::new();
        d.set_align(if matches!(plain, Plain::Text(_)) { 1 } else { 8 });
        match plain {
            Plain::Text(text) => d.define([text, &[0]].concat().into()),
            Plain::Locations(rows) => {
                let mut bytes = Vec::with_capacity(rows.len() * 24);
                let mut had: Option<([&str; 2], [ir::GlobalValue; 2])> = None;
                for (at, (names, [line, column])) in (0..).step_by(24).zip(rows) {
                    // Those of a table name the same two.
                    let texts = match had {
                        Some((of, texts)) if of == names => texts,
                        _ => {
                            let [file, function] = names.map(|n| self.prog.names.sym(n));
                            let of = [self.global_of(file)?, self.global_of(function)?];
                            of.map(|id| self.module.declare_data_in_data(id, &mut d))
                        }
                    };
                    had = Some((names, texts));
                    d.write_data_addr(at, texts[0], 0);
                    d.write_data_addr(at + 8, texts[1], 0);
                    bytes.extend([0; 16]);
                    bytes.extend(line.to_le_bytes());
                    bytes.extend(column.to_le_bytes());
                }
                d.define(bytes.into());
            }
            Plain::Site([name, file]) => {
                d.define(vec![0; 16].into());
                for (at, text) in [(0, name), (8, file)] {
                    let id = self.literal(text)?;
                    let v = self.module.declare_data_in_data(id, &mut d);
                    d.write_data_addr(at, v, 0);
                }
            }
        }
        let id = self.global_of(s)?;
        self.module.define_data(id, &d).map_err(backend)
    }

    fn define(&mut self, s: Sym) -> Result<(), Refused> {
        let Entity::Global(g) = self.prog.entity(s)? else { return Ok(()) };
        let (size, align) = self.prog.size_align(g.ty)?;
        let mut d = DataDescription::new();
        d.set_align(align.max(g.align));
        let size = usize::try_from(size).map_err(backend)?;
        if g.init.is_none() {
            d.define_zeroinit(size.max(1));
        } else {
            let mut bytes = vec![0; size];
            self.write(&g, 0, &mut bytes, &mut d)?;
            d.define(bytes.into());
        }
        let id = self.global(s)?;
        self.module.define_data(id, &d).map_err(backend)
    }

    /// Writes what `g` starts as into `bytes` at `base`, and its addresses into `d`.
    fn write(
        &mut self,
        g: &Global,
        base: u64,
        bytes: &mut [u8],
        d: &mut DataDescription,
    ) -> Result<(), Refused> {
        let Some((toks, at)) = &g.init else { return Ok(()) };
        let mut r = Reader::new(&mut self.prog, toks.clone(), *at);
        let init = r.init()?;
        let body: Body = r.body;
        let mut leaves: Vec<Leaf> = Vec::new();
        data::plan(&mut self.prog, &body, g.ty, base, &init, &mut leaves)?;
        for Leaf { at, ty, e, bits } in leaves {
            let at = at as usize;
            if bits.count > 0 {
                let v = data::integer(&mut self.prog, &body, e)?;
                let end = at + self.prog.types.size(ty) as usize;
                let Some(to) = bytes.get_mut(at..end) else {
                    return Err(Refused::new("a value past the end"));
                };
                let mask = u64::MAX >> (64 - bits.count) << bits.from;
                for (i, b) in to.iter_mut().enumerate() {
                    let of = |v: u64| (v >> (8 * i)) as u8;
                    *b = *b & !of(mask) | of(v << bits.from) & of(mask);
                }
                continue;
            }
            let mut put = |v: &[u8]| -> Result<(), Refused> {
                let to = bytes.get_mut(at..at + v.len());
                to.ok_or_else(|| Refused::new("a value past the end"))?.copy_from_slice(v);
                Ok(())
            };
            if self.prog.types.is_aggregate(ty) {
                let Expr::Text(s) = *body.expr(e) else {
                    return Err(Refused::new("a struct that is not a constant"));
                };
                let text = self.prog.names.texts[s as usize].clone();
                let room = self.prog.types.size(ty) as usize;
                put(&text[..text.len().min(room)])?;
                continue;
            }
            let (c, from) = data::constant(&mut self.prog, &body, e)?;
            let odd = || Refused::new("a constant of another type");
            match (c, self.prog.types.kind(ty).clone()) {
                (Const::Int(v), Kind::Bool) => put(&[u8::from(v != 0)])?,
                (Const::Int(v), Kind::Int(n, _)) => put(&v.to_le_bytes()[..n as usize])?,
                (Const::Int(v), Kind::Ptr(_)) => put(&v.to_le_bytes())?,
                (Const::Int(v), Kind::F64) if self.prog.types.is_signed(from) => {
                    put(&(v as i64 as f64).to_le_bytes())?
                }
                (Const::Int(v), Kind::F32) if self.prog.types.is_signed(from) => {
                    put(&(v as i64 as f32).to_le_bytes())?
                }
                (Const::F32(v), Kind::F32) => put(&v.to_le_bytes())?,
                (Const::F64(v), Kind::F32) => put(&(v as f32).to_le_bytes())?,
                (Const::F64(v), Kind::F64) => put(&v.to_le_bytes())?,
                (Const::F32(v), Kind::F64) => put(&f64::from(v).to_le_bytes())?,
                (Const::Addr(t, by), Kind::Ptr(_) | Kind::Int(8, _)) => {
                    let is_func = match t {
                        Target::Name(n) => matches!(self.prog.entity(n)?, Entity::Func(_)),
                        Target::Text(_) => false,
                    };
                    let at = u32::try_from(at).map_err(backend)?;
                    match t {
                        Target::Name(n) if is_func && by == 0 => {
                            let id = self.func(n)?.id;
                            let f = self.module.declare_func_in_data(id, d);
                            d.write_function_addr(at, f);
                        }
                        Target::Name(_) if is_func => return Err(odd()),
                        _ => {
                            let id = match t {
                                Target::Name(n) => self.global(n)?,
                                Target::Text(s) => self.text(s)?,
                            };
                            let v = self.module.declare_data_in_data(id, d);
                            d.write_data_addr(at, v, by);
                        }
                    }
                }
                _ => return Err(odd()),
            }
        }
        Ok(())
    }
}
