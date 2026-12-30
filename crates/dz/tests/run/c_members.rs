//! The rules on a C type's members, however a member is spelled and reached (spec §15.2):
//! `tests/run/c_members` is the side of each that is accepted, and runs.

use super::*;

const LIB_H: &str = "#pragma once\n#include <stdbool.h>\n#include <stdint.h>\n\
     typedef union Any { uint32_t n; bool b; const char *t; uint8_t raw[8]; } Any;\n\
     typedef struct Fixed { const int k; int m; } Fixed;\n\
     typedef struct Bits { unsigned on : 1; int count; } Bits;\n\
     typedef struct Part { int id; union { uint64_t w; struct { bool g; int h; } st; }; } Part;\n\
     typedef enum Kind { K_NONE = 0, K_INT, K_FLAG } Kind;\n\
     typedef struct Val { Kind kind; union { int64_t whole; bool flag; uint8_t raw[8]; }; } Val;\n\
     typedef struct Wrap { Val v; Val arr[2]; Any u; } Wrap;\n\
     typedef struct Num { uint32_t tag; union { int32_t a; float b; }; } Num;\n\
     typedef struct Msg { uint32_t kind; union { struct { float r; bool full; } disc; int n; } u; \
     } Msg;\n\
     typedef union Outer { Val v; Val vs[2]; Num n; Msg m; struct { int x; Val v; } in_; uint8_t \
     raw[64]; } Outer;\n\
     #pragma pack(push, 1)\n\
     typedef struct Tight { uint8_t a; uint32_t b; uint64_t c[2]; } Tight;\n\
     typedef struct Row { uint8_t a; uint32_t xs[3]; uint16_t grid[2][3]; int (*f)(int); Val v; \
     Num n; double d; } Row;\n\
     typedef struct Anon { uint8_t a; union { uint32_t b; float f; }; } Anon;\n\
     typedef struct Bitty { uint8_t a; uint32_t b : 5; uint32_t c : 9; uint32_t d; } Bitty;\n\
     typedef struct Bitties { int n; Bitty b; } Bitties;\n\
     #pragma pack(pop)\n\
     #pragma pack(push, 2)\n\
     typedef struct Bmp { uint16_t type; uint32_t size; uint16_t r[2]; uint32_t off; } Bmp;\n\
     #pragma pack(pop)\n\
     #pragma pack(push, 4)\n\
     typedef struct Four { uint32_t a; uint64_t b; double d; } Four;\n\
     #pragma pack(pop)\n\
     typedef struct Page { int n; Four f; } Page;\n\
     Bitty bitty(void);\n\
     typedef unsigned char Byte;\n\
     typedef float Real;\n\
     typedef void (*Tick)(int);\n\
     typedef struct Hooks { Tick tick; Tick many[2]; } Hooks;\n\
     extern Tick g_tick, g_same, g_all[2], g_same_all[2];\n\
     extern Hooks g_hooks;\n";

/// The codes `dz check` gives a program over [`LIB_H`], sorted; `None` with no libclang.
fn codes(test: &str, program: &str) -> Option<Vec<String>> {
    let dir = scratch(
        &format!("dz_c_members_{test}"),
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = \
         true }\nc = { cpp = \"c\" }\n\n[cpp.libs.c]\ninclude_dirs = [\".\"]\nimport = \
         [\"lib.h\"]\nkeeps = []\nthread_safe = true\nsame_thread = [\"g_same\", \"g_same_all\"]\ntags = { \"Val.kind\" = { whole = \
         \"K_INT\", flag = \"K_FLAG\" }, \"Num.tag\" = { a = 1, b = 2 }, \"Msg.kind\" = { \
         \"u.disc\" = 1, \"u.n\" = 2 } }\n",
        program,
    );
    std::fs::write(dir.join("lib.h"), LIB_H).unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).to_string();
    let _ = std::fs::remove_dir_all(&dir);
    if said.contains("DZ0703") {
        return None;
    }
    let mut codes: Vec<String> =
        said.split("error[").skip(1).filter_map(|s| s.get(..6)).map(str::to_owned).collect();
    codes.sort();
    codes.dedup();
    assert!(!codes.is_empty() || out.status.success(), "{test}: {said}");
    Some(codes)
}

/// Each program is refused, and with its code alone.
fn refused(what: &str, cases: &[(&str, &str, &str)]) {
    for (test, code, program) in cases {
        let Some(got) = codes(&format!("{what}_{test}"), program) else { return };
        assert_eq!(got, [code.to_string()], "{what}, {test}:\n{program}");
    }
}

/// A method on a C type names its fields bare, `kind` for `self.kind` (spec §7.3), and each rule
/// on C members holds there as it does with `self.`, in a closure and in a macro's argument too.
/// None did (T-1180).
#[test]
fn a_c_member_named_bare_in_a_method_is_held_to_its_rules() {
    let method = |ty: &str, body: &str| {
        format!(
            "fn set<T>(_x: &mut T) {{}}\n\nfn run(f: view fn() -> bool) -> bool {{\n    return \
             f()\n}}\n\ntrait Go {{\n    fn go(&mut self) -> bool\n}}\n\nimpl Go for c::{ty} \
             {{\n    fn go(&mut self) -> bool {{\n        {body}\n        return false\n    \
             }}\n}}\n\non start() {{\n    let mut x = c::{ty}{{}}\n    println!(\"{{}}\", \
             x.go())\n}}\n"
        )
    };
    let cases = [
        ("union_read", "DZ0528", "Any", "if b { return true }"),
        ("union_text", "DZ0528", "Any", "let p = t\n        let _ = p"),
        ("union_print", "DZ0528", "Any", "println!(\"{}\", b)"),
        ("union_tuple", "DZ0528", "Any", "let (x, _y) = (b, n)\n        let _ = x"),
        ("union_closure", "DZ0528", "Any", "let _ = run(fn() -> bool { return b })"),
        (
            "union_closures",
            "DZ0528",
            "Any",
            "let _ = run(fn() -> bool { return run(fn() -> bool { return b }) })",
        ),
        ("union_part", "DZ0528", "Part", "if st.g { return true }"),
        ("tag_write", "DZ0528", "Val", "kind = c::Kind::K_FLAG"),
        ("tag_compound", "DZ0528", "Val", "whole += 2"),
        ("tag_element", "DZ0528", "Val", "raw[0] = 2"),
        ("tag_ref", "DZ0528", "Val", "set(&mut raw[0])"),
        ("tag_closure", "DZ0528", "Val", "let g = fn() { kind = c::Kind::K_FLAG }\n        g()"),
        ("tag_inside", "DZ0528", "Wrap", "v.kind = c::Kind::K_FLAG\n        arr[1].whole = 5"),
        ("union_inside", "DZ0528", "Wrap", "if u.b { return true }"),
        ("const_write", "DZ0711", "Fixed", "k = 9"),
        ("const_ref", "DZ0711", "Fixed", "set(&mut k)"),
        ("bit_ref", "DZ0706", "Bits", "set(&mut on)"),
        ("packed_array", "DZ0707", "Tight", "let whole = c\n        let _ = whole"),
    ];
    let programs: Vec<String> = cases.iter().map(|(_, _, ty, body)| method(ty, body)).collect();
    let cases: Vec<(&str, &str, &str)> =
        cases.iter().zip(&programs).map(|((t, code, ..), p)| (*t, *code, p.as_str())).collect();
    refused("bare", &cases);
}

/// A `switch` on a type with a tag vouches for the member it reads, never for what holds the
/// whole: in a C union without one, nothing says the bytes are such a value at all (T-1181).
#[test]
fn a_switch_vouches_for_nothing_around_its_subject() {
    let main = |body: &str| {
        format!(
            "macro on -> expr {{\n    pattern {{ ( $a: expr ) }}\n    expand {{\n        switch \
             $a {{\n            case flag(b) {{ b }}\n            default {{ false }}\n        }}\n    \
             }}\n}}\n\nmacro written -> stmt {{\n    pattern {{ () }}\n    expand {{\n        let o \
             = c::Outer{{}}\n        let mut xs = [1, 2]\n        xs[(o.v.flag as i32) as usize] = \
             3\n        println!(\"{{}}\", xs[0])\n    }}\n}}\n\non start() {{\n    let mut o = \
             c::Outer{{}}\n    o.raw[8] = 2\n    {body}\n}}\n"
        )
    };
    let cases = [
        ("member", "switch o.v {\n        case flag(b) { println!(\"{}\", b) }\n        default {}\n    }"),
        ("by_ref", "switch o.v {\n        case flag(&mut b) { b = true }\n        default {}\n    }"),
        ("other", "switch o.v {\n        case other(t) { println!(\"{}\", t) }\n        default {}\n    }"),
        ("element", "switch o.vs[1] {\n        case flag(_) {}\n        default {}\n    }"),
        ("deeper", "switch o.in_.v {\n        case flag(_) {}\n        default {}\n    }"),
        // Its members are in a union with a name, which any bits are.
        ("named_union", "switch o.m {\n        case disc(d) { println!(\"{}\", d.full) }\n        default {}\n    }"),
        ("copied", "let m = o.m\n    switch m {\n        case disc(d) { println!(\"{}\", d.full) }\n        default {}\n    }"),
        ("closure", "let f = fn() {\n        switch o.v {\n            case flag(_) {}\n            default {}\n        }\n    }\n    f()"),
        ("macro_arg", "println!(\"{}\", on!(o.v))"),
        // Every token here has one span, the invocation's, the target's and the read's.
        ("macro_target", "written!()"),
    ];
    let programs: Vec<String> = cases.iter().map(|(_, body)| main(body)).collect();
    let cases: Vec<(&str, &str, &str)> =
        cases.iter().zip(&programs).map(|((t, _), p)| (*t, "DZ0528", p.as_str())).collect();
    refused("around", &cases);
    // Numbers alone, whatever the tag says, and what the program vouches for.
    for (test, body) in [
        ("numbers", "switch o.n {\n        case a(n) { println!(\"{}\", n) }\n        default {}\n    }"),
        ("vouched", "unsafe {\n        switch o.v {\n            case flag(_) {}\n            default {}\n        }\n    }"),
        ("written_whole", "o.m = c::Msg{}\n    o.v = c::Val{}"),
    ] {
        let Some(got) = codes(&format!("around_{test}"), &main(body)) else { return };
        assert!(got.is_empty(), "{test}: {got:?}");
    }
}

/// A `switch` on an element finds it once, `switch vs[i]` of a list as of an array (T-1182), and
/// is held to the rules one on a name is: what it may write, and what its views end with.
#[test]
fn a_switch_on_an_element_is_held_to_what_one_on_a_name_is() {
    let main = |body: &str| {
        format!(
            "fn zero() -> usize {{\n    return 0\n}}\n\nfn look(vs: &List<c::Val>) {{\n    switch \
             vs[0] {{\n        case flag(_) {{}}\n        default {{}}\n    }}\n}}\n\non start() \
             {{\n    let fixed = [c::Val{{}}]\n    let mut vs = List<c::Val>()\n    \
             vs.push(c::Val{{}})\n    look(&vs)\n    {body}\n    println!(\"{{}}\", \
             fixed.len)\n}}\n"
        )
    };
    let cases = [
        ("assigned", "DZ0413", "switch vs[0] {\n        case flag(&b) {\n            vs[0] = c::Val{}\n            println!(\"{}\", b)\n        }\n        default {}\n    }"),
        ("grown", "DZ0413", "switch vs[zero()] {\n        case flag(&b) {\n            vs.push(c::Val{})\n            println!(\"{}\", b)\n        }\n        default {}\n    }"),
        ("read_only", "DZ0507", "switch fixed[zero()] {\n        case flag(&mut b) { b = true }\n        default {}\n    }"),
        ("left_out", "DZ0513", "switch vs[0] {\n        case flag(_) {}\n    }"),
        ("made", "DZ0501", "switch (if zero() == 0 { fixed[0] } else { vs[0] }) {\n        case flag(_) {}\n        default {}\n    }"),
    ];
    let programs: Vec<String> = cases.iter().map(|(_, _, body)| main(body)).collect();
    let cases: Vec<(&str, &str, &str)> =
        cases.iter().zip(&programs).map(|((t, code, _), p)| (*t, *code, p.as_str())).collect();
    refused("element", &cases);
}

/// A member of a C struct packed to any number of bytes has no address (`DZ0706`): one packed to
/// 2 or to 4 was taken for an ordinary one, and so was any C one, to 1 too (T-1183).
#[test]
fn a_member_of_a_packed_c_struct_has_no_address() {
    let main = |ty: &str, member: &str| {
        format!(
            "fn set<T>(_x: &mut T) {{}}\n\non start() {{\n    let mut x = c::{ty}{{}}\n    \
             set(&mut x.{member})\n}}\n"
        )
    };
    let cases = [
        ("one", "Tight", "b"),
        ("two", "Bmp", "size"),
        ("four", "Four", "b"),
        ("four_double", "Four", "d"),
        ("anonymous", "Anon", "b"),
        ("held", "Page", "f.b"),
    ];
    let programs: Vec<String> = cases.iter().map(|(_, ty, m)| main(ty, m)).collect();
    let cases: Vec<(&str, &str, &str)> =
        cases.iter().zip(&programs).map(|((t, ..), p)| (*t, "DZ0706", p.as_str())).collect();
    refused("packed", &cases);
}

/// A packed C struct with bit-fields is a handle, and what holds or returns one is left out: C
/// compilers disagree on where its members are (T-1183).
#[test]
fn a_packed_c_struct_with_bit_fields_is_a_handle() {
    refused(
        "bitty",
        &[
            ("sized", "DZ0704", "on start() {\n    println!(\"{}\", sizeof(c::Bitty))\n}\n"),
            ("listed", "DZ0704", "on start() {\n    let _ = List<c::Bitty>()\n}\n"),
            ("held", "DZ0704", "on start() {\n    println!(\"{}\", sizeof(c::Bitties))\n}\n"),
            ("returned", "DZ0301", "on start() {\n    let _ = c::bitty()\n}\n"),
        ],
    );
}

/// What takes the address of a packed member and spells no `&` is refused, and so is an array of
/// one as a value: each read a `u32` where none may be (T-1184).
#[test]
fn nothing_takes_the_address_of_a_packed_member() {
    let main = |body: &str| {
        format!(
            "trait Bump {{\n    fn bump(&mut self)\n}}\n\nimpl Bump for u32 {{\n    fn bump(&mut \
             self) {{\n        self += 1\n    }}\n}}\n\nimpl Eq for c::Num {{\n    fn eq(&self, rhs: \
             &c::Num) -> bool {{\n        return self.tag == rhs.tag\n    }}\n}}\n\non start() {{\n    \
             let mut r = c::Row{{}}\n    {body}\n}}\n"
        )
    };
    let cases = [
        ("for_rows", "DZ0707", "for x in r.grid {\n        println!(\"{}\", x[0])\n    }"),
        ("for_ref", "DZ0706", "for &x in r.xs {\n        println!(\"{}\", x)\n    }"),
        ("for_mut", "DZ0706", "for &mut x in r.xs {\n        x = 1\n    }"),
        ("for_row", "DZ0706", "for &x in r.grid[1] {\n        println!(\"{}\", x)\n    }"),
        ("passes", "DZ0706", "parallel for &mut x in r.xs {\n        x = 1\n    }"),
        ("ptr", "DZ0706", "let _ = r.xs.ptr"),
        ("if_let", "DZ0706", "if let &f = r.f {\n        let _ = f\n    }"),
        ("if_let_mut", "DZ0706", "if let &mut f = r.f {\n        let _ = f\n    }"),
        ("method", "DZ0706", "r.xs[1].bump()"),
        ("reads", "DZ0706", "println!(\"{}\", r.d.abs())"),
        ("operator", "DZ0706", "println!(\"{}\", r.n == r.n)"),
        ("arm", "DZ0706", "switch r.v {\n        case flag(&b) { println!(\"{}\", b) }\n        default {}\n    }"),
        ("row", "DZ0707", "let row = r.grid[1]\n    println!(\"{}\", row[0])"),
        ("row_set", "DZ0707", "r.grid[1] = [1, 2, 3]"),
        ("array_set", "DZ0707", "r.xs = [1, 2, 3]"),
        ("slice", "DZ0706", "println!(\"{}\", r.xs[0..2].len)"),
    ];
    let programs: Vec<String> = cases.iter().map(|(_, _, body)| main(body)).collect();
    let cases: Vec<(&str, &str, &str)> =
        cases.iter().zip(&programs).map(|((t, code, _), p)| (*t, *code, p.as_str())).collect();
    refused("taken", &cases);
}

/// A function that needs the main thread is refused wherever C may call it with no function of
/// C's handed it: in a global, an element of one, a field, a struct assigned whole (D-0260).
#[test]
fn a_main_thread_function_is_refused_in_what_c_calls() {
    let main = |body: &str| {
        format!(
            "static N: i32 = 0\n\n#[main_thread]\nfn on(x: i32) {{\n    N += x\n}}\n\nfn put<T>(slot: \
             &mut T, v: T) kills slot sends v to slot {{\n    slot = v\n}}\n\nmacro hook -> stmt {{\n    \
             pattern {{ ($a: expr) }}\n    expand {{ $a = on }}\n}}\n\non start() {{\n    {body}\n}}\n"
        )
    };
    let cases = [
        ("global", "c::g_tick = on"),
        ("element", "c::g_all[0] = on"),
        ("field", "c::g_hooks.tick = on"),
        ("field_element", "c::g_hooks.many[1] = on"),
        ("whole", "c::g_hooks = c::Hooks{ tick: on }"),
        ("filled", "let mut h = c::Hooks{}\n    h.many[0] = on\n    c::g_hooks = h"),
        ("closure", "let f = fn() {\n        c::g_tick = on\n    }\n    f()"),
        ("lent", "let r = &mut c::g_tick\n    r = c::g_same"),
        ("generic", "put(&mut c::g_tick, on)"),
        ("generic_field", "put(&mut c::g_hooks.tick, on)"),
        ("macro", "hook!(c::g_tick)"),
        ("from_another", "c::g_tick = c::g_same"),
        ("loop", "for &mut f in c::g_all {\n        f = on\n    }"),
    ];
    let programs: Vec<String> = cases.iter().map(|(_, body)| main(body)).collect();
    let cases: Vec<(&str, &str, &str)> =
        cases.iter().zip(&programs).map(|((t, _), p)| (*t, "DZ0594", p.as_str())).collect();
    refused("hook", &cases);
    let ok = main("c::g_same = on\n    c::g_same_all[1] = on\n    put(&mut c::g_same, on)");
    if let Some(codes) = codes("hook_ok", &ok) {
        assert!(codes.is_empty(), "{codes:?}");
    }
}

/// A header's name for a number has the number's limits and queries, and nothing else (T-1185).
#[test]
fn a_named_c_number_answers_what_the_number_does() {
    refused(
        "named",
        &[
            ("fits", "DZ0501", "on start() {\n    let x: i8 = c::Byte::MAX\n    let _ = x\n}\n"),
            ("real", "DZ0505", "on start() {\n    println!(\"{}\", c::Real::MAX)\n}\n"),
            ("other", "DZ0505", "on start() {\n    println!(\"{}\", c::Byte::MOX)\n}\n"),
            ("called", "DZ0503", "on start() {\n    println!(\"{}\", c::Byte::MAX())\n}\n"),
            ("callback", "DZ0505", "on start() {\n    println!(\"{}\", c::Tick::MAX)\n}\n"),
        ],
    );
}

/// A slice longer than the C parameter that counts it can say is a panic, where C would have
/// been given another length and read past it (spec §15.1, T-1188).
#[test]
fn a_slice_too_long_for_its_c_length_panics() {
    let dir = scratch(
        "dz_span_len",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\nc = { cpp = \"c\" }\n\n[cpp.libs.c]\ninclude_dirs = [\".\"]\nimport = [\"c.h\"]\nkeeps = []\nthread_safe = true\nspans = [\"sum(xs, n)\", \"sumu(xs, n)\", \"two(a, na)\", \"two(b, nb)\"]\n",
        "on start() {}\n",
    );
    std::fs::write(
        dir.join("c.h"),
        "#pragma once\n#include <stdint.h>\n\
         static inline int sum(const int *xs, int8_t n) { int t = 0; for (int i = 0; i < n; i++) t += xs[i]; return t; }\n\
         static inline int sumu(uint8_t n, const int *xs) { int t = 0; for (int i = 0; i < n; i++) t += xs[i]; return t; }\n\
         static inline int two(const int *a, int na, const int *b, uint16_t nb) { return na && nb ? a[0] + b[0] : 0; }\n",
    )
    .unwrap();
    let run = |body: &str| {
        let text = format!(
            "on start() {{\n    let mut xs = List<i32>()\n    for _ in 0..66000 {{\n        xs.push(1)\n    }}\n    \
             let all = xs.as_slice()\n    println!(\"{{}}\", {body})\n}}\n"
        );
        std::fs::write(dir.join("src/main.dz"), text).unwrap();
        let out = Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        (out.status.success(), normalise(&String::from_utf8_lossy(&out.stdout)), stderr)
    };
    let (ok, said, stderr) =
        run("c::sum(all[0..127]) + c::sumu(all[0..255]) + c::two(all, all[0..65535])");
    if stderr.contains("DZ0703") || c_compiler().is_none() {
        return; // no libclang, or no C compiler, here
    }
    assert!(ok, "{stderr}");
    assert_eq!(said, "384");
    for (body, length, most) in [
        ("c::sum(all[0..128])", 128, 127),
        ("c::sum(all)", 66000, 127),
        ("c::sumu(all[0..256])", 256, 255),
        ("c::two(all, all)", 66000, 65535),
    ] {
        let (ok, said, stderr) = run(body);
        assert!(!ok, "{body}: {said}");
        let wanted = format!(
            "a slice of length {length} is too long for the C function, which counts to {most}"
        );
        assert!(stderr.contains(&wanted), "{body}: {stderr}");
        assert!(stderr.contains("main.dz:7"), "{body}: {stderr}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A function of a C++ header as a value, one with a slice in place of a pointer and a length
/// and a class's `static` one among them, calls through its wrapper (spec §15.2, T-1189).
#[test]
fn a_cpp_function_is_a_value() {
    let dir = scratch(
        "dz_cpp_fn_value",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\nc = { cpp = \"c\" }\n\n[cpp.libs.c]\ninclude_dirs = [\".\"]\nimport = [\"c.h\"]\nkeeps = []\nthread_safe = true\nspans = [\"q::sum(xs, n)\"]\n",
        "on start() {\n    let sum = c::q::sum\n    let next = c::q::next\n    let made = c::q::V::made\n    let twice = c::q::twice\n    \
         println!(\"{} {} {}\", sum(&[1, 2, 3]), next(4), twice(made()))\n}\n",
    );
    std::fs::write(
        dir.join("c.h"),
        "#pragma once\nnamespace q {\n\
         inline int sum(const int *xs, signed char n) { int t = 0; for (int i = 0; i < n; i++) t += xs[i]; return t; }\n\
         inline long next(long a) { return a + 1; }\n\
         struct V { int x; static V made() { return V{ 21 }; } };\n\
         inline int twice(V v) { return v.x * 2; }\n}\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if stderr.contains("DZ0703") || c_compiler().is_none() {
        return; // no libclang, or no C compiler, here
    }
    assert!(out.status.success(), "{stderr}");
    assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "6 5 42");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The name C gives a type and a function, or a variable, is the type's, and calling it says
/// the function is there and how to reach it (spec §15.2, T-1191).
#[test]
fn a_c_function_with_a_types_name_is_told_of() {
    let dir = scratch(
        "dz_type_and_fn",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\nc = { cpp = \"c\" }\n\n[cpp.libs.c]\ninclude_dirs = [\".\"]\nimport = [\"c.h\"]\nkeeps = []\nthread_safe = true\n",
        "on start() {\n    let i = c::info{ size: 1 }\n    let n = c::info(i)\n    let l = c::late(2)\n    \
         let m = c::mode(1)\n    let v = c::conf.v\n    let s = c::solo(1)\n}\n",
    );
    std::fs::write(
        dir.join("c.h"),
        "#pragma once\nstruct info { int size; };\nint info(struct info i);\nint late(int n);\nstruct late { int n; };\n\
         enum mode { OFF, ON };\nenum mode mode(int n);\nstruct conf { int v; };\nextern struct conf conf;\nstruct solo { int n; };\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(stderr.matches("error[DZ0503]").count(), 5, "{stderr}");
    for told in [
        "a function `info` too",
        "`\"struct info\"`",
        "a function `late` too",
        "a function `mode` too",
        "`\"enum mode\"`",
        "a static `conf` too",
    ] {
        assert!(stderr.contains(told), "{told}: {stderr}");
    }
    assert!(!stderr.contains("`solo` too"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A trait's method on a type of a C++ namespace, or one inside a class, names its fields bare,
/// and its base's, as one on any other type does; each is held to the member's rules (spec
/// §7.3, T-1192).
#[test]
fn a_type_in_a_cpp_namespace_has_its_fields_bare() {
    let dir = scratch(
        "dz_ns_bare",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\nc = { cpp = \"c\" }\n\n[cpp.libs.c]\ninclude_dirs = [\".\"]\nimport = [\"c.h\"]\nkeeps = []\nthread_safe = true\n",
        "on start() {}\n",
    );
    std::fs::write(
        dir.join("c.h"),
        "#pragma once\nnamespace q {\nstruct V { int x; int y; };\nstruct Base { int base = 6; };\nstruct Der : Base { int der = 7; };\n\
         struct Out { struct In { int z; }; int o; };\nstruct Con { const int k; int m; };\nstruct Bits { unsigned a : 3; };\n\
         struct Un { int kind; union { bool b; int n; }; };\nnamespace r { struct D { int d; }; }\n}\n",
    )
    .unwrap();
    let run = |command: &str, body: &str| {
        let text = format!(
            "trait Go {{\n    fn go(&mut self) -> i32\n}}\n\nfn set(_x: &mut u32) {{}}\n\n{body}\n"
        );
        std::fs::write(dir.join("src/main.dz"), text).unwrap();
        let out = Command::new(dz()).args([command, dir.to_str().unwrap()]).output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        (normalise(&String::from_utf8_lossy(&out.stdout)), stderr)
    };
    let of = |ty: &str, body: &str| {
        format!("impl Go for c::q::{ty} {{\n    fn go(&mut self) -> i32 {{\n        {body}\n    }}\n}}\n")
    };
    let good = [
        of("V", "x += 1\n        return x * 10 + y"),
        of("Der", "return base * 10 + der"),
        of("Out::In", "return z"),
        of("r::D", "let x = d\n        return x"),
        of("Con", "m = k + 1\n        return m"),
    ]
    .concat();
    let main =
        "on start() {\n    let mut v = c::q::V{ x: 3, y: 1 }\n    let mut e = c::q::Der{}\n    \
                let mut i = c::q::Out::In{ z: 8 }\n    let mut d = c::q::r::D{ d: 9 }\n    \
                let mut c = c::q::Con{ k: 4 }\n    \
                println!(\"{} {} {} {} {}\", v.go(), e.go(), i.go(), d.go(), c.go())\n}";
    let (said, stderr) = run("run", &format!("{good}\n{main}"));
    if stderr.contains("DZ0703") || c_compiler().is_none() {
        return; // no libclang, or no C compiler, here
    }
    assert_eq!(said, "41 67 8 9 5", "{stderr}");
    for (ty, body, code) in [
        ("Con", "k = 9\n        return 0", "DZ0711"),
        ("Bits", "set(&mut a)\n        return 0", "DZ0706"),
        ("Un", "return if b { 1 } else { 0 }", "DZ0528"),
        ("V", "return z", "DZ0301"),
    ] {
        let (_, stderr) = run("check", &format!("{}\non start() {{}}", of(ty, body)));
        assert_eq!(stderr.matches("error[").count(), 1, "{ty}: {stderr}");
        assert!(stderr.contains(&format!("error[{code}]")), "{ty}: {stderr}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
