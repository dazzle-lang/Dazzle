//! How a value crosses a call. Cranelift knows which registers a calling convention gives
//! integers and floats, and leaves a struct by value to whoever uses it, which is here. The
//! runtime and C's functions are compiled by a C compiler, so it is C's own convention, for
//! every call.
//!
//! - **Windows x64**: a struct of 1, 2, 4 or 8 bytes is an integer of that size, whatever is in it,
//!   and any other a pointer to a copy the caller made.
//! - **System V, x86-64**: each eight bytes of one of 16 or less are an integer or a float, by what
//!   is in them. Where they do not all fit in the registers left, or it is larger, the struct is
//!   itself among the stack's arguments.
//! - **AAPCS64**, ARM's, and Apple's: up to four floats of one type are as many registers, any other
//!   of 16 bytes or less one or two integers, and a larger one a pointer to a copy.
//!
//! A result is the same, and one that is not in registers is written where a pointer given before the
//! arguments says.

use cranelift_codegen::ir::{types, AbiParam, ArgumentPurpose, Signature, Type};
use cranelift_codegen::isa::CallConv;

use crate::program::Program;
use crate::types::{FnTy, Kind, Ty};
use crate::Refused;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Convention {
    Windows,
    SystemV,
    Arm,
    Apple,
}

impl Convention {
    /// C's on the system this is built for.
    pub const HERE: Convention = if cfg!(windows) {
        Convention::Windows
    } else if cfg!(not(target_arch = "aarch64")) {
        Convention::SystemV
    } else if cfg!(target_vendor = "apple") {
        Convention::Apple
    } else {
        Convention::Arm
    };

    pub fn cranelift(self) -> CallConv {
        match self {
            Convention::Windows => CallConv::WindowsFastcall,
            Convention::SystemV | Convention::Arm => CallConv::SystemV,
            Convention::Apple => CallConv::AppleAarch64,
        }
    }

    fn is_arm(self) -> bool {
        matches!(self, Convention::Arm | Convention::Apple)
    }
}

/// A register's worth of a struct, and where in the struct its bytes are.
pub type Part = (Type, u32);

#[derive(Clone, PartialEq, Debug)]
pub enum Pass {
    Nothing,
    /// As itself.
    Value(Type),
    /// A struct, in these.
    Parts(Vec<Part>),
    /// A pointer to it.
    Pointer,
    /// The struct itself, on the stack: this many bytes, of which the last few may be past its end.
    Stack(u32),
}

pub struct Abi {
    pub ret: Pass,
    /// Whether the pointer to where a result goes is the result.
    pub handed_back: bool,
    pub params: Vec<Pass>,
    /// Arguments nothing reads, given after all others: they use up the registers that what is on the
    /// stack is not to be in.
    pub unused: Vec<Type>,
    /// Which argument each parameter of the signature is, where they are not in the order given.
    order: Option<Vec<usize>>,
    pub signature: Signature,
}

impl Abi {
    /// The arguments `given`, in the signature's order.
    pub fn ordered<T: Copy>(&self, given: Vec<T>) -> Vec<T> {
        match &self.order {
            Some(order) => order.iter().map(|&i| given[i]).collect(),
            None => given,
        }
    }

    /// The opposite: the signature's own, `all`, in the order they are given in.
    pub fn as_given<T: Copy>(&self, all: &[T]) -> Vec<T> {
        let mut given = all.to_vec();
        for (&i, &v) in self.order.iter().flatten().zip(all) {
            given[i] = v;
        }
        given
    }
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

/// A scalar in a struct.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Scalar {
    at: u64,
    size: u64,
    float: bool,
}

fn scalars(prog: &mut Program<'_>, t: Ty, at: u64, out: &mut Vec<Scalar>) -> Result<(), Refused> {
    let (size, float) = match *prog.types.kind(t) {
        Kind::Struct(n) => {
            // A header's struct has its fields once something asks for them, and one in another
            // has not been asked for by what lays out the other.
            prog.size_align(t)?;
            for i in 0..prog.types.structs[n as usize].fields.len() {
                let f = &prog.types.structs[n as usize].fields[i];
                let (ty, from) = (f.ty, f.at);
                scalars(prog, ty, at + from, out)?;
            }
            return Ok(());
        }
        Kind::Array(of, n) => {
            let (size, _) = prog.size_align(of)?;
            for i in 0..n {
                scalars(prog, of, at + i * size, out)?;
            }
            return Ok(());
        }
        Kind::Void | Kind::Fn(_) => return Ok(()),
        Kind::F32 => (4, true),
        Kind::F64 => (8, true),
        Kind::Bool => (1, false),
        Kind::Int(n, _) => (u64::from(n), false),
        Kind::Ptr(_) => (8, false),
    };
    out.push(Scalar { at, size, float });
    Ok(())
}

/// The largest struct that is ever in registers: four `double`s on ARM.
const LARGEST: u64 = 32;

/// An integer register for `size` bytes, which are all of it where there is one of their size.
fn integer(size: u64) -> Type {
    match size {
        1 => types::I8,
        2 => types::I16,
        4 => types::I32,
        _ => types::I64,
    }
}

/// The registers a struct of `size` bytes with `all` in it is in, if it is in any.
fn parts(conv: Convention, size: u64, all: &[Scalar]) -> Option<Vec<Part>> {
    let eights = |float: &dyn Fn(u64) -> bool| -> Vec<Part> {
        let of = |i: u64| {
            let left = (size - 8 * i).min(8);
            let r = match (float(i), left) {
                (true, 4) => types::F32,
                (true, _) => types::F64,
                (false, _) => integer(left),
            };
            (r, 8 * i as u32)
        };
        (0..size.div_ceil(8)).map(of).collect()
    };
    match conv {
        Convention::Windows => matches!(size, 1 | 2 | 4 | 8).then(|| vec![(integer(size), 0)]),
        Convention::SystemV => {
            let whole = all.iter().all(|s| s.at % s.size == 0);
            // An eight with nothing in it, being the gap after a last field, is a float's by the
            // letter, and there is none: a gap is never as large as that.
            let float = |i: u64| all.iter().filter(|s| s.at / 8 == i).all(|s| s.float);
            (size <= 16 && whole).then(|| eights(&float))
        }
        Convention::Arm | Convention::Apple => {
            let first = all.first()?;
            let same = all.iter().all(|s| s.float && s.size == first.size);
            if same && size / first.size <= 4 {
                let r = if first.size == 4 { types::F32 } else { types::F64 };
                let at = |i: u64| (r, (i * first.size) as u32);
                return Some((0..size / first.size).map(at).collect());
            }
            (size <= 16).then(|| eights(&|_| false))
        }
    }
}

/// The registers left for arguments.
struct Left {
    integers: usize,
    floats: usize,
}

impl Left {
    fn new(conv: Convention) -> Left {
        match conv {
            // They are counted together there, and a struct is never more than one of them.
            Convention::Windows => Left { integers: usize::MAX, floats: usize::MAX },
            Convention::SystemV => Left { integers: 6, floats: 8 },
            Convention::Arm | Convention::Apple => Left { integers: 8, floats: 8 },
        }
    }

    /// One more. Whether it is in a register, and not on the stack.
    fn take(&mut self, r: Type) -> bool {
        let of = if r.is_float() { &mut self.floats } else { &mut self.integers };
        let some = *of > 0;
        *of = of.saturating_sub(1);
        some
    }

    /// Whether `parts` all fit, which are taken then.
    fn fit(&mut self, parts: &[Part]) -> bool {
        let floats = parts.iter().filter(|(r, _)| r.is_float()).count();
        let integers = parts.len() - floats;
        if floats > self.floats || integers > self.integers {
            return false;
        }
        self.floats -= floats;
        self.integers -= integers;
        true
    }
}

/// How a struct of `size` bytes is passed, with the registers `left`, and whether in those.
fn argument(
    conv: Convention,
    size: u64,
    all: &[Scalar],
    left: &mut Left,
) -> Result<(Pass, bool), Refused> {
    let Some(parts) = parts(conv, size, all) else {
        if conv != Convention::SystemV {
            return Ok((Pass::Pointer, left.take(types::I64)));
        }
        return on_the_stack(size);
    };
    if left.fit(&parts) {
        return Ok((Pass::Parts(parts), true));
    }
    if conv == Convention::SystemV {
        return on_the_stack(size);
    }
    // On ARM all after it that would be in the same registers is on the stack too.
    if !parts[0].0.is_float() {
        left.integers = 0;
        let parts = parts.iter().map(|(_, at)| (types::I64, *at)).collect();
        return Ok((Pass::Parts(parts), false));
    }
    left.floats = 0;
    // Its floats one after the other on Apple's; elsewhere the struct as it is, in eights.
    if conv == Convention::Apple {
        return Ok((Pass::Parts(parts), false));
    }
    let eights = (0..size.div_ceil(8)).map(|i| (types::I64, 8 * i as u32)).collect();
    Ok((Pass::Parts(eights), false))
}

fn on_the_stack(size: u64) -> Result<(Pass, bool), Refused> {
    let bytes = u32::try_from(size.next_multiple_of(8))
        .map_err(|_| Refused::new("an argument too large for the stack"))?;
    Ok((Pass::Stack(bytes), true))
}

/// The arguments on ARM: Cranelift gives out registers in order, each kind by itself, and what is on
/// the stack in order. So those `on_stack` go last, behind ones nothing reads that use up the
/// registers they are not to be in. What those are, and the order.
fn stack_last(params: &[AbiParam], on_stack: &[bool], variadic: bool) -> (Vec<Type>, Vec<usize>) {
    let of = |late: bool| (0..params.len()).filter(move |&i| on_stack[i] == late);
    let mut unused = Vec::new();
    for (float, r) in [(false, types::I64), (true, types::F64)] {
        let kind = |i: &usize| {
            let p = &params[*i];
            p.purpose == ArgumentPurpose::Normal && p.value_type.is_float() == float
        };
        // Apple's `...`, which only ever takes pointers here, is on the stack whatever is left.
        if of(true).any(|i| kind(&i)) || (variadic && !float) {
            unused.resize(unused.len() + 8 - of(false).filter(kind).count(), r);
        }
    }
    let new = params.len()..params.len() + unused.len();
    let order = of(false).chain(new).chain(of(true)).collect();
    (unused, order)
}

/// How `f` is called.
pub fn of(prog: &mut Program<'_>, f: &FnTy, conv: Convention) -> Result<Abi, Refused> {
    let mut signature = Signature::new(conv.cranelift());
    // A narrow integer is widened by whoever passes it, though the convention asks it of
    // nobody but Apple's: a C compiler that reads more of the register than it should then reads
    // zeros.
    let scalar = |prog: &Program<'_>, t: Ty, r: Type| match prog.types.kind(t) {
        Kind::Bool => AbiParam::new(r).uext(),
        Kind::Int(n, true) if *n < 4 => AbiParam::new(r).sext(),
        Kind::Int(n, false) if *n < 4 => AbiParam::new(r).uext(),
        _ => AbiParam::new(r),
    };
    let inside = |prog: &mut Program<'_>, t: Ty| -> Result<(u64, u64, Vec<Scalar>), Refused> {
        let (size, align) = prog.size_align(t)?;
        let mut all = Vec::new();
        if size <= LARGEST {
            scalars(prog, t, 0, &mut all)?;
        }
        Ok((size, align, all))
    };
    let mut left = Left::new(conv);
    let handed_back = !conv.is_arm();
    let ret = if f.ret == Ty::VOID {
        Pass::Nothing
    } else if !prog.types.is_aggregate(f.ret) {
        let r = register(prog, f.ret)?;
        signature.returns.push(scalar(prog, f.ret, r));
        Pass::Value(r)
    } else {
        let (size, _, all) = inside(prog, f.ret)?;
        match parts(conv, size, &all) {
            Some(parts) => {
                signature.returns.extend(parts.iter().map(|(r, _)| AbiParam::new(*r)));
                Pass::Parts(parts)
            }
            None if handed_back => {
                left.take(types::I64);
                signature.params.push(AbiParam::new(types::I64));
                signature.returns.push(AbiParam::new(types::I64));
                Pass::Pointer
            }
            None => {
                let out = AbiParam::special(types::I64, ArgumentPurpose::StructReturn);
                signature.params.push(out);
                Pass::Pointer
            }
        }
    };
    let mut params = Vec::with_capacity(f.params.len());
    let mut on_stack = vec![false; signature.params.len()];
    for &t in &f.params {
        if t == Ty::VOID {
            return Err(Refused::new("a `void` argument"));
        }
        if !prog.types.is_aggregate(t) {
            let r = register(prog, t)?;
            on_stack.push(!left.take(r));
            signature.params.push(scalar(prog, t, r));
            params.push(Pass::Value(r));
            continue;
        }
        let (size, align, all) = inside(prog, t)?;
        let (pass, in_registers) = argument(conv, size, &all, &mut left)?;
        // C aligns one on the stack, and has it begin at an even register on ARM.
        let aligned = match conv {
            Convention::Windows => true,
            Convention::SystemV => !matches!(pass, Pass::Stack(_)),
            Convention::Arm | Convention::Apple => pass == Pass::Pointer,
        };
        if align > 8 && !aligned {
            return Err(Refused::new("a struct aligned past 8 bytes, passed by value"));
        }
        match &pass {
            Pass::Parts(parts) => {
                signature.params.extend(parts.iter().map(|(r, _)| AbiParam::new(*r)));
            }
            Pass::Stack(n) => {
                let whole = ArgumentPurpose::StructArgument(*n);
                signature.params.push(AbiParam::special(types::I64, whole));
            }
            _ => signature.params.push(AbiParam::new(types::I64)),
        }
        on_stack.resize(signature.params.len(), !in_registers);
        params.push(pass);
    }
    let (mut unused, mut order) = (Vec::new(), None);
    let after = conv == Convention::Apple && f.variadic;
    if conv.is_arm() && (after || on_stack.contains(&true)) {
        let (more, by) = stack_last(&signature.params, &on_stack, after);
        signature.params.extend(more.iter().map(|r| AbiParam::new(*r)));
        signature.params = by.iter().map(|&i| signature.params[i]).collect();
        (unused, order) = (more, Some(by));
    }
    Ok(Abi { ret, handed_back, params, unused, order, signature })
}

#[cfg(test)]
mod tests {
    use super::*;
    use types::{F32, F64, I32, I64, I8};

    fn int(at: u64, size: u64) -> Scalar {
        Scalar { at, size, float: false }
    }

    fn float(at: u64, size: u64) -> Scalar {
        Scalar { at, size, float: true }
    }

    /// What C compilers do on each system with the structs a game passes: a colour, a point of two
    /// or three floats, a rectangle, a slice.
    #[test]
    fn a_struct_is_in_the_registers_c_has_it_in() {
        let colour: Vec<Scalar> = (0..4).map(|i| int(i, 1)).collect();
        let floats = |n: u64| -> Vec<Scalar> { (0..n).map(|i| float(4 * i, 4)).collect() };
        let slice = [int(0, 8), int(8, 8)];
        let mixed = [float(0, 8), int(8, 4)];
        let half = [float(0, 4), int(4, 4)];
        let doubles: Vec<Scalar> = (0..4).map(|i| float(8 * i, 8)).collect();
        let packed = [int(0, 1), int(1, 4)];
        use Convention::*;
        type Case<'a> = (Convention, u64, &'a [Scalar], Option<&'a [Part]>);
        let cases: &[Case<'_>] = &[
            (Windows, 4, &colour, Some(&[(I32, 0)])),
            (Windows, 8, &floats(2), Some(&[(I64, 0)])),
            (Windows, 12, &floats(3), None),
            (Windows, 16, &slice, None),
            (SystemV, 1, &[int(0, 1)], Some(&[(I8, 0)])),
            (SystemV, 4, &colour, Some(&[(I32, 0)])),
            (SystemV, 8, &floats(2), Some(&[(F64, 0)])),
            (SystemV, 12, &floats(3), Some(&[(F64, 0), (F32, 8)])),
            (SystemV, 16, &floats(4), Some(&[(F64, 0), (F64, 8)])),
            (SystemV, 16, &slice, Some(&[(I64, 0), (I64, 8)])),
            (SystemV, 16, &mixed, Some(&[(F64, 0), (I64, 8)])),
            (SystemV, 8, &half, Some(&[(I64, 0)])),
            (SystemV, 32, &doubles, None),
            (SystemV, 5, &packed, None),
            (Arm, 4, &colour, Some(&[(I32, 0)])),
            (Arm, 12, &floats(3), Some(&[(F32, 0), (F32, 4), (F32, 8)])),
            (Arm, 32, &doubles, Some(&[(F64, 0), (F64, 8), (F64, 16), (F64, 24)])),
            (Arm, 20, &floats(5), None),
            (Arm, 16, &mixed, Some(&[(I64, 0), (I64, 8)])),
            (Arm, 24, &[int(0, 8), int(8, 8), int(16, 8)], None),
        ];
        for (conv, size, all, want) in cases {
            let got = parts(*conv, *size, all);
            assert_eq!(got.as_deref(), *want, "{conv:?} {size} {all:?}");
        }
    }

    /// One that does not fit is on the stack whole, and leaves the registers to a smaller one after it
    /// with System V, and to none on ARM.
    #[test]
    fn a_struct_is_never_half_in_registers() {
        let slice = [int(0, 8), int(8, 8)];
        let mut left = Left::new(Convention::SystemV);
        (0..5).for_each(|_| _ = left.take(I64));
        let p = argument(Convention::SystemV, 16, &slice, &mut left).unwrap();
        assert_eq!(p, (Pass::Stack(16), true));
        assert_eq!(left.integers, 1);

        let mut left = Left::new(Convention::Arm);
        (0..7).for_each(|_| _ = left.take(I64));
        let p = argument(Convention::Arm, 16, &slice, &mut left).unwrap();
        assert_eq!(p, (Pass::Parts(vec![(I64, 0), (I64, 8)]), false));
        assert_eq!((left.integers, left.floats), (0, 8));

        // The third of three points of three floats.
        let point: Vec<Scalar> = (0..3).map(|i| float(4 * i, 4)).collect();
        for (conv, want) in [
            (Convention::Arm, vec![(I64, 0), (I64, 8)]),
            (Convention::Apple, vec![(F32, 0), (F32, 4), (F32, 8)]),
        ] {
            let mut left = Left::new(conv);
            (0..6).for_each(|_| _ = left.take(F32));
            let p = argument(conv, 12, &point, &mut left).unwrap();
            assert_eq!(p, (Pass::Parts(want), false));
            assert_eq!((left.integers, left.floats), (8, 0));
        }
    }

    /// What is on the stack is last, with no register left for it, and is found again.
    #[test]
    fn what_is_on_the_stack_goes_last() {
        let params = [F32, I64, I64, I32].map(AbiParam::new);
        let on_stack = [false, true, true, false];
        let (unused, order) = stack_last(&params, &on_stack, false);
        assert_eq!(unused, [I64; 7]);
        assert_eq!(order, [0, 3, 4, 5, 6, 7, 8, 9, 10, 1, 2]);
        let signature = Signature::new(Convention::Arm.cranelift());
        let (ret, params, handed_back) = (Pass::Nothing, Vec::new(), false);
        let abi = Abi { ret, handed_back, params, unused, order: Some(order), signature };
        let given: Vec<usize> = (100..111).collect();
        assert_eq!(abi.as_given(&abi.ordered(given.clone())), given);
    }
}
