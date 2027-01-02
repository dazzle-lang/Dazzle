//! The constants a program has most of, a text, a source location and what a trace says of a function,
//! made straight from the line `dz_c` writes of each (T-1611). A program of 50 modules has 15 thousand,
//! which every reload puts in its object, and to read them as C was a third of what this backend took.
//!
//! Only what is written as it is: a text with an escape in it is read as C, as is anything of another
//! shape than those that are looked for here.

use dz_c::{Pieces, OUT_SUFFIX};

use crate::program::{LINE, SITE};

#[derive(Debug, PartialEq)]
pub enum Plain<'p> {
    /// `"text"`: its bytes, without the zero after them.
    Text(&'p [u8]),
    /// `{ file, function, line, column }`, a `dz_SourceLocation`, or a table of them, `{ { … }, { … } }`.
    Locations(Vec<Row<'p>>),
    /// `{"name", "file"}`, a `dz_trace_site`.
    Site([&'p [u8]; 2]),
}

/// The names of a location's two texts, and its two numbers.
pub type Row<'p> = ([&'p str; 2], [u32; 2]);

/// What is between the quotes of `lit`, where that is what it says.
fn quoted(lit: &str) -> Option<&[u8]> {
    let inside = lit.strip_prefix('"')?.strip_suffix('"')?.as_bytes();
    (!inside.iter().any(|b| matches!(b, b'"' | b'\\'))).then_some(inside)
}

fn locations(text: &str) -> Option<Plain<'_>> {
    let rows: Option<Vec<Row<'_>>> = match text.strip_prefix("{ { ") {
        Some(rows) => rows.strip_suffix(" } }")?.split(" }, { ").map(row).collect(),
        None => Some(vec![row(text.strip_prefix("{ ")?.strip_suffix(" }")?)?]),
    };
    rows.map(Plain::Locations)
}

fn row(text: &str) -> Option<Row<'_>> {
    let mut parts = text.split(", ");
    let mut next = || parts.next();
    let names = [next()?, next()?];
    let numbers = [next()?.parse().ok()?, next()?.parse().ok()?];
    let named = names.iter().all(|n| n.starts_with("dz_s_"));
    (named && next().is_none()).then_some((names, numbers))
}

/// The line that says what a trace calls the function `name`. It is written before the function, and before
/// it those of the closures in it. One that builds its result where its caller says is written under a
/// name of its own, `f__o`, and what a trace says is `f`'s (`dz_c`'s `OUT_SUFFIX`).
pub fn site_line<'p>(p: &'p Pieces, name: &str) -> Option<&'p str> {
    let line = |piece: &str, name: &str| {
        let def = p.fns.get(piece).map(|f| &f.def).or(p.helpers.get(piece).map(|h| &h.def))?;
        let at = def.find(&format!("{SITE}dz_ts_{name} = "))?;
        def[at..].lines().next()
    };
    line(name, name)
        .or_else(|| line(&format!("{name}{OUT_SUFFIX}"), name))
        .or_else(|| line(name, name.strip_suffix(OUT_SUFFIX)?))
}

/// The two texts of that line.
pub fn site(line: &str) -> Option<[&[u8]; 2]> {
    let (_, said) = line.strip_prefix(SITE)?.split_once(" = {")?;
    let (name, file) = said.trim_end().strip_suffix("};")?.split_once(", ")?;
    Some([quoted(name)?, quoted(file)?])
}

/// What the function `def` gives, where all it does is give a number written in it, as one of a
/// `const` or of a field's default does: `return UINT64_C(0);`. A function that calls it has the number
/// itself, so what this says of `def` is in that function's key (`kept.rs`).
pub fn number(def: &str) -> Option<&str> {
    let mut lines = def.lines().filter(|l| !l.starts_with(LINE));
    lines.next()?.strip_suffix("(void) {")?;
    let number = lines.next()?.trim_start().strip_prefix("return ")?.strip_suffix(';')?;
    let known = |w: &str| {
        w.starts_with(|c: char| c.is_ascii_digit())
            || matches!(
                w,
                "UINT64_C" | "INT64_C" | "true" | "false" | "float" | "double" | "size_t"
            )
            || w.strip_prefix('u').unwrap_or(w).starts_with("int") && w.ends_with("_t")
    };
    let of_name = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let plain = |c: char| of_name(c) || matches!(c, '(' | ')' | '-' | '+' | '.' | ' ');
    let words = || number.split(|c| !of_name(c)).filter(|w| !w.is_empty());
    let ends = lines.next() == Some("}") && lines.all(str::is_empty);
    (ends && number.chars().all(plain) && words().all(known)).then_some(number)
}

/// The constant `name`, where it is one of those.
pub fn of<'p>(pieces: &'p Pieces, name: &str) -> Option<Plain<'p>> {
    if name.starts_with("dz_s_") {
        return quoted(pieces.strings.get(name)?).map(Plain::Text);
    }
    if name.starts_with("dz_l_") {
        return locations(pieces.locations.get(name)?);
    }
    site(site_line(pieces, name.strip_prefix("dz_ts_")?)?).map(Plain::Site)
}

#[cfg(test)]
mod tests {
    use dz_c::FnPiece;

    use super::*;

    #[test]
    fn a_function_s_line_is_not_one_of_its_closures() {
        let mut p = Pieces::default();
        let mut put = |name: &str, sites: [&str; 2]| {
            let line = |s: &str| format!("{SITE}dz_ts_{s} = {{\"m::{s}\", \"src/m.dz\"}};\n");
            let def = format!("{}{}void {name}(void) {{}}\n", line(sites[0]), line(sites[1]));
            let none = String::new;
            let f = FnPiece {
                module: none(),
                instance: false,
                proto: none(),
                def,
                inline: 0,
                words: none(),
            };
            p.fns.insert(name.into(), f);
        };
        put("f", ["f__closure0", "f"]);
        put("g__o", ["g__closure0", "g"]);
        let name = |f: &str| site(site_line(&p, f)?).map(|[n, _]| String::from_utf8_lossy(n));
        assert_eq!(name("f").unwrap(), "m::f");
        assert_eq!(name("g").unwrap(), "m::g");
        assert_eq!(name("g__o").unwrap(), "m::g");
        assert_eq!(name("h"), None);
    }

    #[test]
    fn a_function_that_gives_a_number_is_one_and_nothing_else_is() {
        let of = |head: &str, gives: &str| {
            let def = format!("#line 4 \"m.dz\"\n{head} {{\n#line 4\n    return {gives};\n}}\n");
            number(&def).map(str::to_owned)
        };
        for n in ["0.01f", "UINT64_C(0)", "-5", "true", "(uint8_t)(3)", "1e-3", "0x1.8p+1f"] {
            assert_eq!(of("float m__A(void)", n).as_deref(), Some(n));
        }
        for other in ["m__B()", "(m__T){0}", "dz_x", "'a'", "\"a\"", "&m__s", "a.b"] {
            assert_eq!(of("float m__A(void)", other), None, "{other}");
        }
        assert_eq!(of("int32_t m__f(int32_t a)", "1"), None);
        assert_eq!(number("int32_t m__f(void) {\n    m__g();\n    return 1;\n}\n"), None);
        assert_eq!(number("int32_t m__f(void) {\n    return 1;\n    m__g();\n}\n"), None);
    }

    #[test]
    fn what_is_written_as_it_is_is_plain_and_nothing_else() {
        assert_eq!(quoted("\"a, b\""), Some(&b"a, b"[..]));
        assert_eq!(quoted("\"\""), Some(&b""[..]));
        for escaped in ["\"a\\n\"", "\"\\303\" \"1\"", "\"a\\\"\"", "a", "\""] {
            assert_eq!(quoted(escaped), None, "{escaped}");
        }
        let at = |line| (["dz_s_1", "dz_s_2"], [line, 16]);
        let (one, two) = (Plain::Locations(vec![at(231)]), Plain::Locations(vec![at(231), at(7)]));
        assert_eq!(locations("{ dz_s_1, dz_s_2, 231, 16 }"), Some(one));
        let rows = "{ { dz_s_1, dz_s_2, 231, 16 }, { dz_s_1, dz_s_2, 7, 16 } }";
        assert_eq!(locations(rows), Some(two));
        for other in [
            "{ dz_s_1, dz_s_2, 231 }",
            "{ dz_s_1, dz_s_2, 1, 2, 3 }",
            "{ \"\", \"\", 0, 0 }",
            "{ { dz_s_1, dz_s_2, 231, 16 }, { dz_s_1, dz_s_2, 7 } }",
        ] {
            assert_eq!(locations(other), None, "{other}");
        }
        let line = format!("{SITE}dz_ts_f = {{\"m::f, g\", \"src/m.dz\"}};");
        assert_eq!(site(&line), None, "a name with a comma may be cut in the wrong place");
        let line = format!("{SITE}dz_ts_f = {{\"m::f\", \"src/m.dz\"}};");
        assert_eq!(site(&line), Some([&b"m::f"[..], &b"src/m.dz"[..]]));
    }
}
