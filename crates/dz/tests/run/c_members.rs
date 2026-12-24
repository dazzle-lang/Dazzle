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
     #pragma pack(push, 1)\n\
     typedef struct Tight { uint8_t a; uint32_t b; uint64_t c[2]; } Tight;\n\
     #pragma pack(pop)\n";

/// The codes `dz check` gives a program over [`LIB_H`], sorted; `None` with no libclang.
fn codes(test: &str, program: &str) -> Option<Vec<String>> {
    let dir = scratch(
        &format!("dz_c_members_{test}"),
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = \
         true }\nc = { cpp = \"c\" }\n\n[cpp.libs.c]\ninclude_dirs = [\".\"]\nimport = \
         [\"lib.h\"]\nkeeps = []\nthread_safe = true\ntags = { \"Val.kind\" = { whole = \
         \"K_INT\", flag = \"K_FLAG\" } }\n",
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
             }}\n}}\n\nfn main() {{\n    let mut x = c::{ty}{{}}\n    println!(\"{{}}\", \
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
