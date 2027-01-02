//! A body to Cranelift's own form. A scalar whose address nothing takes is a variable, which
//! Cranelift keeps in registers; everything else is in the frame, a struct always.

use std::rc::Rc;

use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{
    self, types, Block, BlockArg, FuncRef, GlobalValue, InstBuilder, MemFlags, StackSlot,
    StackSlotData, StackSlotKind, TrapCode, Value,
};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Switch, Variable};
use cranelift_module::Module;

use crate::abi::{self, Abi, Part, Pass};
use crate::ast::{Body, Expr, Init, Local, Stmt, E};
use crate::data::{self, Const, Leaf};
use crate::debug;
use crate::emit::{Emit, Known};
use crate::frames;
use crate::program::{Entity, Owner};
use crate::token::{FastMap, Op, Sym};
use crate::types::{Bits, FnTy, Kind, Ty};
use crate::Refused;

/// A place in memory: in the frame, or where a pointer points.
#[derive(Clone, Copy, Debug)]
struct Mem {
    base: Base,
    at: i32,
}

#[derive(Clone, Copy, Debug)]
enum Base {
    Slot(StackSlot),
    Ptr(Value),
}

impl Mem {
    fn ptr(v: Value) -> Mem {
        Mem { base: Base::Ptr(v), at: 0 }
    }

    fn plus(self, by: u64) -> Result<Mem, Refused> {
        let at = i64::from(self.at) + by as i64;
        let at = i32::try_from(at).map_err(|_| Refused::new("a type of more than 2 GiB"))?;
        Ok(Mem { at, ..self })
    }
}

/// Whether code says how far a thing is, and not where a table says it is. On Windows it always does,
/// all of a program being linked together. Elsewhere what the object does not define may be a
/// library's, and on ARM `cranelift-object` cannot say how far anything but a function is.
fn is_near(defined: bool) -> bool {
    cfg!(windows) || (defined && cfg!(all(target_os = "linux", target_arch = "x86_64")))
}

/// What an expression gives: a scalar, or where a struct is.
#[derive(Clone, Copy, Debug)]
enum V {
    None,
    One(Value),
    In(Mem),
}

#[derive(Clone, Copy)]
enum Place {
    Var(Variable),
    In(Mem),
    /// A bit field of the integer there: what type that is held as, and whether it is signed.
    Bits(Mem, Bits, ir::Type, bool),
}

/// Part of the frame, given back once what it was for is over, so a long body whose blocks
/// each hold a struct keeps one of them, not all.
#[derive(Clone, Copy)]
struct Room {
    slot: StackSlot,
    size: u32,
}

/// The largest copy written out rather than made by `memcpy`.
const INLINE_BYTES: u64 = 128;

/// A trap where the program can never be: what follows a call that does not return.
const NEVER: TrapCode = TrapCode::unwrap_user(1);

/// The integer types, each at its place in `dz_rt.h`'s list: the signed ones first.
const INTS: [(&str, Ty); 10] = [
    ("i8", Ty::I8),
    ("i16", Ty::I16),
    ("i32", Ty::I32),
    ("i64", Ty::I64),
    ("isize", Ty::I64),
    ("u8", Ty::U8),
    ("u16", Ty::U16),
    ("u32", Ty::U32),
    ("u64", Ty::U64),
    ("usize", Ty::U64),
];

/// The operator, the type and its place of `dz_sum_i32` and its like, `dz_rt.h`'s.
fn sum_of(name: &str) -> Option<(u8, Ty, i64)> {
    let (what, of) = name.strip_prefix("dz_")?.split_once('_')?;
    let op = match what {
        "sum" => b'+',
        "diff" => b'-',
        "prod" => b'*',
        _ => return None,
    };
    let at = INTS.iter().position(|(n, _)| *n == of)?;
    Some((op, INTS[at].1, at as i64))
}

pub struct Lower<'a, 'p> {
    em: &'a mut Emit<'p>,
    body: &'a Body,
    b: FunctionBuilder<'a>,
    ret: Ty,
    abi: Rc<Abi>,
    /// Where the caller wants a struct result.
    out: Option<Value>,
    locals: Vec<Option<Place>>,
    breaks: Vec<Block>,
    continues: Vec<Block>,
    labels: FastMap<Sym, Block>,
    /// Whether what comes next can be reached.
    live: bool,
    funcs: FastMap<(u32, bool), FuncRef>,
    globals: FastMap<u32, GlobalValue>,
    /// This thread's statics, and the head of its trace frames, asked for once at the top.
    thread: Option<Value>,
    trace: Option<Value>,
    /// The rooms held by the statement being lowered, and by each block open.
    held: Vec<Room>,
    blocks: Vec<Vec<Room>>,
    free: Vec<Room>,
    /// The line what is lowered now is of, by its number in `Names`.
    line: u32,
    /// Where in the frame a debugger finds each variable it is told of, by its number.
    homes: FastMap<u32, StackSlot>,
}

type R<T> = Result<T, Refused>;

/// Lowers `body` into `func`.
pub fn lower(
    em: &mut Emit<'_>,
    func: &mut ir::Function,
    ctx: &mut FunctionBuilderContext,
    body: &Body,
    ty: &FnTy,
) -> R<()> {
    let abi = Rc::new(abi::of(&mut em.prog, ty, em.conv)?);
    func.signature = abi.signature.clone();
    let b = FunctionBuilder::new(func, ctx);
    let mut l = Lower {
        em,
        body,
        b,
        ret: ty.ret,
        abi,
        out: None,
        locals: vec![None; body.locals.len()],
        breaks: Vec::new(),
        continues: Vec::new(),
        labels: FastMap::default(),
        live: true,
        funcs: FastMap::default(),
        globals: FastMap::default(),
        thread: None,
        trace: None,
        held: Vec::new(),
        blocks: Vec::new(),
        free: Vec::new(),
        line: 0,
        homes: FastMap::default(),
    };
    l.function()?;
    let frame = l.trace_frame();
    l.b.seal_all_blocks();
    l.b.finalize();
    if let Some(slot) = frame {
        frames::lighten(func, slot);
    }
    Ok(())
}

impl Lower<'_, '_> {
    /// Where the function's trace frame is, if it has one.
    fn trace_frame(&self) -> Option<StackSlot> {
        let names = &self.em.prog.names;
        let is = |l: &Local| l.name.is_some_and(|n| &**names.name(n) == "dz_tf");
        let i = self.body.locals.iter().position(is)?;
        match self.locals[i] {
            Some(Place::In(Mem { base: Base::Slot(s), at: 0 })) => Some(s),
            _ => None,
        }
    }

    fn function(&mut self) -> R<()> {
        let entry = self.b.create_block();
        self.b.append_block_params_for_function_params(entry);
        self.b.switch_to_block(entry);
        self.at(self.body.line);
        // The parameters' own block, which lasts the whole function.
        self.blocks.push(Vec::new());
        let mut given = self.abi.as_given(self.b.block_params(entry)).into_iter();
        let mut next = || given.next().ok_or_else(|| Refused::new("a parameter with no value"));
        if self.abi.ret == Pass::Pointer {
            self.out = Some(next()?);
        }
        let abi = self.abi.clone();
        for (i, p) in abi.params.iter().enumerate() {
            let ty = self.body.locals[i].ty;
            let place = match p {
                Pass::Nothing => return Err(Refused::new("a `void` parameter")),
                Pass::Pointer | Pass::Stack(_) => Place::In(Mem::ptr(next()?)),
                Pass::Value(_) => {
                    let place = self.new_local(i as u32)?;
                    match place {
                        Place::Var(var) => self.b.def_var(var, next()?),
                        Place::In(m) => self.store(m, next()?),
                        Place::Bits(..) => {}
                    }
                    place
                }
                Pass::Parts(parts) => {
                    let place = self.new_local(i as u32)?;
                    let Place::In(m) = place else {
                        return Err(Refused::new("a struct that is no place"));
                    };
                    let size = self.em.prog.types.size(ty);
                    for part in parts {
                        self.store_part(m, size, *part, next()?)?;
                    }
                    place
                }
            };
            self.locals[i] = Some(place);
            self.show(i as u32, true, true)?;
        }
        if let Some(notes) = &mut self.em.notes {
            notes.begin();
        }
        self.at(self.body.line);
        // Asked for once, here, where every use can see it: a function runs on one thread.
        let (mut thread, mut trace) = (false, false);
        for e in &self.body.exprs {
            if let Expr::Name(n) = e {
                if let Some(Entity::Global(g)) = self.em.prog.entities.get(n) {
                    if g.thread_local {
                        *if g.external { &mut trace } else { &mut thread } = true;
                    }
                }
            }
        }
        if thread {
            self.thread = Some(self.call_named("dz_clif_thread", &[])?);
        }
        if trace {
            self.trace = Some(if self.em.reaches_threads {
                let top = self.em.prog.names.sym("dz_trace_top");
                let id = self.em.global(top)?;
                let r = self.data_ref(id);
                self.b.ins().tls_value(types::I64, r)
            } else {
                self.call_named("dz_clif_trace", &[])?
            });
        }
        let body = self.body;
        self.stmts(&body.stmts)?;
        // Also where nothing reaches the end: what follows an `if` whose branches both return is
        // jumped to from what is dead in them, and a block with no instruction is not in the
        // function, which Cranelift's verifier refuses (T-1240).
        if self.live && self.abi.ret == Pass::Nothing {
            self.b.ins().return_(&[]);
        } else {
            self.b.ins().trap(NEVER);
        }
        Ok(())
    }

    // --- what a debugger is told

    /// What is lowered next is of the line `line`, if that is one.
    fn at(&mut self, line: u32) {
        self.line = line;
        if let Some(notes) = &mut self.em.notes {
            if let Some((file, n)) = self.em.prog.names.place(line) {
                self.b.set_srcloc(notes.place(&file, n));
            }
        }
    }

    /// Tells of the local `n`, which has its value from here on, if it `is_set`.
    fn show(&mut self, n: u32, is_param: bool, is_set: bool) -> R<()> {
        let l = &self.body.locals[n as usize];
        let (Some(name), Some(place)) = (l.name, self.locals[n as usize]) else { return Ok(()) };
        if self.em.notes.is_none() || self.line == 0 {
            return Ok(());
        }
        let name = self.em.prog.names.name(name).clone();
        let Some(name) = debug::shown(&name) else { return Ok(()) };
        let (slot, through) = match place {
            Place::In(Mem { base: Base::Slot(s), at: 0 }) => (s, false),
            Place::In(m) => {
                let (at, home) = (self.addr(m), self.home()?);
                self.b.ins().stack_store(at, home, 0);
                (home, true)
            }
            Place::Var(var) => {
                let home = self.home()?;
                if is_set {
                    let v = self.b.use_var(var);
                    self.b.ins().stack_store(v, home, 0);
                }
                self.homes.insert(var.as_u32(), home);
                (home, false)
            }
            Place::Bits(..) => return Ok(()),
        };
        let ty = debug::type_text(&self.em.prog.types, l.ty);
        if let Some(notes) = &mut self.em.notes {
            if !is_param {
                notes.open();
            }
            notes.var(name, ty, slot, through, is_param);
        }
        self.at(self.line);
        Ok(())
    }

    /// Eight bytes of the frame, for as long as the block open now.
    fn home(&mut self) -> R<StackSlot> {
        let mark = self.held.len();
        self.room(8, 8)?;
        let slot = self.held[mark].slot;
        self.keep(mark);
        Ok(slot)
    }

    fn set_var(&mut self, var: Variable, v: Value) {
        self.b.def_var(var, v);
        if let Some(home) = self.homes.get(&var.as_u32()) {
            self.b.ins().stack_store(v, *home, 0);
        }
    }

    // --- the frame

    fn room(&mut self, size: u64, align: u64) -> R<Mem> {
        let bytes = u32::try_from(size.max(1).next_multiple_of(8))
            .ok()
            .filter(|n| *n < 1 << 30)
            .ok_or_else(|| Refused::new("a value too large for the stack"))?;
        // The frame is aligned to 16; for more, room for the address to be rounded up.
        let over = align > 16;
        let bytes = if over { bytes + align as u32 } else { bytes };
        let found = self.free.iter().position(|r| r.size == bytes);
        let room = match found {
            Some(i) => self.free.swap_remove(i),
            None => {
                let data = StackSlotData::new(StackSlotKind::ExplicitSlot, bytes, 4);
                Room { slot: self.b.create_sized_stack_slot(data), size: bytes }
            }
        };
        self.held.push(room);
        if !over {
            return Ok(Mem { base: Base::Slot(room.slot), at: 0 });
        }
        let p = self.b.ins().stack_addr(types::I64, room.slot, 0);
        let p = self.b.ins().iadd_imm(p, align as i64 - 1);
        Ok(Mem::ptr(self.b.ins().band_imm(p, -(align as i64))))
    }

    fn room_for(&mut self, t: Ty) -> R<Mem> {
        let (size, align) = self.em.prog.size_align(t)?;
        self.room(size, align)
    }

    /// What was held since `mark` is the block's, not the statement's: a local, or a compound
    /// literal, which lives as long as the block it is in (C11 6.5.2.5).
    fn keep(&mut self, mark: usize) {
        let kept = self.held.split_off(mark);
        if let Some(block) = self.blocks.last_mut() {
            block.extend(kept);
        }
    }

    fn new_local(&mut self, n: u32) -> R<Place> {
        let l = &self.body.locals[n as usize];
        let (ty, addressed, written) = (l.ty, l.addressed, l.align);
        if !addressed && !self.em.prog.types.is_aggregate(ty) {
            let r = abi::register(&self.em.prog, ty)?;
            return Ok(Place::Var(self.b.declare_var(r)));
        }
        let (size, align) = self.em.prog.size_align(ty)?;
        let align = align.max(written);
        // Where it is is worked out where it is declared, which a jump could go past.
        if align > 16 && self.body.stmts.iter().any(has_label) {
            return Err(Refused::new("a type aligned past 16 bytes where there is a jump"));
        }
        let mark = self.held.len();
        let m = self.room(size, align)?;
        self.keep(mark);
        Ok(Place::In(m))
    }

    // --- memory

    /// Memory the program reached by a pointer of its own may be anywhere, and need not be
    /// aligned as Cranelift would like it.
    fn load(&mut self, t: ir::Type, m: Mem) -> Value {
        match m.base {
            Base::Slot(s) => self.b.ins().stack_load(t, s, m.at),
            Base::Ptr(p) => self.b.ins().load(t, MemFlags::new(), p, m.at),
        }
    }

    fn store(&mut self, m: Mem, v: Value) {
        match m.base {
            Base::Slot(s) => self.b.ins().stack_store(v, s, m.at),
            Base::Ptr(p) => self.b.ins().store(MemFlags::new(), v, p, m.at),
        };
    }

    fn addr(&mut self, m: Mem) -> Value {
        match m.base {
            Base::Slot(s) => self.b.ins().stack_addr(types::I64, s, m.at),
            Base::Ptr(p) if m.at == 0 => p,
            Base::Ptr(p) => self.b.ins().iadd_imm(p, i64::from(m.at)),
        }
    }

    /// The pieces a copy of `size` bytes is made in.
    fn pieces(size: u64) -> impl Iterator<Item = (u64, ir::Type)> {
        let mut at = 0;
        std::iter::from_fn(move || {
            let t = match size - at {
                0 => return None,
                16.. => types::I8X16,
                8.. => types::I64,
                4.. => types::I32,
                2.. => types::I16,
                _ => types::I8,
            };
            let from = at;
            at += u64::from(t.bytes());
            Some((from, t))
        })
    }

    fn copy(&mut self, to: Mem, from: Mem, size: u64) -> R<()> {
        if size <= INLINE_BYTES {
            for (at, t) in Self::pieces(size) {
                let v = self.load(t, from.plus(at)?);
                self.store(to.plus(at)?, v);
            }
            return Ok(());
        }
        let (to, from) = (self.addr(to), self.addr(from));
        let n = self.b.ins().iconst(types::I64, size as i64);
        self.call_named("memcpy", &[to, from, n])?;
        Ok(())
    }

    /// `size` bytes of `byte`, written.
    fn fill(&mut self, to: Mem, byte: u8, size: u64) -> R<()> {
        if size <= INLINE_BYTES {
            let word = i64::from_ne_bytes([byte; 8]);
            for (at, t) in Self::pieces(size) {
                let v = match t {
                    types::I8X16 => {
                        let one = self.b.ins().iconst(types::I8, i64::from(byte));
                        self.b.ins().splat(types::I8X16, one)
                    }
                    types::I64 => self.b.ins().iconst(t, word),
                    t => self.b.ins().iconst(t, word & ((1 << t.bits()) - 1)),
                };
                self.store(to.plus(at)?, v);
            }
            return Ok(());
        }
        let to = self.addr(to);
        let v = self.b.ins().iconst(types::I32, i64::from(byte));
        let n = self.b.ins().iconst(types::I64, size as i64);
        self.call_named("memset", &[to, v, n])?;
        Ok(())
    }

    // --- calls

    fn func_ref(&mut self, known: &Known) -> FuncRef {
        // A linker brings a call to a function wherever it is.
        self.func_near(known, true)
    }

    fn func_near(&mut self, known: &Known, near: bool) -> FuncRef {
        let id = known.id;
        if let Some(f) = self.funcs.get(&(id.as_u32(), near)) {
            return *f;
        }
        let func = &mut self.b.func;
        let signature = func.import_signature(known.abi.signature.clone());
        let name = ir::UserExternalName { namespace: 0, index: id.as_u32() };
        let name = ir::ExternalName::user(func.declare_imported_user_function(name));
        let f = func.import_function(ir::ExtFuncData { name, signature, colocated: near });
        self.funcs.insert((id.as_u32(), near), f);
        f
    }

    fn data_ref(&mut self, id: cranelift_module::DataId) -> GlobalValue {
        if let Some(g) = self.globals.get(&id.as_u32()) {
            return *g;
        }
        let g = self.em.module.declare_data_in_func(id, self.b.func);
        if let ir::GlobalValueData::Symbol { colocated, .. } = &mut self.b.func.global_values[g] {
            *colocated = is_near(*colocated);
        }
        self.globals.insert(id.as_u32(), g);
        g
    }

    /// A call of a function of the runtime's or C's, of scalars.
    fn call_named(&mut self, name: &str, args: &[Value]) -> R<Value> {
        let s = self.em.prog.names.sym(name);
        let f = self.em.func(s)?;
        let r = self.func_ref(&f);
        let i = self.b.ins().call(r, args);
        let v = self.b.inst_results(i).first().copied();
        Ok(v.unwrap_or_else(|| Value::from_u32(u32::MAX - 1)))
    }

    fn never(&mut self) {
        self.b.ins().trap(NEVER);
        self.live = false;
        let dead = self.b.create_block();
        self.b.switch_to_block(dead);
    }

    /// Calls `f`, a struct result into `into` where it is given.
    fn call(&mut self, f: E, args: &[E], into: Option<Mem>) -> R<(V, Ty)> {
        let body = self.body;
        let mut known = None;
        if let Expr::Name(n) = *body.expr(f) {
            if let Some(v) = self.special(n, args)? {
                return Ok(v);
            }
            if let Some((number, t)) = self.em.number(n).filter(|_| args.is_empty()) {
                let r = abi::register(&self.em.prog, t)?;
                let v = match number {
                    Const::Int(v) => self.b.ins().iconst(r, narrow(v, r)),
                    Const::F32(v) => self.b.ins().f32const(v),
                    Const::F64(v) => self.b.ins().f64const(v),
                    Const::Addr(..) => return Err(Refused::new("a number that is an address")),
                };
                return Ok((V::One(v), t));
            }
            if let Entity::Func(f) = self.em.prog.entity(n)? {
                if !f.foreign {
                    known = Some(self.em.func(n)?);
                }
            }
        }
        let (ty, abi, through) = match &known {
            Some(k) => (k.ty.clone(), k.abi.clone(), None),
            None => {
                let t = self.em.prog.type_of(body, f)?;
                let Some(ty) = self.em.prog.types.callee(t) else {
                    return Err(Refused::new("a call of something that is no function"));
                };
                let abi = Rc::new(abi::of(&mut self.em.prog, &ty, self.em.conv)?);
                (ty, abi, Some(self.scalar(f)?))
            }
        };
        if args.len() < ty.params.len() || (args.len() > ty.params.len() && !ty.variadic) {
            return Err(Refused::new("a call with arguments its function does not take"));
        }
        if ty.variadic && known.is_some() {
            return Err(Refused::new("a call of a function that takes `...`"));
        }
        let mut signature = abi.signature.clone();
        let mut given = Vec::with_capacity(args.len() + 1);
        let mut result = V::None;
        if abi.ret == Pass::Pointer {
            let m = match into {
                Some(m) => m,
                None => self.room_for(ty.ret)?,
            };
            given.push(self.addr(m));
            result = V::In(m);
        }
        for ((&a, &t), p) in args.iter().zip(&ty.params).zip(&abi.params) {
            let v = match p {
                Pass::Nothing => return Err(Refused::new("a `void` argument")),
                Pass::Value(_) => self.scalar_as(a, t)?,
                Pass::Parts(parts) => {
                    let m = self.aggregate(a)?;
                    let size = self.em.prog.types.size(t);
                    for part in parts {
                        given.push(self.load_part(m, size, *part)?);
                    }
                    continue;
                }
                Pass::Stack(bytes) => {
                    let m = self.aggregate(a)?;
                    let size = self.em.prog.types.size(t);
                    if u64::from(*bytes) == size {
                        self.addr(m)
                    } else {
                        // More is read than the struct has.
                        let copy = self.room(u64::from(*bytes), 8)?;
                        self.copy(copy, m, size)?;
                        self.addr(copy)
                    }
                }
                Pass::Pointer => {
                    // The callee may write to what it is given: a copy, unless it was made here.
                    let made = matches!(body.expr(a), Expr::Call(..));
                    let m = self.aggregate(a)?;
                    if made {
                        self.addr(m)
                    } else {
                        let copy = self.room_for(t)?;
                        let size = self.em.prog.types.size(t);
                        self.copy(copy, m, size)?;
                        self.addr(copy)
                    }
                }
            };
            given.push(v);
        }
        // What `...` takes: a text, after the format the compiler wrote (spec §15.2).
        for r in &abi.unused {
            given.push(match *r {
                types::F64 => self.b.ins().f64const(0.0),
                r => self.b.ins().iconst(r, 0),
            });
        }
        let mut given = abi.ordered(given);
        for &a in &args[ty.params.len()..] {
            let (v, t) = self.scalar_typed(a)?;
            if self.em.prog.decayed(t).is_none() {
                return Err(Refused::new("something other than a pointer given to a `...`"));
            }
            signature.params.push(ir::AbiParam::new(types::I64));
            given.push(v);
        }
        let inst = match (known.as_ref(), through) {
            (Some(k), _) => {
                let r = self.func_ref(k);
                self.b.ins().call(r, &given)
            }
            (None, Some(p)) => {
                let sig = self.b.import_signature(signature);
                self.b.ins().call_indirect(sig, p, &given)
            }
            (None, None) => return Err(Refused::new("a call of nothing")),
        };
        let back = self.b.inst_results(inst).to_vec();
        if known.is_some_and(|k| k.noreturn) {
            self.never();
        }
        match &abi.ret {
            Pass::Value(_) => result = V::One(back[0]),
            Pass::Parts(parts) => {
                let m = match into {
                    Some(m) => m,
                    None => self.room_for(ty.ret)?,
                };
                let size = self.em.prog.types.size(ty.ret);
                for (part, v) in parts.iter().zip(back) {
                    self.store_part(m, size, *part, v)?;
                }
                result = V::In(m);
            }
            _ => {}
        }
        Ok((result, ty.ret))
    }

    /// The part of the struct of `size` bytes in `m` that a register has.
    fn load_part(&mut self, m: Mem, size: u64, (r, at): Part) -> R<Value> {
        let (from, left) = (m.plus(u64::from(at))?, size - u64::from(at));
        if u64::from(r.bytes()) <= left {
            return Ok(self.load(r, from));
        }
        let whole = self.room(8, 8)?;
        self.copy(whole, from, left)?;
        Ok(self.load(r, whole))
    }

    fn store_part(&mut self, m: Mem, size: u64, (r, at): Part, v: Value) -> R<()> {
        let (to, left) = (m.plus(u64::from(at))?, size - u64::from(at));
        if u64::from(r.bytes()) <= left {
            self.store(to, v);
            return Ok(());
        }
        let whole = self.room(8, 8)?;
        self.store(whole, v);
        self.copy(to, whole, left)
    }

    /// The functions better written out than called.
    fn special(&mut self, n: Sym, args: &[E]) -> R<Option<(V, Ty)>> {
        let name = self.em.prog.names.name(n).clone();
        let body = self.body;
        let size = |l: &mut Self, e: E| match data::integer(&mut l.em.prog, body, e) {
            Ok(n) if n <= INLINE_BYTES => Some(n),
            _ => None,
        };
        match (&*name, args) {
            ("memset", &[to, v, n]) => {
                let Some(n) = size(self, n) else { return Ok(None) };
                let Ok(v) = data::integer(&mut self.em.prog, body, v) else { return Ok(None) };
                let to = self.scalar(to)?;
                self.fill(Mem::ptr(to), v as u8, n)?;
                Ok(Some((V::One(to), Ty::VOID_PTR)))
            }
            ("memcpy", &[to, from, n]) => {
                let Some(n) = size(self, n) else { return Ok(None) };
                let (to, from) = (self.scalar(to)?, self.scalar(from)?);
                self.copy(Mem::ptr(to), Mem::ptr(from), n)?;
                Ok(Some((V::One(to), Ty::VOID_PTR)))
            }
            // Every `xs[i]`: the test here, and a call only where it fails.
            ("dz_index", &[i, len, at]) => {
                let i = self.scalar_as(i, Ty::U64)?;
                let len = self.scalar_as(len, Ty::U64)?;
                let (ok, bad) = (self.b.create_block(), self.b.create_block());
                self.b.set_cold_block(bad);
                let c = self.b.ins().icmp(IntCC::UnsignedLessThan, i, len);
                self.b.ins().brif(c, ok, &[], bad, &[]);
                self.b.switch_to_block(bad);
                let at = self.scalar(at)?;
                self.call_named("dz_panic_bounds", &[i, len, at])?;
                self.b.ins().trap(NEVER);
                self.b.switch_to_block(ok);
                Ok(Some((V::One(i), Ty::U64)))
            }
            // A debug build's `a + b`: the sum here, and a call only where it does not fit.
            (sum, &[a, b, at]) if sum_of(sum).is_some() => {
                let Some((op, ty, kind)) = sum_of(sum) else { return Ok(None) };
                let signed = kind < 5;
                let (a, b) = (self.scalar_as(a, ty)?, self.scalar_as(b, ty)?);
                let ins = self.b.ins();
                let (r, past) = match (op, signed) {
                    (b'+', true) => ins.sadd_overflow(a, b),
                    (b'+', false) => ins.uadd_overflow(a, b),
                    (b'-', true) => ins.ssub_overflow(a, b),
                    (b'-', false) => ins.usub_overflow(a, b),
                    (_, true) => ins.smul_overflow(a, b),
                    (_, false) => ins.umul_overflow(a, b),
                };
                let (ok, bad) = (self.b.create_block(), self.b.create_block());
                self.b.set_cold_block(bad);
                self.b.ins().brif(past, bad, &[], ok, &[]);
                self.b.switch_to_block(bad);
                let wide = |l: &mut Self, v: Value| match l.b.func.dfg.value_type(v) {
                    types::I64 => v,
                    _ if signed => l.b.ins().sextend(types::I64, v),
                    _ => l.b.ins().uextend(types::I64, v),
                };
                let (a, b) = (wide(self, a), wide(self, b));
                let what = self.b.ins().iconst(types::I32, i64::from(op) | kind << 8);
                let at = self.scalar(at)?;
                self.call_named("dz_panic_overflow", &[what, a, b, at])?;
                self.b.ins().trap(NEVER);
                self.b.switch_to_block(ok);
                Ok(Some((V::One(r), ty)))
            }
            ("dz_clif_sqrt" | "dz_clif_fabs", &[x]) => {
                let x = self.scalar_as(x, Ty::F64)?;
                let v = if &*name == "dz_clif_sqrt" {
                    self.b.ins().sqrt(x)
                } else {
                    self.b.ins().fabs(x)
                };
                Ok(Some((V::One(v), Ty::F64)))
            }
            ("dz_clif_sqrtf" | "dz_clif_fabsf", &[x]) => {
                let x = self.scalar_as(x, Ty::F32)?;
                let v = if &*name == "dz_clif_sqrtf" {
                    self.b.ins().sqrt(x)
                } else {
                    self.b.ins().fabs(x)
                };
                Ok(Some((V::One(v), Ty::F32)))
            }
            _ => Ok(None),
        }
    }

    // --- values

    fn is_aggregate(&self, t: Ty) -> bool {
        self.em.prog.types.is_aggregate(t)
    }

    /// Where a struct is.
    fn aggregate(&mut self, e: E) -> R<Mem> {
        match self.value(e)? {
            (V::In(m), _) => Ok(m),
            (_, t) => Err(Refused::new(format!(
                "a struct where there is a `{}`",
                self.em.prog.types.say(t)
            ))),
        }
    }

    /// A scalar, an array or function as its address.
    fn scalar(&mut self, e: E) -> R<Value> {
        Ok(self.scalar_typed(e)?.0)
    }

    fn scalar_typed(&mut self, e: E) -> R<(Value, Ty)> {
        match self.value(e)? {
            (V::One(v), t) => Ok((v, t)),
            (V::In(m), t) => match *self.em.prog.types.kind(t) {
                Kind::Array(of, _) => {
                    let p = self.em.prog.types.ptr(of);
                    Ok((self.addr(m), p))
                }
                _ => Err(Refused::new(format!(
                    "a `{}` where a number or a pointer was looked for",
                    self.em.prog.types.say(t)
                ))),
            },
            (V::None, _) => Err(Refused::new("the value of a call that gives none")),
        }
    }

    fn scalar_as(&mut self, e: E, to: Ty) -> R<Value> {
        // A test is a `bool` already: not widened to C's `int` and tested again.
        if to == Ty::BOOL {
            return self.test(e);
        }
        // A literal is written as what it is wanted as.
        if let Expr::Int(v, _) = *self.body.expr(e) {
            if let Kind::Int(n, _) = self.em.prog.types.kind(to) {
                let t = ir::Type::int(u16::from(*n) * 8).ok_or_else(|| Refused::new("an int"))?;
                return Ok(self.b.ins().iconst(t, narrow(v, t)));
            }
        }
        let (v, from) = self.scalar_typed(e)?;
        self.convert(v, from, to)
    }

    fn convert(&mut self, v: Value, from: Ty, to: Ty) -> R<Value> {
        if from == to {
            return Ok(v);
        }
        let types = &self.em.prog.types;
        let (ff, ft) = (types.is_float(from), types.is_float(to));
        let (from_signed, to_signed) = (types.is_signed(from), types.is_signed(to));
        if (ff && types.pointee(to).is_some()) || (ft && types.pointee(from).is_some()) {
            return Err(Refused::new(format!("a `{}` as a `{}`", types.say(from), types.say(to))));
        }
        if to == Ty::BOOL {
            return Ok(if ff {
                let zero = self.zero(from)?;
                self.b.ins().fcmp(FloatCC::NotEqual, v, zero)
            } else {
                self.b.ins().icmp_imm(IntCC::NotEqual, v, 0)
            });
        }
        let (rf, rt) = (abi::register(&self.em.prog, from)?, abi::register(&self.em.prog, to)?);
        Ok(match (ff, ft) {
            (true, true) if rf == types::F32 => self.b.ins().fpromote(types::F64, v),
            (true, true) => self.b.ins().fdemote(types::F32, v),
            (false, false) => match rf.bytes().cmp(&rt.bytes()) {
                std::cmp::Ordering::Equal => v,
                std::cmp::Ordering::Greater => self.b.ins().ireduce(rt, v),
                std::cmp::Ordering::Less if from_signed => self.b.ins().sextend(rt, v),
                std::cmp::Ordering::Less => self.b.ins().uextend(rt, v),
            },
            (false, true) => {
                // There is no conversion from less than 32 bits.
                let wide = if rf.bytes() < 4 { types::I32 } else { rf };
                let v = match () {
                    _ if wide == rf => v,
                    _ if from_signed => self.b.ins().sextend(wide, v),
                    _ => self.b.ins().uextend(wide, v),
                };
                if from_signed {
                    self.b.ins().fcvt_from_sint(rt, v)
                } else {
                    self.b.ins().fcvt_from_uint(rt, v)
                }
            }
            (true, false) => {
                // Out of range is undefined in C, and the program's own casts have tested for
                // it: whatever this gives, it does not trap. Narrower than `int` goes by it.
                let wide = if rt.bytes() < 4 { types::I32 } else { rt };
                let v = if to_signed || rt.bytes() < 4 {
                    self.b.ins().fcvt_to_sint_sat(wide, v)
                } else {
                    self.b.ins().fcvt_to_uint_sat(wide, v)
                };
                if wide == rt {
                    v
                } else {
                    self.b.ins().ireduce(rt, v)
                }
            }
        })
    }

    fn zero(&mut self, t: Ty) -> R<Value> {
        let r = abi::register(&self.em.prog, t)?;
        Ok(match r {
            types::F32 => self.b.ins().f32const(0.0),
            types::F64 => self.b.ins().f64const(0.0),
            r => self.b.ins().iconst(r, 0),
        })
    }

    /// Whether `e` is not zero, as anything a branch tests.
    fn truth(&mut self, e: E) -> R<Value> {
        let body = self.body;
        match *body.expr(e) {
            Expr::Bin(op, a, b) if compares(op) => self.compare(op, a, b),
            Expr::Bin(Op::AndAnd | Op::OrOr, ..) => {
                let (yes, no, after) =
                    (self.b.create_block(), self.b.create_block(), self.b.create_block());
                self.branch(e, yes, no)?;
                self.b.append_block_param(after, types::I8);
                for (block, v) in [(yes, 1), (no, 0)] {
                    self.b.switch_to_block(block);
                    let v = self.b.ins().iconst(types::I8, v);
                    self.b.ins().jump(after, &[BlockArg::Value(v)]);
                }
                self.b.switch_to_block(after);
                self.live = true;
                Ok(self.b.block_params(after)[0])
            }
            Expr::IsZero(a) => {
                let v = self.truth(a)?;
                Ok(self.b.ins().icmp_imm(IntCC::Equal, v, 0))
            }
            _ => {
                let (v, t) = self.scalar_typed(e)?;
                if self.em.prog.types.is_float(t) {
                    return self.convert(v, t, Ty::BOOL);
                }
                Ok(v)
            }
        }
    }

    /// Whether `e` is not zero, as a `bool`.
    fn test(&mut self, e: E) -> R<Value> {
        let body = self.body;
        match *body.expr(e) {
            Expr::Bin(op, ..) if compares(op) || matches!(op, Op::AndAnd | Op::OrOr) => {
                self.truth(e)
            }
            Expr::IsZero(_) => self.truth(e),
            Expr::Int(v, _) => Ok(self.b.ins().iconst(types::I8, i64::from(v != 0))),
            _ => {
                let (v, t) = self.scalar_typed(e)?;
                self.convert(v, t, Ty::BOOL)
            }
        }
    }

    fn branch(&mut self, e: E, yes: Block, no: Block) -> R<()> {
        let body = self.body;
        match *body.expr(e) {
            Expr::Bin(op @ (Op::AndAnd | Op::OrOr), a, b) => {
                let more = self.b.create_block();
                if op == Op::AndAnd {
                    self.branch(a, more, no)?;
                } else {
                    self.branch(a, yes, more)?;
                }
                self.b.switch_to_block(more);
                self.branch(b, yes, no)
            }
            Expr::IsZero(a) => self.branch(a, no, yes),
            Expr::Int(v, _) => {
                self.b.ins().jump(if v != 0 { yes } else { no }, &[]);
                Ok(())
            }
            _ => {
                let v = self.truth(e)?;
                self.b.ins().brif(v, yes, &[], no, &[]);
                Ok(())
            }
        }
    }

    fn compare(&mut self, op: Op, a: E, b: E) -> R<Value> {
        let body = self.body;
        let (ta, tb) = (self.em.prog.type_of(body, a)?, self.em.prog.type_of(body, b)?);
        let (pa, pb) = (self.em.prog.decayed(ta), self.em.prog.decayed(tb));
        let common = match pa.or(pb) {
            Some(p) => p,
            None => self.em.prog.types.common(ta, tb),
        };
        let x = self.scalar_as(a, common)?;
        if !self.em.prog.types.is_float(common) {
            let signed = self.em.prog.types.is_signed(common);
            let cc = match (op, signed) {
                (Op::Eq, _) => IntCC::Equal,
                (Op::Ne, _) => IntCC::NotEqual,
                (Op::Lt, true) => IntCC::SignedLessThan,
                (Op::Le, true) => IntCC::SignedLessThanOrEqual,
                (Op::Gt, true) => IntCC::SignedGreaterThan,
                (Op::Ge, true) => IntCC::SignedGreaterThanOrEqual,
                (Op::Lt, false) => IntCC::UnsignedLessThan,
                (Op::Le, false) => IntCC::UnsignedLessThanOrEqual,
                (Op::Gt, false) => IntCC::UnsignedGreaterThan,
                _ => IntCC::UnsignedGreaterThanOrEqual,
            };
            let y = self.scalar_as(b, common)?;
            return Ok(self.b.ins().icmp(cc, x, y));
        }
        let cc = match op {
            Op::Eq => FloatCC::Equal,
            Op::Ne => FloatCC::NotEqual,
            Op::Lt => FloatCC::LessThan,
            Op::Le => FloatCC::LessThanOrEqual,
            Op::Gt => FloatCC::GreaterThan,
            _ => FloatCC::GreaterThanOrEqual,
        };
        let y = self.scalar_as(b, common)?;
        Ok(self.b.ins().fcmp(cc, x, y))
    }

    /// `x op y`, both `t`; a shift's `y` is of any width.
    fn arithmetic(&mut self, op: Op, x: Value, y: Value, t: Ty) -> R<Value> {
        let types = &self.em.prog.types;
        let signed = types.is_signed(t);
        let float = types.is_float(t);
        let i = self.b.ins();
        Ok(match (op, float) {
            (Op::Add, true) => i.fadd(x, y),
            (Op::Sub, true) => i.fsub(x, y),
            (Op::Mul, true) => i.fmul(x, y),
            (Op::Div, true) => i.fdiv(x, y),
            (_, true) => return Err(Refused::new("an operator on a float")),
            (Op::Add, _) => i.iadd(x, y),
            (Op::Sub, _) => i.isub(x, y),
            (Op::Mul, _) => i.imul(x, y),
            (Op::Div, _) if signed => i.sdiv(x, y),
            (Op::Div, _) => i.udiv(x, y),
            (Op::Rem, _) if signed => i.srem(x, y),
            (Op::Rem, _) => i.urem(x, y),
            (Op::Shl, _) => i.ishl(x, y),
            (Op::Shr, _) if signed => i.sshr(x, y),
            (Op::Shr, _) => i.ushr(x, y),
            (Op::And, _) => i.band(x, y),
            (Op::Or, _) => i.bor(x, y),
            (Op::Xor, _) => i.bxor(x, y),
            _ => return Err(Refused::new("a comparison as arithmetic")),
        })
    }

    /// `p + i` or `p - i`, `i` counting what `p` points at.
    fn step_pointer(&mut self, p: Value, t: Ty, i: E, back: bool) -> R<Value> {
        let of = self.em.prog.pointed(t)?;
        let size = if of == Ty::VOID { 1 } else { self.em.prog.size_align(of)?.0 };
        if let Ok(n) = data::integer(&mut self.em.prog, self.body, i) {
            let by = (n as i64).wrapping_mul(size as i64);
            let by = if back { by.wrapping_neg() } else { by };
            return Ok(if by == 0 { p } else { self.b.ins().iadd_imm(p, by) });
        }
        let (v, from) = self.scalar_typed(i)?;
        let v = self.convert(v, from, Ty::I64)?;
        let v = if size == 1 { v } else { self.b.ins().imul_imm(v, size as i64) };
        Ok(if back { self.b.ins().isub(p, v) } else { self.b.ins().iadd(p, v) })
    }

    fn binary(&mut self, op: Op, a: E, b: E, t: Ty) -> R<Value> {
        let body = self.body;
        let (ta, tb) = (self.em.prog.type_of(body, a)?, self.em.prog.type_of(body, b)?);
        match (self.em.prog.decayed(ta), self.em.prog.decayed(tb)) {
            (Some(p), Some(_)) if op == Op::Sub => {
                let of = self.em.prog.pointed(p)?;
                let size = self.em.prog.size_align(of)?.0.max(1);
                let (x, y) = (self.scalar(a)?, self.scalar(b)?);
                let d = self.b.ins().isub(x, y);
                Ok(if size == 1 { d } else { self.b.ins().sdiv_imm(d, size as i64) })
            }
            (Some(p), None) if matches!(op, Op::Add | Op::Sub) => {
                let v = self.scalar(a)?;
                self.step_pointer(v, p, b, op == Op::Sub)
            }
            (None, Some(p)) if op == Op::Add => {
                let v = self.scalar(b)?;
                self.step_pointer(v, p, a, false)
            }
            (None, None) => {
                let x = self.scalar_as(a, t)?;
                let y = if matches!(op, Op::Shl | Op::Shr) {
                    self.scalar(b)?
                } else {
                    self.scalar_as(b, t)?
                };
                self.arithmetic(op, x, y, t)
            }
            _ => Err(Refused::new("arithmetic on two pointers")),
        }
    }

    /// The place an expression names.
    fn place(&mut self, e: E) -> R<(Place, Ty)> {
        let body = self.body;
        Ok(match *body.expr(e) {
            Expr::Local(l) => {
                let place = self.locals[l as usize]
                    .ok_or_else(|| Refused::new("a local used where it is not declared"))?;
                (place, body.locals[l as usize].ty)
            }
            Expr::Name(n) => match self.em.prog.entity(n)? {
                Entity::Global(g) => (Place::In(self.global(n)?), g.ty),
                Entity::Func(_) => return Err(Refused::new("a function as a place")),
            },
            Expr::Text(s) => {
                let id = self.em.text(s)?;
                let g = self.data_ref(id);
                let p = self.b.ins().symbol_value(types::I64, g);
                (Place::In(Mem::ptr(p)), self.em.prog.type_of(body, e)?)
            }
            Expr::Field(b, f) => {
                let (v, t) = self.value(b)?;
                let V::In(m) = v else { return Err(Refused::new("a field of a number")) };
                self.field(m, t, f)?
            }
            Expr::Arrow(b, f) => {
                let (p, t) = self.scalar_typed(b)?;
                let t = self.em.prog.pointed(t)?;
                self.field(Mem::ptr(p), t, f)?
            }
            Expr::Index(b, i) => {
                let (v, t) = self.value(b)?;
                let of = self.em.prog.pointed(t)?;
                let size = self.em.prog.size_align(of)?.0;
                let known = data::integer(&mut self.em.prog, body, i).ok();
                let known = known.and_then(|i| i.checked_mul(size)).filter(|n| *n < 1 << 30);
                let m = match v {
                    V::In(m) => m,
                    V::One(p) => Mem::ptr(p),
                    V::None => return Err(Refused::new("an index of nothing")),
                };
                if let Some(at) = known {
                    return Ok((Place::In(m.plus(at)?), of));
                }
                let p = self.addr(m);
                let pt = self.em.prog.types.ptr(of);
                (Place::In(Mem::ptr(self.step_pointer(p, pt, i, false)?)), of)
            }
            Expr::Deref(b) => {
                let (p, t) = self.scalar_typed(b)?;
                (Place::In(Mem::ptr(p)), self.em.prog.pointed(t)?)
            }
            _ => match self.value(e)? {
                (V::In(m), t) => (Place::In(m), t),
                _ => return Err(Refused::new("a value as a place")),
            },
        })
    }

    /// The field `f` of the `t` at `m`.
    fn field(&mut self, m: Mem, t: Ty, f: Sym) -> R<(Place, Ty)> {
        let (at, ty, bits) = self.em.prog.field_bits(t, f)?;
        let m = m.plus(at)?;
        Ok((if bits.count == 0 { Place::In(m) } else { self.bits(m, ty, bits)? }, ty))
    }

    fn bits(&mut self, m: Mem, t: Ty, bits: Bits) -> R<Place> {
        let r = abi::register(&self.em.prog, t)?;
        Ok(Place::Bits(m, bits, r, self.em.prog.types.is_signed(t)))
    }

    fn global(&mut self, n: Sym) -> R<Mem> {
        let Entity::Global(g) = self.em.prog.entity(n)? else {
            return Err(Refused::new("a function as a global"));
        };
        let (owner, ty) = (g.owner, g.ty);
        if owner != Owner::Program {
            let made = owner == Owner::Macro;
            let place = self.em.prog.foreign_place(n, made);
            let f = self.em.func(place)?;
            let r = self.func_ref(&f);
            if !made {
                let i = self.b.ins().call(r, &[]);
                return Ok(Mem::ptr(self.b.inst_results(i)[0]));
            }
            let m = self.room_for(ty)?;
            let to = self.addr(m);
            self.b.ins().call(r, &[to]);
            return Ok(m);
        }
        let missing = || Refused::new("a thread's static it did not see at the top");
        if g.thread_local {
            if g.external {
                if &**self.em.prog.names.name(n) != "dz_trace_top" {
                    return Err(Refused::new("a thread's static of the runtime's"));
                }
                return Ok(Mem::ptr(self.trace.ok_or_else(missing)?));
            }
            let at = self.em.thread_local(n, &g)?;
            return Mem::ptr(self.thread.ok_or_else(missing)?).plus(at);
        }
        let id = self.em.global(n)?;
        let r = self.data_ref(id);
        Ok(Mem::ptr(self.b.ins().symbol_value(types::I64, r)))
    }

    fn read(&mut self, p: Place, t: Ty) -> R<V> {
        Ok(match p {
            Place::Var(v) => V::One(self.b.use_var(v)),
            Place::In(m) if self.is_aggregate(t) => V::In(m),
            Place::In(m) if matches!(self.em.prog.types.kind(t), Kind::Fn(_)) => {
                V::One(self.addr(m))
            }
            Place::In(m) => {
                let r = abi::register(&self.em.prog, t)?;
                V::One(self.load(r, m))
            }
            Place::Bits(m, bits, r, signed) => {
                let v = self.load(r, m);
                let above = r.bits() as i64 - i64::from(bits.from) - i64::from(bits.count);
                let v = self.b.ins().ishl_imm(v, above);
                let down = r.bits() as i64 - i64::from(bits.count);
                V::One(match signed {
                    true => self.b.ins().sshr_imm(v, down),
                    false => self.b.ins().ushr_imm(v, down),
                })
            }
        })
    }

    fn write(&mut self, p: Place, v: Value) {
        match p {
            Place::Var(var) => self.set_var(var, v),
            Place::In(m) => self.store(m, v),
            Place::Bits(m, bits, r, _) => {
                let mask = u64::MAX >> (64 - bits.count) << bits.from;
                let was = self.load(r, m);
                let kept = self.b.ins().iconst(r, narrow(!mask, r));
                let kept = self.b.ins().band(was, kept);
                let v = self.b.ins().ishl_imm(v, i64::from(bits.from));
                let ours = self.b.ins().iconst(r, narrow(mask, r));
                let v = self.b.ins().band(v, ours);
                let v = self.b.ins().bor(kept, v);
                self.store(m, v);
            }
        }
    }

    /// What `e` is, and its type; a struct is where it already is, not a copy.
    fn value(&mut self, e: E) -> R<(V, Ty)> {
        let body = self.body;
        Ok(match *body.expr(e) {
            Expr::Int(v, t) => {
                let r = abi::register(&self.em.prog, t)?;
                (V::One(self.b.ins().iconst(r, narrow(v, r))), t)
            }
            Expr::F32(v) => (V::One(self.b.ins().f32const(v)), Ty::F32),
            Expr::F64(v) => (V::One(self.b.ins().f64const(v)), Ty::F64),
            Expr::Name(n) => {
                if let Entity::Func(f) = self.em.prog.entity(n)? {
                    let ty = self.em.prog.types.of(Kind::Fn(f.ty.clone()));
                    let ty = self.em.prog.types.ptr(ty);
                    if f.foreign {
                        let id = self.em.foreign(n)?;
                        let g = self.data_ref(id);
                        let p = self.b.ins().symbol_value(types::I64, g);
                        return Ok((V::One(self.load(types::I64, Mem::ptr(p))), ty));
                    }
                    let known = self.em.func(n)?;
                    let r = self.func_near(&known, is_near(f.body.is_some()));
                    return Ok((V::One(self.b.ins().func_addr(types::I64, r)), ty));
                }
                let (p, t) = self.place(e)?;
                (self.read(p, t)?, t)
            }
            Expr::Local(_)
            | Expr::Text(_)
            | Expr::Field(..)
            | Expr::Arrow(..)
            | Expr::Index(..) => {
                let (p, t) = self.place(e)?;
                (self.read(p, t)?, t)
            }
            Expr::Deref(b) => {
                let (p, t) = self.scalar_typed(b)?;
                // `*f` of a function is the function.
                let of = self.em.prog.pointed(t)?;
                if matches!(self.em.prog.types.kind(of), Kind::Fn(_)) {
                    return Ok((V::One(p), t));
                }
                (self.read(Place::In(Mem::ptr(p)), of)?, of)
            }
            Expr::Addr(b) => {
                if let Expr::Name(n) = *body.expr(b) {
                    if let Entity::Func(_) = self.em.prog.entity(n)? {
                        return self.value(b);
                    }
                }
                let (p, t) = self.place(b)?;
                let Place::In(m) = p else {
                    return Err(Refused::new("the address of a value in a register"));
                };
                let t = self.em.prog.types.ptr(t);
                (V::One(self.addr(m)), t)
            }
            Expr::Neg(b) => {
                let t = self.em.prog.type_of(body, e)?;
                let v = self.scalar_as(b, t)?;
                let float = self.em.prog.types.is_float(t);
                (V::One(if float { self.b.ins().fneg(v) } else { self.b.ins().ineg(v) }), t)
            }
            Expr::Not(b) => {
                let t = self.em.prog.type_of(body, e)?;
                let v = self.scalar_as(b, t)?;
                (V::One(self.b.ins().bnot(v)), t)
            }
            Expr::IsZero(_) => {
                let v = self.truth(e)?;
                (V::One(self.b.ins().uextend(types::I32, v)), Ty::I32)
            }
            Expr::Bin(op, ..) if compares(op) || matches!(op, Op::AndAnd | Op::OrOr) => {
                let v = self.truth(e)?;
                (V::One(self.b.ins().uextend(types::I32, v)), Ty::I32)
            }
            Expr::Bin(op, a, b) => {
                let t = self.em.prog.type_of(body, e)?;
                (V::One(self.binary(op, a, b, t)?), t)
            }
            Expr::Assign(to, from) => {
                let t = self.em.prog.type_of(body, to)?;
                if self.is_aggregate(t) {
                    let size = self.em.prog.size_align(t)?.0;
                    let from = self.aggregate(from)?;
                    let (Place::In(m), _) = self.place(to)? else {
                        return Err(Refused::new("a struct in a register"));
                    };
                    self.copy(m, from, size)?;
                    return Ok((V::In(m), t));
                }
                let v = self.scalar_as(from, t)?;
                let (p, _) = self.place(to)?;
                self.write(p, v);
                (V::One(v), t)
            }
            Expr::AssignOp(op, to, by) => {
                let (p, t) = self.place(to)?;
                let V::One(was) = self.read(p, t)? else {
                    return Err(Refused::new("arithmetic on a struct"));
                };
                let v = if self.em.prog.decayed(t).is_some() {
                    self.step_pointer(was, t, by, op == Op::Sub)?
                } else {
                    let tb = self.em.prog.type_of(body, by)?;
                    let shift = matches!(op, Op::Shl | Op::Shr);
                    let common = if shift {
                        self.em.prog.types.promoted(t)
                    } else {
                        self.em.prog.types.common(t, tb)
                    };
                    let x = self.convert(was, t, common)?;
                    let y = if shift { self.scalar(by)? } else { self.scalar_as(by, common)? };
                    let v = self.arithmetic(op, x, y, common)?;
                    self.convert(v, common, t)?
                };
                self.write(p, v);
                (V::One(v), t)
            }
            Expr::Step { of, by, after } => {
                let (p, t) = self.place(of)?;
                let V::One(was) = self.read(p, t)? else {
                    return Err(Refused::new("arithmetic on a struct"));
                };
                if self.em.prog.types.is_float(t) || t == Ty::BOOL {
                    return Err(Refused::new("`++` of something other than an integer"));
                }
                let size = match self.em.prog.types.pointee(t) {
                    Some(of) => self.em.prog.size_align(of)?.0 as i64,
                    None => 1,
                };
                let v = self.b.ins().iadd_imm(was, by * size);
                self.write(p, v);
                (V::One(if after { was } else { v }), t)
            }
            Expr::Cast(t, b) => {
                if t == Ty::VOID {
                    self.value(b)?;
                    return Ok((V::None, t));
                }
                if self.is_aggregate(t) {
                    return Err(Refused::new("a cast to a struct"));
                }
                (V::One(self.scalar_as(b, t)?), t)
            }
            Expr::Call(f, ref args) => self.call(f, args, None)?,
            Expr::Compound(t, ref init) => {
                let mark = self.held.len();
                let m = self.room_for(t)?;
                self.keep(mark);
                self.initialise(m, t, init)?;
                (self.read(Place::In(m), t)?, t)
            }
            Expr::Cond(c, a, b) => {
                let t = self.em.prog.type_of(body, e)?;
                let (yes, no, after) =
                    (self.b.create_block(), self.b.create_block(), self.b.create_block());
                self.branch(c, yes, no)?;
                let mut into = None;
                if self.is_aggregate(t) {
                    into = Some(self.room_for(t)?);
                } else if t != Ty::VOID {
                    let r = abi::register(&self.em.prog, t)?;
                    self.b.append_block_param(after, r);
                }
                for (block, arm) in [(yes, a), (no, b)] {
                    self.b.switch_to_block(block);
                    if let Some(into) = into {
                        let from = self.aggregate(arm)?;
                        let size = self.em.prog.types.size(t);
                        self.copy(into, from, size)?;
                        self.b.ins().jump(after, &[]);
                    } else if t == Ty::VOID {
                        self.value(arm)?;
                        self.b.ins().jump(after, &[]);
                    } else {
                        let v = self.scalar_as(arm, t)?;
                        self.b.ins().jump(after, &[BlockArg::Value(v)]);
                    }
                }
                self.b.switch_to_block(after);
                self.live = true;
                let v = match into {
                    Some(m) => V::In(m),
                    None if t == Ty::VOID => V::None,
                    None => V::One(self.b.block_params(after)[0]),
                };
                (v, t)
            }
            Expr::Comma(a, b) => {
                self.value(a)?;
                self.value(b)?
            }
        })
    }

    /// Writes an initialiser over the `t` at `m`.
    fn initialise(&mut self, m: Mem, t: Ty, init: &Init) -> R<()> {
        let body = self.body;
        if let (Init::One(e), true) = (init, self.is_aggregate(t)) {
            if !matches!(body.expr(*e), Expr::Text(_)) {
                return self.struct_into(m, t, *e);
            }
        }
        let mut leaves: Vec<Leaf> = Vec::new();
        let whole = data::plan(&mut self.em.prog, body, t, 0, init, &mut leaves)?;
        if !whole {
            let size = self.em.prog.size_align(t)?.0;
            self.fill(m, 0, size)?;
        }
        for Leaf { at, ty: t, e, bits } in leaves {
            let to = m.plus(at)?;
            if bits.count > 0 {
                let v = self.scalar_as(e, t)?;
                let place = self.bits(to, t, bits)?;
                self.write(place, v);
                continue;
            }
            if !self.is_aggregate(t) {
                let zero = matches!(body.expr(e), Expr::Int(0, _));
                if zero && !whole {
                    continue;
                }
                let v = self.scalar_as(e, t)?;
                self.store(to, v);
            } else if let Expr::Text(s) = *body.expr(e) {
                let bytes = self.em.prog.names.texts[s as usize].clone();
                let size = self.em.prog.size_align(t)?.0;
                for i in 0..size {
                    let b = bytes.get(i as usize).copied().unwrap_or(0);
                    let v = self.b.ins().iconst(types::I8, i64::from(b));
                    self.store(to.plus(i)?, v);
                }
            } else {
                self.struct_into(to, t, e)?;
            }
        }
        Ok(())
    }

    /// Puts the struct `e` is at `m`, which nothing `e` reads is in: a call builds it there.
    fn struct_into(&mut self, m: Mem, t: Ty, e: E) -> R<()> {
        if let Expr::Call(f, args) = self.body.expr(e) {
            self.call(*f, args, Some(m))?;
            return Ok(());
        }
        if let Expr::Compound(of, init) = self.body.expr(e) {
            if *of == t {
                return self.initialise(m, t, init);
            }
        }
        let from = self.aggregate(e)?;
        let size = self.em.prog.size_align(t)?.0;
        self.copy(m, from, size)
    }

    // --- statements

    fn stmts(&mut self, stmts: &[Stmt]) -> R<()> {
        self.blocks.push(Vec::new());
        let scope = self.em.notes.as_ref().map_or(0, |n| n.scope());
        for s in stmts {
            if let Stmt::At(line) = s {
                self.at(*line);
                continue;
            }
            // What nothing reaches is left out, unless a jump comes to a place inside it.
            if !self.live && !has_label(s) {
                // One a jump goes past is still there, with nothing in it yet.
                if let Stmt::Decl(l, _) = s {
                    self.locals[*l as usize] = Some(self.new_local(*l)?);
                }
                continue;
            }
            self.stmt(s)?;
            self.free.append(&mut self.held);
        }
        let done = self.blocks.pop().unwrap_or_default();
        self.free.extend(done);
        self.back_to(scope);
        Ok(())
    }

    /// Out of the scopes begun since `scope` was the one open.
    fn back_to(&mut self, scope: u32) {
        if let Some(notes) = &mut self.em.notes {
            notes.back_to(scope);
        }
        self.at(self.line);
    }

    fn label(&mut self, l: Sym) -> Block {
        if let Some(b) = self.labels.get(&l) {
            return *b;
        }
        let b = self.b.create_block();
        self.labels.insert(l, b);
        b
    }

    /// Goes to `to`, and leaves what follows unreached.
    fn leave(&mut self, to: Block) {
        self.b.ins().jump(to, &[]);
        self.live = false;
        let dead = self.b.create_block();
        self.b.switch_to_block(dead);
    }

    /// The next code is `at`'s, which what came before falls into.
    fn arrive(&mut self, at: Block) {
        // Where nothing fell, the block here is one nothing reaches, which still has to end.
        self.b.ins().jump(at, &[]);
        self.b.switch_to_block(at);
        self.live = true;
    }

    fn stmt(&mut self, s: &Stmt) -> R<()> {
        match s {
            Stmt::Decl(l, init) => {
                let place = self.new_local(*l)?;
                self.locals[*l as usize] = Some(place);
                let t = self.body.locals[*l as usize].ty;
                match (init, place) {
                    (None, _) => {}
                    (Some(Init::One(e)), Place::Var(var)) => {
                        let v = self.scalar_as(*e, t)?;
                        self.b.def_var(var, v);
                    }
                    (Some(i), Place::In(m)) => self.initialise(m, t, i)?,
                    (_, Place::Bits(..)) => return Err(Refused::new("a local of some bits")),
                    (Some(Init::List(items)), Place::Var(var)) => match &items[..] {
                        [(_, Init::One(e))] => {
                            let v = self.scalar_as(*e, t)?;
                            self.b.def_var(var, v);
                        }
                        _ => return Err(Refused::new("a list for one value")),
                    },
                }
                self.show(*l, false, init.is_some())?;
            }
            Stmt::Expr(e) => {
                self.value(*e)?;
            }
            Stmt::If(c, then, els) => {
                let (yes, after) = (self.b.create_block(), self.b.create_block());
                let no = if els.is_empty() { after } else { self.b.create_block() };
                self.branch(*c, yes, no)?;
                self.b.switch_to_block(yes);
                self.live = true;
                self.stmts(then)?;
                let mut reached = self.live || els.is_empty();
                self.b.ins().jump(after, &[]);
                if !els.is_empty() {
                    self.b.switch_to_block(no);
                    self.live = true;
                    self.stmts(els)?;
                    reached |= self.live;
                    self.b.ins().jump(after, &[]);
                }
                self.b.switch_to_block(after);
                self.live = reached;
            }
            Stmt::Loop { cond, step, body } => {
                let (top, inside, after) =
                    (self.b.create_block(), self.b.create_block(), self.b.create_block());
                let next = if step.is_some() { self.b.create_block() } else { top };
                self.arrive(top);
                match cond {
                    Some(c) => self.branch(*c, inside, after)?,
                    None => {
                        self.b.ins().jump(inside, &[]);
                    }
                }
                self.b.switch_to_block(inside);
                self.live = true;
                self.breaks.push(after);
                self.continues.push(next);
                let line = self.line;
                self.stmts(body)?;
                self.breaks.pop();
                self.continues.pop();
                self.b.ins().jump(next, &[]);
                if let Some(s) = step {
                    self.b.switch_to_block(next);
                    self.live = true;
                    let after = std::mem::replace(&mut self.line, line);
                    self.at(self.line);
                    self.value(*s)?;
                    self.b.ins().jump(top, &[]);
                    self.at(after);
                }
                self.b.switch_to_block(after);
                self.live = true;
            }
            Stmt::DoWhile(body, c) => {
                let (top, test, after) =
                    (self.b.create_block(), self.b.create_block(), self.b.create_block());
                self.arrive(top);
                self.breaks.push(after);
                self.continues.push(test);
                self.stmts(body)?;
                self.breaks.pop();
                self.continues.pop();
                self.arrive(test);
                self.branch(*c, top, after)?;
                self.b.switch_to_block(after);
                self.live = true;
            }
            Stmt::Break => {
                let to = *self.breaks.last().ok_or_else(|| Refused::new("a `break`"))?;
                self.leave(to);
            }
            Stmt::Continue => {
                let to = *self.continues.last().ok_or_else(|| Refused::new("a `continue`"))?;
                self.leave(to);
            }
            Stmt::Goto(l) => {
                let to = self.label(*l);
                self.leave(to);
            }
            Stmt::Label(l) => {
                let at = self.label(*l);
                self.arrive(at);
            }
            Stmt::Return(v) => self.ret(*v)?,
            Stmt::Block(b) => self.stmts(b)?,
            Stmt::Switch(e, body) => self.switch(*e, body)?,
            Stmt::At(line) => self.at(*line),
            Stmt::Case(_) | Stmt::Default => {
                return Err(Refused::new("a `case` not directly in its `switch`"));
            }
        }
        Ok(())
    }

    fn ret(&mut self, v: Option<E>) -> R<()> {
        let abi = self.abi.clone();
        match (&abi.ret, v) {
            (Pass::Nothing, None) => {
                self.b.ins().return_(&[]);
            }
            (Pass::Nothing, Some(e)) => {
                self.value(e)?;
                self.b.ins().return_(&[]);
            }
            (Pass::Value(_), Some(e)) => {
                let v = self.scalar_as(e, self.ret)?;
                self.b.ins().return_(&[v]);
            }
            (Pass::Parts(parts), Some(e)) => {
                let m = self.aggregate(e)?;
                let size = self.em.prog.types.size(self.ret);
                let all: R<Vec<Value>> =
                    parts.iter().map(|p| self.load_part(m, size, *p)).collect();
                self.b.ins().return_(&all?);
            }
            (Pass::Pointer, Some(e)) => {
                let out = self.out.ok_or_else(|| Refused::new("a result with no place"))?;
                self.struct_into(Mem::ptr(out), self.ret, e)?;
                let back = [out];
                self.b.ins().return_(if abi.handed_back { &back } else { &[] });
            }
            (Pass::Stack(_), Some(_)) => return Err(Refused::new("a result on the stack")),
            (_, None) => return Err(Refused::new("a `return` of nothing")),
        }
        self.live = false;
        let dead = self.b.create_block();
        self.b.switch_to_block(dead);
        Ok(())
    }

    fn switch(&mut self, e: E, body: &[Stmt]) -> R<()> {
        let t = self.em.prog.type_of(self.body, e)?;
        let t = self.em.prog.types.promoted(t);
        let v = self.scalar_as(e, t)?;
        let r = abi::register(&self.em.prog, t)?;
        let after = self.b.create_block();
        let mut table = Switch::new();
        let mut default = None;
        let mut starts: Vec<Option<Block>> = vec![None; body.len()];
        for (i, s) in body.iter().enumerate() {
            match s {
                Stmt::Case(c) => {
                    let block = self.b.create_block();
                    starts[i] = Some(block);
                    let c = data::integer(&mut self.em.prog, self.body, *c)?;
                    let c = if r == types::I64 { c } else { c & 0xffff_ffff };
                    if table.entries().contains_key(&u128::from(c)) {
                        return Err(Refused::new("a `case` twice"));
                    }
                    table.set_entry(u128::from(c), block);
                }
                Stmt::Default => {
                    let block = self.b.create_block();
                    starts[i] = Some(block);
                    default = Some(block);
                }
                _ => {}
            }
        }
        table.emit(&mut self.b, v, default.unwrap_or(after));
        let dead = self.b.create_block();
        self.b.switch_to_block(dead);
        self.live = false;
        self.breaks.push(after);
        self.blocks.push(Vec::new());
        let scope = self.em.notes.as_ref().map_or(0, |n| n.scope());
        for (s, start) in body.iter().zip(starts) {
            if let Stmt::At(line) = s {
                self.at(*line);
            } else if let Some(block) = start {
                self.arrive(block);
            } else if self.live || has_label(s) {
                self.stmt(s)?;
                self.free.append(&mut self.held);
            }
        }
        let done = self.blocks.pop().unwrap_or_default();
        self.free.extend(done);
        self.back_to(scope);
        self.breaks.pop();
        self.arrive(after);
        Ok(())
    }
}

/// Whether a `goto` may come to a place inside `s`.
fn has_label(s: &Stmt) -> bool {
    let any = |b: &[Stmt]| b.iter().any(has_label);
    match s {
        Stmt::Label(_) => true,
        Stmt::If(_, a, b) => any(a) || any(b),
        Stmt::Loop { body, .. }
        | Stmt::DoWhile(body, _)
        | Stmt::Block(body)
        | Stmt::Switch(_, body) => any(body),
        _ => false,
    }
}

fn compares(op: Op) -> bool {
    matches!(op, Op::Eq | Op::Ne | Op::Lt | Op::Le | Op::Gt | Op::Ge)
}

/// A constant's bits as an `iconst` of `r` takes them: nothing above its own width.
fn narrow(v: u64, r: ir::Type) -> i64 {
    match r.bits() {
        64 => v as i64,
        n => (v & ((1 << n) - 1)) as i64,
    }
}
