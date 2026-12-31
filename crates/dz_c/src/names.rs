//! What each of a program's names is called in C (spec §2.4, T-0790).
//!
//! C has one flat set of names where Dazzle has modules, types and members, so a C name is
//! put together from parts: `game_World__step` is `step` of `World` in `game`. Two Dazzle
//! names must never meet in one C name: the linker, or the compiler here, would keep one body
//! and run it for both. A name is therefore read back one way only, by these rules, where
//! `M` is a module, `T` a type and `f` a function, a static or a member:
//!
//! | C name | What it is |
//! |---|---|
//! | `M__f` | a function, a constant or a static |
//! | `M_T` | a type, with `_2_A_B` after it for its two type arguments |
//! | `M_T__f` | a member; `M_T__Trait__f` for a trait of `std`, `M_T__M_Trait__f` for another |
//! | `opt_…`, `sl_…`, `arr3_…`, `i32` | the built-in types ([`crate::types`]) |
//!
//! A part whose own text could be taken for one of those joints is written another way, with
//! the mark `_0` and a letter, which no part keeps of its own:
//!
//! | Mark | Meaning |
//! |---|---|
//! | `_0u` | an underscore that would read as a joint |
//! | `_0e` | the space of an event's name, `on start` |
//! | `_0x4e59z` | the character U+4E59 |
//! | `_0_` | the `::` of a module's name |
//! | `_0t` | a type follows whose name does not start with a capital |
//! | `_0n` | a module, or a local, whose name starts as the compiler's own do |
//! | `_0f` | a method named as one of the compiler's own functions, or as a trait |
//! | `_0c` | a constant of a type |
//!
//! An ordinary name, `total` or `Pair`, is written as it is, so the C and a debugger show it.

use std::fmt::Write as _;

/// The letters after `_0` that are marks.
const MARKS: &[char] = &['u', 'x', 'e', '_', 't', 'n', 'f', 'c'];

/// What of a name's own underscores must be marked, besides those every part marks.
#[derive(Clone, Copy, PartialEq)]
enum Marked {
    /// None: `max_HP`.
    Joints,
    /// One before a capital, which starts a type: `max_0uHP`.
    Capitals,
    /// Every one.
    All,
}

/// `name` with no `__`, no `_` at either end, and no mark but its own.
fn part(name: &str, marked: Marked) -> String {
    if marked != Marked::All && ordinary(name) {
        return name.to_owned();
    }
    let mut out = String::with_capacity(name.len() + 8);
    let mut chars = name.chars().peekable();
    let mut first = true;
    while let Some(c) = chars.next() {
        if c == '_' {
            let next = chars.peek().copied();
            let joint = first || marked == Marked::All || matches!(next, None | Some('_' | '0'));
            let capital = next.is_some_and(|n| n.is_ascii_uppercase());
            if joint || (capital && marked == Marked::Capitals) {
                out.push_str("_0u");
            } else {
                out.push('_');
            }
        } else {
            letter(&mut out, c);
        }
        first = false;
    }
    out
}

/// Whether every rule leaves `name` as it is: letters and digits, or those and single
/// underscores each before a small letter, as nearly every name is.
fn ordinary(name: &str) -> bool {
    let b = name.as_bytes();
    b.iter().enumerate().all(|(i, c)| {
        c.is_ascii_alphanumeric()
            || (*c == b'_' && i > 0 && b.get(i + 1).is_some_and(u8::is_ascii_lowercase))
    })
}

fn letter(out: &mut String, c: char) {
    if c.is_ascii_alphanumeric() || c == '_' {
        out.push(c);
    } else if c == ' ' {
        out.push_str("_0e");
    } else {
        let _ = write!(out, "_0x{:x}z", c as u32);
    }
}

/// A module: `game`, or `game_0_odds` for `game::odds`.
pub fn module(name: &str) -> String {
    let parts: Vec<String> = name.split("::").map(|p| part(p, Marked::Capitals)).collect();
    let out = parts.join("_0_");
    let word = out.split('_').next().unwrap_or_default();
    if out.starts_with(|c: char| c.is_ascii_uppercase()) || of_the_compilers(word) {
        return format!("m_0n{out}");
    }
    out
}

/// Whether a C name whose first word is `word` is a built-in type's, or one of the runtime's.
fn of_the_compilers(word: &str) -> bool {
    let counted = ["arr", "tup", "fn", "vfn", "v", "i", "u", "f"].iter().any(|p| {
        word.strip_prefix(p).is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
    });
    counted
        || matches!(
            word,
            "void"
                | "never"
                | "bool"
                | "char"
                | "isize"
                | "usize"
                | "str"
                | "cstr"
                | "kstr"
                | "kcstr"
                | "rcstr"
                | "ksl"
                | "slm"
                | "p"
                | "pc"
                | "r"
                | "rm"
                | "opt"
                | "res"
                | "sl"
                | "range"
                | "builtin"
                | "unsupported"
                | "c"
                | "cpp"
                | "dz"
                | "dzw"
        )
}

/// A module as the stem of its files, `game.c`: its C name, and where that has capitals,
/// which of its letters they are, since Windows and macOS take `Game.c` for `game.c`.
pub fn file_stem(name: &str) -> String {
    let mut out = module(name);
    if name.bytes().any(|c| c.is_ascii_uppercase()) {
        let at: Vec<String> = (out.bytes().enumerate())
            .filter(|(_, c)| c.is_ascii_uppercase())
            .map(|(i, _)| i.to_string())
            .collect();
        let _ = write!(out, "-{}", at.join("-"));
    }
    out
}

/// A type or a trait, after its module and one `_`. It holds no underscore but a mark's, so
/// what follows, `_2_` for its arguments or `_v0` for a variant, is never its own.
pub fn type_part(name: &str) -> String {
    let out = part(name, Marked::All);
    if out.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit()) {
        return format!("_0t{out}");
    }
    out
}

/// A function, a constant or a static, after its module.
pub fn item(name: &str) -> String {
    apart(part(name, Marked::Joints))
}

/// A method, after its type. One starting with a capital would read as a trait, and `drop`
/// or `new0` as the function the compiler gives that name.
pub fn method(name: &str) -> String {
    let out = part(name, Marked::Capitals);
    let own = matches!(name, "drop" | "copy" | "dyn" | "vtable" | "ptable")
        || name
            .strip_prefix("new")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()));
    if own || out.starts_with(|c: char| c.is_ascii_uppercase()) {
        return format!("_0f{out}");
    }
    apart(out)
}

/// A constant declared in a type, after the type.
pub fn assoc_const(name: &str) -> String {
    format!("_0c{}", part(name, Marked::Joints))
}

/// `s`, or `main_` for the `main` C keeps, though a module before it already sets it apart:
/// what the C has always called it. No part ends in `_` of its own.
fn apart(s: String) -> String {
    if is_reserved(&s) {
        return s + "_";
    }
    s
}

/// A local, unlike every name above: with no `__`, nor `_` before a capital, it hides no
/// function or type its body names. Two may be alike, which `local_names` sets apart.
pub fn local(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 1);
    let mut chars = name.chars().peekable();
    while let Some(c) = chars.next() {
        let joint = |n: &char| matches!(n, '_' | '0') || n.is_ascii_uppercase();
        if c == '_' && chars.peek().is_some_and(joint) {
            out.push_str("_0u");
        } else {
            letter(&mut out, c);
        }
    }
    if out.starts_with("dz_") {
        out.insert_str(0, "_0n");
    }
    if is_reserved(&out) || is_macro(&out) || is_called(&out) || out == "self_value" {
        out.push('_');
    }
    out
}

/// Whether a body's own C calls the C library's function `s`, which a local called that would
/// hide: `let sin = angle.sin()`, then another `sin()` (T-0819). The mathematics is a `float`'s
/// too, `sinf`; the memory's are what a value is copied, cleared and moved with. The types
/// of `<stdint.h>` are as easily hidden, from a cast.
fn is_called(s: &str) -> bool {
    matches!(s, "memcpy" | "memset" | "memcmp" | "offsetof")
        || s.strip_suffix("_t").is_some_and(|t| !t.is_empty() && !t.contains('_'))
        || is_libm(s)
        || s.strip_suffix('f').is_some_and(is_libm)
}

/// The functions of `<math.h>` that a number's methods and `%` are ([`crate::num`]).
#[rustfmt::skip]
pub fn is_libm(s: &str) -> bool {
    matches!(
        s,
        "sqrt" | "floor" | "ceil" | "round" | "trunc" | "sin" | "cos" | "tan" | "asin" | "acos"
            | "atan" | "atan2" | "exp" | "log" | "log2" | "log10" | "sinh" | "cosh" | "tanh"
            | "fabs" | "fmod" | "pow"
    )
}

/// A field of a struct the C output defines, or a function in a table: apart from the
/// type's other fields, a C keyword, a macro, and the members the compiler adds, `dz_vt`.
pub fn field(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 1);
    let mut rest = name;
    while let Some(c) = rest.chars().next() {
        let marked = rest.strip_prefix("_0").is_some_and(|r| r.starts_with(MARKS));
        if marked {
            out.push_str("_0u");
        } else {
            letter(&mut out, c);
        }
        rest = &rest[c.len_utf8()..];
    }
    // Two underscores, or one before a capital, start what C keeps for itself: `_Bool`, `__func__`,
    // `__LINE__` (T-0954).
    let kept = out
        .strip_prefix('_')
        .is_some_and(|r| r.starts_with(|c: char| c == '_' || c.is_ascii_uppercase()));
    if out.starts_with("dz_") || kept {
        out.insert_str(0, "_0n");
    }
    // `int` is `int_`, so the program's own `int_` is `int__`, and so on.
    let stem = out.trim_end_matches('_');
    if is_reserved(stem) || is_macro(stem) {
        out.push('_');
    }
    out
}

/// A field of a C library's struct, whose definition is the library's: its own name. A C++
/// class's is defined by the output, and may have a name C keeps.
pub fn foreign_field(name: &str) -> String {
    if is_keyword(name) {
        return format!("{name}_");
    }
    name.to_owned()
}

/// Whether `s` could be a macro of a header the output includes, `NAN` or `EXIT_SUCCESS`:
/// all capitals. One letter is no macro there.
fn is_macro(s: &str) -> bool {
    s.len() > 1
        && s.starts_with(|c: char| c.is_ascii_uppercase())
        && s.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_')
}

/// C's keywords. A `match`, not a list searched in order: every name lowered is asked,
/// millions of times in a large program (T-0403).
#[rustfmt::skip]
fn is_keyword(s: &str) -> bool {
    matches!(
        s,
        "auto" | "break" | "case" | "char" | "const" | "continue" | "default" | "do"
            | "double" | "else" | "enum" | "extern" | "float" | "for" | "goto" | "if"
            | "inline" | "int" | "long" | "register" | "restrict" | "return" | "short"
            | "signed" | "sizeof" | "static" | "struct" | "switch" | "typedef" | "union"
            | "unsigned" | "void" | "volatile" | "while" | "bool" | "true" | "false"
            // A keyword to some C compiler: GNU C's, which TCC knows whatever standard it is
            // asked for, and C23's (T-0954).
            | "asm" | "typeof" | "typeof_unqual" | "alignas" | "alignof" | "constexpr"
            | "nullptr" | "static_assert" | "thread_local"
    )
}

/// The words a name of the program's must not be in C where nothing else sets it apart.
#[rustfmt::skip]
fn is_reserved(s: &str) -> bool {
    is_keyword(s)
        || matches!(
            s,
            "main" | "errno" | "stdin" | "stdout" | "stderr" | "assert" | "NULL" | "abs"
                | "exit" | "free" | "malloc" | "printf"
                // Small letters, and macros all the same: of a Windows header, and of `<signal.h>`'s
                // and `<complex.h>`'s kind.
                | "environ" | "complex" | "imaginary" | "noreturn" | "near" | "far" | "interface"
                | "unix" | "linux" | "i386"
        )
}

/// What the C of a body names its temporaries by, each with `_` and a number (`Lower::fresh`).
pub const TEMPORARIES: &[&str] = &[
    "a", "base", "cap", "conv", "count", "e", "elems", "go", "guard", "held", "i", "it", "job",
    "jobs", "lit", "loop", "made", "n", "p", "r", "recv", "skip", "t", "taken", "tie", "v", "va",
];

/// Whether a local called `name` is a temporary: none of the program's is called so, as
/// `local_names` sees to.
pub fn is_temporary(name: &str) -> bool {
    name.starts_with("dz_")
        || name.rsplit_once('_').is_some_and(|(word, n)| {
            !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && TEMPORARIES.contains(&word)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// Every name of one to four of `pieces`, those that are identifiers.
    fn words(pieces: &[&str], most: usize) -> Vec<String> {
        let mut all = vec![String::new()];
        let mut from = 0;
        for _ in 0..most {
            let to = all.len();
            for i in from..to {
                for p in pieces {
                    all.push(format!("{}{p}", all[i]));
                }
            }
            from = to;
        }
        all.retain(|w| w.starts_with(|c: char| !c.is_ascii_digit()) && w != "_");
        all.sort();
        all.dedup();
        all
    }

    /// Records that `c` is what `what` is called, which nothing else may be.
    fn claim(seen: &mut HashMap<String, String>, c: String, what: String) {
        assert!(c.is_ascii() && !c.starts_with(|x: char| x.is_ascii_digit()), "{c}");
        if let Some(before) = seen.insert(c.clone(), what.clone()) {
            assert_eq!(before, what, "both are `{c}`");
        }
    }

    #[test]
    fn an_ordinary_name_is_written_as_it_is() {
        for n in ["total", "x1", "grow_to", "pack_query", "a_b_c"] {
            assert_eq!(module(n), n);
            assert_eq!(item(n), n);
            assert_eq!(method(n), n);
            assert_eq!(local(n), n);
            assert_eq!(field(n), n);
            assert_eq!(file_stem(n), n);
        }
        assert_eq!(type_part("SliceIter"), "SliceIter");
        assert_eq!(item("LIMIT"), "LIMIT");
        assert_eq!(item("main"), "main_");
        assert_eq!(local("_x"), "_x");
        assert_eq!(field("m_ptr"), "m_ptr");
        assert_eq!(module("game::odds"), "game_0_odds");
    }

    /// Each kind of part alone: two names never give one.
    #[test]
    fn no_two_names_are_one_part() {
        let mut all = words(&["a", "A", "B", "_", "0", "1", "x", "u", "é", "è"], 3);
        // As a mark is written, by a program that could not know.
        all.extend(["_0xe9z", "_0u0xe9z", "_0u_0xe9z", "_é", "a_0xe9z", "aé"].map(String::from));
        all.sort();
        all.dedup();
        type Part = (&'static str, fn(&str) -> String);
        let parts: [Part; 7] = [
            ("module", module),
            ("type", type_part),
            ("item", item),
            ("method", method),
            ("const", assoc_const),
            ("field", field),
            ("file", |n| file_stem(n).to_ascii_lowercase()),
        ];
        for (kind, f) in parts {
            let mut seen = HashMap::new();
            for w in &all {
                claim(&mut seen, f(w), format!("{kind} {w}"));
            }
            for w in [
                "int", "int_", "int__", "free", "free_", "NAN", "NAN_", "dz_vt", "drop", "_Bool",
                "_0n_Bool", "_Bool_", "__func__", "asm", "asm_", "environ",
            ] {
                claim(&mut seen, f(w), format!("{kind} {w}"));
            }
        }
    }

    /// Whole C names, put together as the output does, from names chosen to be mistaken for
    /// its joints: every one is one thing's.
    #[test]
    fn no_two_things_have_one_c_name() {
        let ids = [
            "a", "b", "a_b", "B", "a_B", "b_C", "C", "_", "a_", "_a", "a__b", "i32", "opt",
            "opt_a", "v0", "a_v0", "B_v0", "B_1_i32", "f__i32", "drop", "new0", "Tr", "a_Tr", "é",
            "è", "_0u", "a_0", "a_0_b", "p", "p_a", "tup2", "B__b", "get", "a_get",
        ];
        let mut modules: Vec<String> = ids.iter().map(|m| (*m).to_owned()).collect();
        for a in ["a", "b", "a_0", "a_"] {
            modules.extend(["b", "C", "_b", "é", "i32"].map(|b| format!("{a}::{b}")));
        }
        let mut seen: HashMap<String, String> = HashMap::new();
        // The types: each module's, some with arguments, and what is built from them.
        let mut types: Vec<(String, String)> =
            vec![("i32".into(), "i32".into()), ("bool".into(), "bool".into())];
        for m in &modules {
            for t in ids {
                types.push((format!("{}_{}", module(m), type_part(t)), format!("{m}::{t}")));
            }
        }
        let few: Vec<(String, String)> = types.iter().step_by(17).cloned().collect();
        let mut made = Vec::new();
        for (c, t) in types.iter().filter(|(_, t)| t.contains("::")) {
            made.push((format!("{c}_1_i32"), format!("{t}<i32>")));
            made.push((format!("{c}_v0"), format!("{t}'s first variant")));
        }
        for (c, t) in &few {
            made.push((format!("opt_{c}"), format!("{t}?")));
            made.push((format!("p_{c}"), format!("^mut {t}")));
            for (bc, bt) in types.iter().step_by(97) {
                if bt.contains("::") {
                    made.push((format!("{bc}_1_{c}"), format!("{bt}<{t}>")));
                }
                for (d, u) in few.iter().step_by(11) {
                    made.push((format!("tup2_{c}_{d}"), format!("({t}, {u})")));
                    if bt.contains("::") {
                        made.push((format!("{bc}_2_{c}_{d}"), format!("{bt}<{t}, {u}>")));
                    }
                }
            }
        }
        types.extend(made);
        for (c, t) in &types {
            claim(&mut seen, c.clone(), format!("type {t}"));
        }
        // Functions and statics, alone and at a type, and what is made beside them.
        for m in &modules {
            for f in ids {
                let c = format!("{}__{}", module(m), item(f));
                claim(&mut seen, format!("{c}__get"), format!("static {m}::{f}'s getter"));
                for (a, t) in few.iter().step_by(3) {
                    claim(&mut seen, format!("{c}__{a}"), format!("fn {m}::{f}<{t}>"));
                }
                claim(&mut seen, c, format!("fn {m}::{f}"));
            }
        }
        // Members: methods, constants, the compiler's own, and two modules' traits' beside
        // `std`'s.
        let near = ["a::", "a_B::", "a_b::", "opt::", "a::b::"];
        let some = types.iter().enumerate().filter(|(i, (_, t))| {
            i % (types.len() / 200) == 0 || near.iter().any(|m| t.starts_with(m) && t.len() < 9)
        });
        for (_, (c, t)) in some {
            for own in ["drop", "copy", "new0", "dyn", "vtable", "ptable"] {
                claim(&mut seen, format!("{c}__{own}"), format!("{t}'s {own}"));
            }
            for f in ids {
                claim(&mut seen, format!("{c}__{}", method(f)), format!("method {t}::{f}"));
                claim(&mut seen, format!("{c}__{}", assoc_const(f)), format!("const {t}::{f}"));
                for (a, u) in few.iter().step_by(9) {
                    let n = format!("{c}__{}__{a}", method(f));
                    claim(&mut seen, n, format!("method {t}::{f}<{u}>"));
                }
                for tr in ["Tr", "B", "Index"] {
                    let n = format!("{c}__{}__{}", type_part(tr), method(f));
                    claim(&mut seen, n, format!("{t} as std::{tr}, {f}"));
                    for m in ["a", "b", "a_b", "a::b"] {
                        let n = format!("{c}__{}_{}__{}", module(m), type_part(tr), method(f));
                        claim(&mut seen, n, format!("{t} as {m}::{tr}, {f}"));
                    }
                }
            }
        }
        assert!(seen.len() > 200_000, "{}", seen.len());
        // And a local hides none of them.
        for w in words(&["a", "b", "B", "_", "0", "t", "u"], 6) {
            assert!(!seen.contains_key(&local(&w)), "local {w}: {:?}", seen.get(&local(&w)));
        }
    }
}
