//! `std`'s `Float`, `Integer` and `Number` on a number (spec §14.4), and the operator traits
//! on the machine's own types, T-0338: what `dz_cpp`'s shim has in `namespace num`, as a C
//! function per method and type, written the first time the program calls it.
//!
//! Overflow is found with portable arithmetic, never a compiler's builtin, which TCC and MSVC
//! do not have.

use std::fmt::Write;

use dz_hir::ty::{FloatTy, IntTy, Ty};

use crate::ir::Expr;
use crate::lower::operators::wrapped;
use crate::types::{int_name, unsigned_of};
use crate::Gen;

impl Gen<'_> {
    /// The call `recv.name(args)` on a number, or `None` when it is not one of these.
    pub fn num_call(&mut self, name: &str, recv: &Ty, mut operands: Vec<Expr>) -> Option<Expr> {
        match recv {
            Ty::Float(f) => {
                let (c, suffix) = match f {
                    FloatTy::F32 => ("float", "f"),
                    FloatTy::F64 => ("double", ""),
                };
                let libm = |base: &str| {
                    // A local of that name would hide it (T-0819).
                    debug_assert!(crate::names::is_libm(base), "{base} is not in `is_libm`");
                    format!("{base}{suffix}")
                };
                let simple = match name {
                    "sqrt" | "floor" | "ceil" | "round" | "trunc" | "sin" | "cos" | "tan"
                    | "asin" | "acos" | "atan" | "exp" | "log2" | "log10" | "sinh" | "cosh"
                    | "tanh" => Some(libm(name)),
                    "abs" => Some(libm("fabs")),
                    "ln" => Some(libm("log")),
                    "atan2" => Some(libm("atan2")),
                    "pow" => Some(libm("pow")),
                    _ => None,
                };
                if let Some(f) = simple {
                    return Some(Expr::call(f, operands));
                }
                let t = f.name();
                // `Number::uniform` (spec §14.4), as the C++ shim's `num::uniform`: the top
                // 53 bits scaled into `[x, a)`, never `a` even where rounding would reach it. A
                // span past the largest `f64` is infinite, and each end is scaled apart (T-0979).
                if name == "uniform" {
                    let body = format!(
                        "if (!(x < a)) {{ return x; }}\n    const double unit = (double)(bits >> 11) * (1.0 / 9007199254740992.0);\n    const double span = (double)a - (double)x;\n    const double wide = span <= 1.7976931348623157e308 ? (double)x + span * unit : (double)x * (1.0 - unit) + (double)a * unit;\n    const {c} r = ({c})wide;\n    return r < a ? r : x;"
                    );
                    let params = format!("{c} x, {c} a, uint64_t bits");
                    let f = self.num_helper(&format!("dz_num_uniform_{t}"), c, &params, &body);
                    return Some(Expr::call(f, operands));
                }
                let body = match name {
                    // A negative too small to change 1 rounds up to it, which is out of `[0, 1)`:
                    // 0, the same place on the circle. `rem_euclid` and `wrap` likewise (T-0867).
                    "fract" => format!(
                        "{c} r = x - floor{suffix}(x);
    return r == 1 ? 0 : r;"
                    ),
                    "lerp" => "return x + (a - x) * b;".to_owned(),
                    "sign" => format!("return ({c})((({c})0 < x) - (x < ({c})0));"),
                    "is_nan" => "return x != x;".to_owned(),
                    "is_finite" => "return x == x && x - x == x - x;".to_owned(),
                    "to_radians" => format!("return x * ({c})0.017453292519943295;"),
                    "to_degrees" => format!("return x * ({c})57.29577951308232;"),
                    "min" => "return a < x ? a : x;".to_owned(),
                    "max" => "return x < a ? a : x;".to_owned(),
                    "clamp" => "return x < a ? a : (b < x ? b : x);".to_owned(),
                    "to_f64" => "return (double)x;".to_owned(),
                    // T-0753: the frameworks' scalar helpers. An empty range, `a == b`,
                    // gives a number rather than a division by zero.
                    "inverse_lerp" => "return a == b ? 0 : (x - a) / (b - a);".to_owned(),
                    "remap" => "return c + (d - c) * (a == b ? 0 : (x - a) / (b - a));".to_owned(),
                    // Each arm in the float's own type: `x < a ? 0 : 1` is an `int`, which
                    // msvc's C4244 refuses to return as a `float` under `/WX`.
                    "smoothstep" => format!(
                        "if (a == b) {{ return x < a ? ({c})0 : ({c})1; }}
    {c} t = (x - a) / (b - a);
    t = t < 0 ? 0 : (t > 1 ? 1 : t);
    return t * t * (3 - 2 * t);"
                    ),
                    "move_towards" => {
                        format!("return fabs{suffix}(a - x) <= b ? a : x + (a > x ? b : -b);")
                    }
                    "rem_euclid" => format!(
                        "{c} r = fmod{suffix}(x, a);
    if (r >= 0) {{ return r; }}
    r += fabs{suffix}(a);
    return r == fabs{suffix}(a) ? 0 : r;"
                    ),
                    "wrap" => format!(
                        "{c} range = b - a;
    if (range == 0) {{ return a; }}
    {c} r = fmod{suffix}(x - a, range);
    if (r < 0) {{ r += range; }}
    r += a;
    return range > 0 && r >= b ? a : r;"
                    ),
                    "ping_pong" => format!(
                        "if (a == 0) {{ return 0; }}
    {c} r = fmod{suffix}(x, 2 * a);
    if (r < 0) {{ r += 2 * a; }}
    return a - fabs{suffix}(r - a);"
                    ),
                    // Godot's: the difference wrapped into `[-PI, PI)` whichever way round.
                    "angle_difference" => format!(
                        "{c} d = fmod{suffix}(a - x, ({c})6.283185307179586);
    return fmod{suffix}(2 * d, ({c})6.283185307179586) - d;"
                    ),
                    "lerp_angle" => format!(
                        "{c} d = fmod{suffix}(a - x, ({c})6.283185307179586);
    return x + (fmod{suffix}(2 * d, ({c})6.283185307179586) - d) * b;"
                    ),
                    "approx_eq" => format!("return fabs{suffix}(x - a) <= b;"),
                    _ => return None,
                };
                let ret = match name {
                    "is_nan" | "is_finite" | "approx_eq" => "bool",
                    "to_f64" => "double",
                    _ => c,
                };
                let params = match operands.len() {
                    1 => format!("{c} x"),
                    2 => format!("{c} x, {c} a"),
                    3 => format!("{c} x, {c} a, {c} b"),
                    _ => format!("{c} x, {c} a, {c} b, {c} c, {c} d"),
                };
                let f = self.num_helper(&format!("dz_num_{name}_{t}"), ret, &params, &body);
                Some(Expr::call(f, operands))
            }
            Ty::Int(i) => {
                let wraps = match name {
                    "wrapping_add" => Some("+"),
                    "wrapping_sub" => Some("-"),
                    "wrapping_mul" => Some("*"),
                    _ => None,
                };
                if let (Some(sym), [_, _]) = (wraps, &operands[..]) {
                    let b = operands.pop()?;
                    return Some(wrapped(sym, *i, operands.pop()?, b));
                }
                let c = int_name(*i);
                let u = unsigned_of(*i);
                let t = i.name();
                let signed = i.is_signed();
                let bits = match i {
                    IntTy::I8 | IntTy::U8 => 8,
                    IntTy::I16 | IntTy::U16 => 16,
                    IntTy::I32 | IntTy::U32 => 32,
                    _ => 64,
                };
                // What the arithmetic is done in: C promotes an operand narrower than `int` to
                // `int`, where `65535 * 65535` overflows (T-0388), so a narrow one is computed
                // in `uint32_t`, as `*` is, and only its low bits kept.
                let w = if bits < 32 { "uint32_t" } else { u };
                let (min, max) = int_limits(*i);
                let opt = self.c_ty(&Ty::Optional(Ty::Int(*i).into()));
                let (ret, params, body): (String, String, String) = match name {
                    "min" => (c.into(), format!("{c} x, {c} a"), "return a < x ? a : x;".into()),
                    "max" => (c.into(), format!("{c} x, {c} a"), "return x < a ? a : x;".into()),
                    "clamp" => (c.into(), format!("{c} x, {c} a, {c} b"), "return x < a ? a : (b < x ? b : x);".into()),
                    "abs" if signed => (c.into(), format!("{c} x"), format!("return x < 0 ? ({c})(({u})0 - ({u})x) : x;")),
                    "abs" => (c.into(), format!("{c} x"), "return x;".into()),
                    "sign" if signed => (c.into(), format!("{c} x"), format!("return ({c})((x > 0) - (x < 0));")),
                    "sign" => (c.into(), format!("{c} x"), format!("return ({c})(x > 0);")),
                    "pow" => (
                        c.into(),
                        format!("{c} x, uint32_t e"),
                        format!("{w} r = 1, b = ({w})({u})x;\n    while (e) {{ if (e & 1u) {{ r = ({w})(r * b); }} b = ({w})(b * b); e >>= 1; }}\n    return ({c})({u})r;"),
                    ),
                    "wrapping_neg" => (c.into(), format!("{c} x"), format!("return ({c})({u})(({w})0 - ({w})x);")),
                    "checked_add" | "checked_sub" | "checked_mul" | "saturating_add" | "saturating_sub" => {
                        let op = &name[name.find('_').unwrap() + 1..];
                        let check = overflow_check(op, c, u, signed, &min, &max);
                        let result = match op {
                            "add" => format!("({c})({u})(({w})x + ({w})a)"),
                            "sub" => format!("({c})({u})(({w})x - ({w})a)"),
                            _ => format!("({c})({u})(({w})x * ({w})a)"),
                        };
                        if name.starts_with("checked") {
                            (opt.clone(), format!("{c} x, {c} a"), format!("{opt} r = {{ 0 }};\n    if ({check}) {{ return r; }}\n    r.has = true;\n    r.value = {result};\n    return r;"))
                        } else {
                            let sat = if op == "add" {
                                if signed { format!("a > 0 ? {max} : {min}") } else { max.clone() }
                            } else if signed {
                                format!("a < 0 ? {max} : {min}")
                            } else {
                                "0".into()
                            };
                            (c.into(), format!("{c} x, {c} a"), format!("if ({check}) {{ return {sat}; }}\n    return {result};"))
                        }
                    }
                    "is_power_of_two" => ("bool".into(), format!("{c} x"), format!("return x > 0 && ((({u})x & (({u})x - 1)) == 0);")),
                    // On the unsigned type of the same width, so a negative value's sign bit
                    // counts; zero answered here for the counts of zeros (`dz_ctz64`).
                    "count_ones" => ("uint32_t".into(), format!("{c} x"), format!("return dz_popcount64((uint64_t)({u})x);")),
                    "trailing_zeros" => ("uint32_t".into(), format!("{c} x"), format!("{u} v = ({u})x;\n    if (v == 0) {{ return {bits}; }}\n    return dz_ctz64((uint64_t)v);")),
                    "leading_zeros" => ("uint32_t".into(), format!("{c} x"), format!("{u} v = ({u})x;\n    if (v == 0) {{ return {bits}; }}\n    return dz_clz64((uint64_t)v) - (64 - {bits});")),
                    "to_f64" => ("double".into(), format!("{c} x"), "return (double)x;".into()),
                    // As the C++ shim's `num::uniform`: the high half of `bits * span`
                    // (`dz_mulhi64`), the span through the unsigned type.
                    "uniform" => (
                        c.into(),
                        format!("{c} x, {c} a, uint64_t bits"),
                        format!(
                            "if (!(x < a)) {{ return x; }}\n    const uint64_t span = (uint64_t)({u})(({u})a - ({u})x);\n    const uint64_t pick = dz_mulhi64(bits, span);\n    return ({c})({u})(({u})x + ({u})pick);"
                        ),
                    ),
                    _ => return None,
                };
                let f = self.num_helper(&format!("dz_num_{name}_{t}"), &ret, &params, &body);
                if let Some(first) = operands.first_mut() {
                    *first = Expr::cast(c, first.clone());
                }
                Some(Expr::call(f, operands))
            }
            _ => None,
        }
    }

    fn num_helper(&mut self, name: &str, ret: &str, params: &str, body: &str) -> String {
        if self.helpers.insert(name.to_owned()) {
            let _ = writeln!(self.helper_protos, "static {ret} {name}({params});");
            let _ =
                write!(self.helper_defs, "static {ret} {name}({params}) {{\n    {body}\n}}\n\n");
        }
        name.to_owned()
    }
}

/// The C test that `x op a` overflows its type.
fn overflow_check(op: &str, c: &str, u: &str, signed: bool, min: &str, max: &str) -> String {
    match (op, signed) {
        ("add", true) => format!("(a > 0 && x > {max} - a) || (a < 0 && x < {min} - a)"),
        ("add", false) => format!("({u})(x + a) < x"),
        ("sub", true) => format!("(a < 0 && x > {max} + a) || (a > 0 && x < {min} + a)"),
        ("sub", false) => "x < a".to_owned(),
        (_, true) => format!(
            "x != 0 && a != 0 && ((x == ({c})-1 && a == {min}) || (a == ({c})-1 && x == {min}) || \
             (x > 0 ? (a > 0 ? x > {max} / a : a < {min} / x) : (a > 0 ? x < {min} / a : x != 0 && a < {max} / x)))"
        ),
        (_, false) => format!("x != 0 && a > {max} / x"),
    }
}

fn int_limits(i: IntTy) -> (String, String) {
    match i {
        IntTy::I8 => ("INT8_MIN".into(), "INT8_MAX".into()),
        IntTy::I16 => ("INT16_MIN".into(), "INT16_MAX".into()),
        IntTy::I32 => ("INT32_MIN".into(), "INT32_MAX".into()),
        IntTy::I64 => ("INT64_MIN".into(), "INT64_MAX".into()),
        IntTy::Isize => ("INTPTR_MIN".into(), "INTPTR_MAX".into()),
        IntTy::U8 => ("0".into(), "UINT8_MAX".into()),
        IntTy::U16 => ("0".into(), "UINT16_MAX".into()),
        IntTy::U32 => ("0".into(), "UINT32_MAX".into()),
        IntTy::U64 => ("0".into(), "UINT64_MAX".into()),
        IntTy::Usize => ("0".into(), "SIZE_MAX".into()),
    }
}
