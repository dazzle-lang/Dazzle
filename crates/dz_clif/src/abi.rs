//! How a value crosses a call. Cranelift knows which registers a calling convention gives
//! integers and floats, and leaves a struct by value to whoever uses it, which is here. The
//! runtime and C's functions are compiled by a C compiler, so it is C's own convention, for
//! every call.
//!
//! Windows x64 alone so far. There, a struct of 1, 2, 4 or 8 bytes is passed as an integer of
//! that size, whatever is in it, and any other as a pointer to a copy the caller made; a result
//! is the same, its pointer an argument before the others, which is handed back too.

use cranelift_codegen::ir::{types, AbiParam, Signature, Type};
use cranelift_codegen::isa::CallConv;

use crate::program::Program;
use crate::types::{FnTy, Kind, Ty};
use crate::Refused;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pass {
    Nothing,
    /// As itself.
    Value(Type),
    /// A struct whose bytes are this integer's.
    Bytes(Type),
    /// A pointer to it.
    Pointer,
}

pub struct Abi {
    pub ret: Pass,
    pub params: Vec<Pass>,
    pub signature: Signature,
}

/// The Cranelift type a scalar is held as.
pub fn register(prog: &Program<'_>, t: Ty) -> Result<Type, Refused> {
    Ok(match prog.types.kind(t) {
        Kind::Bool => types::I8,
        Kind::Int(1, _) => types::I8,
        Kind::Int(2, _) => types::I16,
        Kind::Int(4, _) => types::I32,
        Kind::Int(..) | Kind::Ptr(_) => types::I64,
        Kind::F32 => types::F32,
        Kind::F64 => types::F64,
        Kind::Void | Kind::Array(..) | Kind::Struct(_) | Kind::Fn(_) => {
            return Err(Refused::new(format!("a value of type `{}`", prog.types.say(t))));
        }
    })
}

fn pass(prog: &mut Program<'_>, t: Ty) -> Result<Pass, Refused> {
    if t == Ty::VOID {
        return Ok(Pass::Nothing);
    }
    if !prog.types.is_aggregate(t) {
        return Ok(Pass::Value(register(prog, t)?));
    }
    Ok(match prog.size_align(t)?.0 {
        1 => Pass::Bytes(types::I8),
        2 => Pass::Bytes(types::I16),
        4 => Pass::Bytes(types::I32),
        8 => Pass::Bytes(types::I64),
        _ => Pass::Pointer,
    })
}

/// How `f` is called.
pub fn of(prog: &mut Program<'_>, f: &FnTy, conv: CallConv) -> Result<Abi, Refused> {
    let mut signature = Signature::new(conv);
    // A narrow integer is widened by whoever passes it, though the convention asks it of
    // nobody: a C compiler that reads more of the register than it should then reads zeros.
    let scalar = |prog: &Program<'_>, t: Ty, r: Type| match prog.types.kind(t) {
        Kind::Bool => AbiParam::new(r).uext(),
        Kind::Int(n, true) if *n < 4 => AbiParam::new(r).sext(),
        Kind::Int(n, false) if *n < 4 => AbiParam::new(r).uext(),
        _ => AbiParam::new(r),
    };
    let ret = pass(prog, f.ret)?;
    match ret {
        Pass::Nothing => {}
        Pass::Value(r) => signature.returns.push(scalar(prog, f.ret, r)),
        Pass::Bytes(r) => signature.returns.push(AbiParam::new(r)),
        Pass::Pointer => {
            signature.params.push(AbiParam::new(types::I64));
            signature.returns.push(AbiParam::new(types::I64));
        }
    }
    let mut params = Vec::with_capacity(f.params.len());
    for &t in &f.params {
        let p = pass(prog, t)?;
        signature.params.push(match p {
            Pass::Value(r) => scalar(prog, t, r),
            Pass::Bytes(r) => AbiParam::new(r),
            _ => AbiParam::new(types::I64),
        });
        params.push(p);
    }
    Ok(Abi { ret, params, signature })
}
