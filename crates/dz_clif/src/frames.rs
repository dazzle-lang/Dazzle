//! A trace frame is linked only where something can read it (T-1067). A debug build's function links
//! one first and unlinks it at each way out (T-0577), and only what it calls can print the trace: one
//! that calls nothing links none, and one that calls only where it fails, as an index does past the
//! end, links it there.

use cranelift_codegen::cursor::{Cursor, FuncCursor};
use cranelift_codegen::ir::immediates::Offset32;
use cranelift_codegen::ir::{
    self, types, Block, Inst, InstBuilder, InstructionData, MemFlags, Opcode, StackSlot, Value,
};

/// Where a frame has its site, the frame before it and its line (`dz_trace_frame`).
const SITE: i32 = 0;
const PREV: i32 = 8;
const LINE: i32 = 16;

/// What an instruction is to the frame.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    /// It has nothing to do with it.
    Other,
    /// The line it is at is noted.
    Line,
    /// It is linked or unlinked, or is made for that.
    Link,
}

/// Leaves the frame in `slot` out of `func` where nothing that could read it is reached. A function
/// that does anything with the frame that this does not know keeps it as it is.
pub fn lighten(func: &mut ir::Function, slot: StackSlot) {
    let Some(found) = find(func, slot) else { return };
    let Frame { parts, head, site, failing } = found;
    for (i, part) in parts {
        let block = func.layout.inst_block(i);
        let keeps = part == Part::Line && failing.iter().any(|(b, _)| Some(*b) == block);
        if !keeps {
            func.layout.remove_inst(i);
        }
    }
    if failing.is_empty() {
        func.sized_stack_slots[slot].size = 0;
    }
    for (_, call) in failing {
        let srcloc = func.srcloc(call);
        let mut c = FuncCursor::new(func).at_inst(call).with_srcloc(srcloc);
        let top = match head {
            Head::Thread(gv) => c.ins().tls_value(types::I64, gv),
            Head::Asked(f) => {
                let i = c.ins().call(f, &[]);
                c.func.dfg.first_result(i)
            }
        };
        let site = c.ins().symbol_value(types::I64, site);
        c.ins().stack_store(site, slot, SITE);
        let prev = c.ins().load(types::I64, MemFlags::new(), top, 0);
        c.ins().stack_store(prev, slot, PREV);
        let frame = c.ins().stack_addr(types::I64, slot, 0);
        c.ins().store(MemFlags::new(), frame, top, 0);
    }
}

/// How the place of the thread's top frame is come by.
#[derive(Clone, Copy)]
enum Head {
    Thread(ir::GlobalValue),
    Asked(ir::FuncRef),
}

struct Frame {
    /// The instructions the frame is made with.
    parts: Vec<(Inst, Part)>,
    head: Head,
    site: ir::GlobalValue,
    /// The blocks that call, none of which goes on, and the first call of each.
    failing: Vec<(Block, Inst)>,
}

fn find(func: &ir::Function, slot: StackSlot) -> Option<Frame> {
    let dfg = &func.dfg;
    let made_by = |v: Value| dfg.value_def(dfg.resolve_aliases(v)).inst();
    let data = |i: Inst| &dfg.insts[i];
    let frame_at = |v: Value| {
        matches!(made_by(v).map(data), Some(InstructionData::StackLoad {
            opcode: Opcode::StackAddr, stack_slot, ..
        }) if *stack_slot == slot)
    };
    let insts = || func.layout.blocks().flat_map(|b| func.layout.block_insts(b));

    // Linking it is what says where the thread's top is.
    let top = insts().find_map(|i| match data(i) {
        InstructionData::Store { args: [v, to], .. } if frame_at(*v) => Some(*to),
        _ => None,
    })?;
    let top = dfg.resolve_aliases(top);
    let asks = made_by(top)?;
    let head = match data(asks) {
        InstructionData::UnaryGlobalValue { opcode: Opcode::TlsValue, global_value } => {
            Head::Thread(*global_value)
        }
        InstructionData::Call { opcode: Opcode::Call, func_ref, .. } => Head::Asked(*func_ref),
        _ => return None,
    };

    let zero = Offset32::new(0);
    let at_top = |v: Value| dfg.resolve_aliases(v) == top;
    let before = |v: Value| {
        matches!(made_by(v).map(data), Some(InstructionData::StackLoad {
            opcode: Opcode::StackLoad, stack_slot, offset
        }) if *stack_slot == slot && *offset == Offset32::new(PREV))
    };
    let linked = |v: Value| matches!(made_by(v).map(data), Some(InstructionData::Load { arg, .. }) if at_top(*arg));
    let (mut parts, mut site, mut failing) = (Vec::new(), None, Vec::new());
    for b in func.layout.blocks() {
        let mut noted = false;
        let mut called = None;
        for i in func.layout.block_insts(b) {
            let part = match data(i) {
                _ if i == asks => Part::Link,
                InstructionData::StackStore { stack_slot, offset, arg, .. }
                    if *stack_slot == slot =>
                {
                    match i32::from(*offset) {
                        LINE => {
                            noted |= called.is_none();
                            Part::Line
                        }
                        PREV if linked(*arg) => Part::Link,
                        SITE => {
                            let Some(InstructionData::UnaryGlobalValue {
                                opcode: Opcode::SymbolValue,
                                global_value,
                            }) = made_by(*arg).map(data)
                            else {
                                return None;
                            };
                            site = Some(*global_value);
                            Part::Link
                        }
                        _ => return None,
                    }
                }
                InstructionData::StackLoad { stack_slot, offset, opcode }
                    if *stack_slot == slot =>
                {
                    match (opcode, i32::from(*offset)) {
                        (Opcode::StackLoad, PREV) | (Opcode::StackAddr, 0) => Part::Link,
                        _ => return None,
                    }
                }
                InstructionData::Load { arg, offset, .. } if at_top(*arg) && *offset == zero => {
                    Part::Link
                }
                InstructionData::Store { args: [v, to], offset, .. }
                    if at_top(*to) && *offset == zero && (frame_at(*v) || before(*v)) =>
                {
                    Part::Link
                }
                _ => Part::Other,
            };
            if part == Part::Other {
                let of_frame = |v: Value| at_top(v) || frame_at(v) || before(v) || linked(v);
                if dfg.inst_values(i).any(of_frame) {
                    return None;
                }
                if dfg.insts[i].opcode().is_call() {
                    called = called.or(Some(i));
                }
            } else {
                parts.push((i, part));
            }
        }
        if let Some(call) = called {
            // What fails says at which line before it calls, and does not come back.
            let ends = func.layout.last_inst(b).map(|i| dfg.insts[i].opcode());
            if !noted || ends != Some(Opcode::Trap) || Some(b) == func.layout.entry_block() {
                return None;
            }
            failing.push((b, call));
        }
    }
    Some(Frame { parts, head, site: site?, failing })
}
