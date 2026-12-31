//! The constants a program has most of, a text, a source location and what a trace says of a function,
//! made straight from the line `dz_c` writes of each (T-1611). A program of 50 modules has 15 thousand,
//! which every reload puts in its object, and to read them as C was a third of what this backend took.
//!
//! Only what is written as it is: a text with an escape in it is read as C, as is anything of another
//! shape than those that are looked for here.

use dz_c::{Pieces, OUT_SUFFIX};

use crate::program::SITE;

#[derive(Debug, PartialEq)]
pub enum Plain<'p> {
    /// `"text"`: its bytes, without the zero after them.
    Text(&'p [u8]),
    /// `{ file, function, line, column }`, a `dz_SourceLocation`: the names of two texts, and two numbers.
    Location([&'p str; 2], [u32; 2]),
    /// `{"name", "file"}`, a `dz_trace_site`.
    Site([&'p [u8]; 2]),
}

/// What is between the quotes of `lit`, where that is what it says.
fn quoted(lit: &str) -> Option<&[u8]> {
    let inside = lit.strip_prefix('"')?.strip_suffix('"')?.as_bytes();
    (!inside.iter().any(|b| matches!(b, b'"' | b'\\'))).then_some(inside)
}

fn location(text: &str) -> Option<Plain<'_>> {
    let mut parts = text.strip_prefix("{ ")?.strip_suffix(" }")?.split(", ");
    let mut next = || parts.next();
    let names = [next()?, next()?];
    let numbers = [next()?.parse().ok()?, next()?.parse().ok()?];
    let named = names.iter().all(|n| n.starts_with("dz_s_"));
    (named && next().is_none()).then_some(Plain::Location(names, numbers))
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

/// The constant `name`, where it is one of those.
pub fn of<'p>(pieces: &'p Pieces, name: &str) -> Option<Plain<'p>> {
    if name.starts_with("dz_s_") {
        return quoted(pieces.strings.get(name)?).map(Plain::Text);
    }
    if name.starts_with("dz_l_") {
        return location(pieces.locations.get(name)?);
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
    fn what_is_written_as_it_is_is_plain_and_nothing_else() {
        assert_eq!(quoted("\"a, b\""), Some(&b"a, b"[..]));
        assert_eq!(quoted("\"\""), Some(&b""[..]));
        for escaped in ["\"a\\n\"", "\"\\303\" \"1\"", "\"a\\\"\"", "a", "\""] {
            assert_eq!(quoted(escaped), None, "{escaped}");
        }
        let two = Plain::Location(["dz_s_1", "dz_s_2"], [231, 16]);
        assert_eq!(location("{ dz_s_1, dz_s_2, 231, 16 }"), Some(two));
        for other in
            ["{ dz_s_1, dz_s_2, 231 }", "{ dz_s_1, dz_s_2, 1, 2, 3 }", "{ \"\", \"\", 0, 0 }"]
        {
            assert_eq!(location(other), None, "{other}");
        }
        let line = format!("{SITE}dz_ts_f = {{\"m::f, g\", \"src/m.dz\"}};");
        assert_eq!(site(&line), None, "a name with a comma may be cut in the wrong place");
        let line = format!("{SITE}dz_ts_f = {{\"m::f\", \"src/m.dz\"}};");
        assert_eq!(site(&line), Some([&b"m::f"[..], &b"src/m.dz"[..]]));
    }
}
