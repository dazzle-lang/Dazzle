//! Resets and drops of a moved-from local that nothing could see (T-0341).
//!
//! A move out of a local copies it and resets it (spec §6.4), and the local is dropped at the
//! end of its scope or before it is assigned again, its drop running on the reset value
//! (D-0143). Where that drop is all `std`'s, it frees nothing and says nothing on a reset
//! value, so leaving it out changes nothing a program sees; and a reset nothing reads before
//! the local is overwritten, returned past or goes out of scope changes nothing either. A
//! parser's `lhs = Expr::Binary{ lhs: Box<Expr>(lhs), … }` moved `lhs`, reset it, dropped
//! it, then assigned it: in C the drop is a call, since a recursive type's drop is not
//! inlined, and `expr` made a million of them. The C++ output's moved-from destructor
//! inlined away; this is what the C output does instead.
//!
//! It works on the C statements, within one list at a time: from a reset of a local `x`, the
//! statements after it in the same list are passed over while none names `x`. A silent drop
//! of `x` among them is left out, since `x` still holds its reset value there. The reset
//! itself is left out when the walk ends at `x = …`, at a `return`, or at the end of the
//! block that declared `x`, and nothing passed over could leave the list another way, where
//! code that is not in the list might read `x`.
//!
//! Only a local held in C's own variable qualifies, and only in a body that makes no pointer
//! by an explicit cast: a borrow of `x` cannot outlive its move (spec §6), so nothing but
//! such a pointer could reach `x` without naming it.
//!
//! The local a body builds in its caller's place, `*dz_out` (`nrv_local` in `lower.rs`),
//! qualifies too, but only where the walk ends at `*dz_out = …`: past a `return` its caller
//! reads it. Its caller's place is a local or a temporary the call was given and nothing
//! else names, so here too only `dz_out` itself reaches it.

use std::collections::HashSet;

use dz_hir::{self as hir, ty::Ty};

use crate::ir::{print_block, Expr, Stmt};

/// Whether `body` makes a pointer from a reference by an explicit cast, which could reach a
/// local without naming it. A pointer made from an integer or another pointer is not counted:
/// `Box::new`'s, into the memory it allocated, could only reach a local of this body if a
/// reference to it had been cast here first.
pub fn makes_pointers_by_cast(body: &hir::Body) -> bool {
    body.exprs.iter().any(|x| match x.kind {
        hir::ExprKind::Cast { explicit: true, operand } => {
            matches!(x.ty, Ty::Ptr { .. } | Ty::OwnPtr { .. })
                && matches!(body.ty(operand), Ty::Ref { .. })
        }
        _ => false,
    })
}

/// Leaves out of `stmts`, and every list within them, the resets and silent drops of a
/// moved-from local that nothing reads. `silent` names the drop glue that does nothing on a
/// reset value. A reset left out becomes `scrub` of the local, `DZ_SCRUB` or
/// `DZ_SCRUB_TRACKED`, which fills its bytes with `0xDD` in the checking build and under
/// memory tracking and is nothing in any other (T-0371): a raw pointer that reads it after
/// the move then reads something recognisably wrong, rather than the value moved on.
pub fn elide(stmts: &mut Vec<Stmt>, silent: &HashSet<String>, slot: Option<&str>, scrub: &str) {
    elide_body(stmts, silent, &[], slot, scrub);
}

/// As [`elide`], for a function's top-level statements: its by-value parameters `params` go
/// out of scope where the list ends, as a local declared in it does. `submit(c: Command)`
/// moving `c` on into `push` copied it, reset it and dropped it again, and the reset kept gcc
/// from handing the copy on as it was. `slot` is `dz_out` where the body builds the local it
/// returns there.
pub fn elide_body(
    stmts: &mut Vec<Stmt>,
    silent: &HashSet<String>,
    params: &[String],
    slot: Option<&str>,
    scrub: &str,
) {
    for s in stmts.iter_mut() {
        match s {
            Stmt::If { then, els, .. } => {
                elide(then, silent, slot, scrub);
                elide(els, silent, slot, scrub);
            }
            Stmt::Loop { body, .. } | Stmt::For { body, .. } | Stmt::Block(body) => {
                elide(body, silent, slot, scrub)
            }
            Stmt::Switch { cases, default, .. } => {
                for (_, body) in cases.iter_mut() {
                    elide(body, silent, slot, scrub);
                }
                if let Some(body) = default {
                    elide(body, silent, slot, scrub);
                }
            }
            _ => {}
        }
    }
    let mut texts: Vec<Option<String>> = vec![None; stmts.len()];
    let mut remove = vec![false; stmts.len()];
    // Resets left out inside a block, by where they are within it.
    let mut inner = Vec::new();
    for i in 0..stmts.len() {
        let Some((x, path)) = reset_at(&stmts[i], slot) else { continue };
        let x = x.as_str();
        let in_slot = slot == Some(x);
        let declared_here =
            stmts[..i].iter().any(|s| matches!(s, Stmt::Decl { name, .. } if name == x))
                || params.iter().any(|p| p == x);
        let mut exits = false;
        let mut dead = false;
        let mut j = i + 1;
        loop {
            let Some(s) = stmts.get(j) else {
                dead = declared_here && !exits;
                break;
            };
            if drop_of(s, silent, slot) == Some(x) {
                remove[j] = true;
                j += 1;
                continue;
            }
            match s {
                Stmt::Line(..) => {
                    j += 1;
                    continue;
                }
                Stmt::Assign { place: Expr::Raw(p), op: "=", value } if p == x && !in_slot => {
                    dead = !exits && !mentions(&value.text(), x);
                    break;
                }
                Stmt::Assign { place: Expr::Deref(p), op: "=", value }
                    if in_slot && matches!(p.as_ref(), Expr::Raw(p) if p == x) =>
                {
                    dead = !exits && !mentions(&value.text(), x);
                    break;
                }
                Stmt::Return(v) => {
                    dead =
                        !in_slot && !exits && !v.as_ref().is_some_and(|v| mentions(&v.text(), x));
                    break;
                }
                Stmt::Break | Stmt::Continue | Stmt::Goto(_) | Stmt::Unreached => break,
                _ => {}
            }
            let text = texts[j].get_or_insert_with(|| text_of(s));
            if mentions(text, x) {
                break;
            }
            exits |= may_leave(text);
            j += 1;
        }
        if dead {
            if path.is_empty() {
                stmts[i] = scrubbed(&stmts[i], scrub);
            } else {
                inner.push((i, path));
            }
        }
    }
    for (i, path) in inner {
        scrub_at(&mut stmts[i], &path, scrub);
    }
    if remove.iter().any(|r| *r) {
        let mut k = 0;
        stmts.retain(|_| {
            k += 1;
            !remove[k - 1]
        });
    }
}

/// `s` as C text, leaving out the scrubs a reset left out became: they are nothing in an
/// ordinary build, so they are no use of the local either, and what is left out is the same
/// in every build.
fn text_of(s: &Stmt) -> String {
    let mut out = String::new();
    print_block(std::slice::from_ref(s), 0, &mut out);
    if out.contains("DZ_SCRUB") {
        out = out
            .lines()
            .filter(|l| !l.trim_start().starts_with("DZ_SCRUB"))
            .map(|l| format!("{l}\n"))
            .collect();
    }
    out
}

/// The scrub that stands for the reset `s` (`memset(&x, 0, sizeof x)` or
/// `dz_reset__T(&x)`): `DZ_SCRUB(&x, sizeof(*(&x)))`.
fn scrubbed(s: &Stmt, scrub: &str) -> Stmt {
    let Stmt::Expr(Expr::Call(_, args)) = s else { return s.clone() };
    let at = args[0].clone();
    let size = Expr::raw(format!("sizeof(*({}))", at.text()));
    Stmt::Expr(Expr::call(scrub, vec![at, size]))
}

/// The local `s` leaves reset, and where the reset is: `s` itself (an empty path), or within
/// a block `s` ends, followed only by statements that neither name the local nor leave.
/// `Box::new`'s `{ … T t = value; reset(&value); *p = t; }` then drops `value` after it.
fn reset_at(s: &Stmt, slot: Option<&str>) -> Option<(String, Vec<usize>)> {
    if let Some(x) = reset_of(s, slot) {
        return Some((x.to_owned(), Vec::new()));
    }
    let Stmt::Block(list) = s else { return None };
    let k = list.iter().rposition(|t| reset_at(t, slot).is_some())?;
    let (x, mut path) = reset_at(&list[k], slot)?;
    let quiet = list[k + 1..].iter().all(|t| {
        matches!(t, Stmt::Line(..)) || {
            let text = text_of(t);
            !mentions(&text, &x) && !may_leave(&text)
        }
    });
    if !quiet {
        return None;
    }
    path.insert(0, k);
    Some((x, path))
}

/// Scrubs instead the reset `path` leads to within block `s`.
fn scrub_at(s: &mut Stmt, path: &[usize], scrub: &str) {
    let Stmt::Block(list) = s else { return };
    match path {
        [k] => list[*k] = scrubbed(&list[*k], scrub),
        [k, rest @ ..] => scrub_at(&mut list[*k], rest, scrub),
        [] => {}
    }
}

/// The local `s` resets, as `reset` in `lower.rs` writes it: `dz_reset__T(&x)` or
/// `memset(&x, 0, sizeof(T))`.
fn reset_of<'s>(s: &'s Stmt, slot: Option<&str>) -> Option<&'s str> {
    let Stmt::Expr(Expr::Call(f, args)) = s else { return None };
    let arity = match f.as_str() {
        "memset" => 3,
        f if f.starts_with("dz_reset__") => 1,
        _ => return None,
    };
    if args.len() != arity {
        return None;
    }
    local_addr(&args[0], slot)
}

/// The local `s` drops with glue that does nothing on a reset value.
fn drop_of<'s>(s: &'s Stmt, silent: &HashSet<String>, slot: Option<&str>) -> Option<&'s str> {
    let Stmt::Expr(Expr::Call(f, args)) = s else { return None };
    if args.len() != 1 || !silent.contains(f) {
        return None;
    }
    local_addr(&args[0], slot)
}

/// `x` of `&x`, where `x` is a plain C variable; or `slot` itself, the address of the
/// caller's place the body builds its returned local in.
fn local_addr<'e>(e: &'e Expr, slot: Option<&str>) -> Option<&'e str> {
    if let Expr::Raw(x) = e {
        return (slot == Some(x.as_str())).then_some(x.as_str());
    }
    let Expr::Addr(inner) = e else { return None };
    let Expr::Raw(x) = inner.as_ref() else { return None };
    let mut chars = x.chars();
    let first = chars.next()?;
    let ident = (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    (ident && x != "self").then_some(x.as_str())
}

/// The identifiers of C text `text`, leaving out string and character literals, the
/// member names after `.` and `->`, and directives, which are never a local: the word `line`
/// of a `#line` was taken for a use of a parameter of that name (T-1629).
pub(crate) fn idents(text: &str) -> impl Iterator<Item = &str> {
    let b = text.as_bytes();
    let mut i = 0;
    std::iter::from_fn(move || {
        while i < b.len() {
            let c = b[i];
            if c == b'"' || c == b'\'' {
                i += 1;
                while i < b.len() && b[i] != c {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
            } else if c.is_ascii_alphabetic() || c == b'_' {
                let start = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                // What comes before it, but spaces: by bytes, as `trim_end` decoding back
                // through the text was most of the scan (T-0403); a byte beyond ASCII, never
                // in what lowering writes outside a literal, asks `trim_end`.
                let mut j = start;
                while j > 0 && matches!(b[j - 1], b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
                    j -= 1;
                }
                let before = if j > 0 && !b[j - 1].is_ascii() {
                    text[..start].trim_end()
                } else {
                    &text[..j]
                };
                if !before.ends_with('.') && !before.ends_with("->") {
                    return Some(&text[start..i]);
                }
            } else if c == b'#' {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            } else if c.is_ascii_digit() {
                // A number, `1e5` or `UINT64_C(1)`'s argument: its letters are no name.
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
            } else {
                i += 1;
            }
        }
        None
    })
}

fn mentions(text: &str, x: &str) -> bool {
    idents(text).any(|t| t == x)
}

/// Whether C text `text` might leave the list it is in other than by falling through: a
/// `break` or `continue` of a loop or `switch` within it is counted too, which only keeps a
/// reset that could have gone.
fn may_leave(text: &str) -> bool {
    idents(text).any(|t| matches!(t, "return" | "break" | "continue" | "goto"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(f: &str, x: &str) -> Stmt {
        Stmt::Expr(Expr::call(f, vec![Expr::raw(x).addr()]))
    }

    fn silent() -> HashSet<String> {
        ["dz_drop__T".to_owned()].into_iter().collect()
    }

    /// The statements as C, leaving out the scrubs a reset left out became, which are
    /// nothing outside the checking build: what these tests are about is what is left out.
    fn printed(stmts: &[Stmt]) -> String {
        let mut out = String::new();
        print_block(stmts, 0, &mut out);
        out.lines().filter(|l| !l.contains("DZ_SCRUB")).map(|l| format!("{l}\n")).collect()
    }

    /// A parameter `line` that nothing read was not marked unused, and the C compiler warned.
    #[test]
    fn a_directive_names_nothing() {
        let text = "#line 3 \"line.dz\"\n    int32_t n = at.line;\n#line 4\n    use(n, line2);\n";
        assert_eq!(idents(text).collect::<Vec<_>>(), ["int32_t", "n", "at", "use", "n", "line2"]);
    }

    #[test]
    fn a_reset_left_out_becomes_a_scrub() {
        let mut s = vec![
            Stmt::Decl { ty: "T".into(), name: "t_1".into(), init: Some(Expr::raw("x")) },
            call("dz_reset__T", "x"),
            Stmt::Expr(Expr::call("use", vec![Expr::raw("t_1")])),
            call("dz_drop__T", "x"),
            Stmt::Assign { place: Expr::raw("x"), op: "=", value: Expr::raw("t_2") },
        ];
        elide(&mut s, &silent(), None, "DZ_SCRUB_TRACKED");
        let mut out = String::new();
        print_block(&s, 0, &mut out);
        assert_eq!(out, "T t_1 = x;\nDZ_SCRUB_TRACKED(&x, sizeof(*(&x)));\nuse(t_1);\nx = t_2;\n");
        // A scrub is no use of the local: another reset after it is left out as before.
        let mut s = vec![
            call("dz_reset__T", "x"),
            Stmt::Block(vec![Stmt::Expr(Expr::call("DZ_SCRUB", vec![Expr::raw("x").addr()]))]),
            Stmt::Assign { place: Expr::raw("x"), op: "=", value: Expr::raw("t_2") },
        ];
        elide(&mut s, &silent(), None, "DZ_SCRUB");
        assert_eq!(printed(&s), "{\n}\nx = t_2;\n");
    }

    #[test]
    fn a_drop_before_an_assignment_goes_with_the_reset() {
        let mut s = vec![
            Stmt::Decl { ty: "T".into(), name: "t_1".into(), init: Some(Expr::raw("x")) },
            call("dz_reset__T", "x"),
            Stmt::Expr(Expr::call("use", vec![Expr::raw("t_1"), Expr::raw("y.x")])),
            call("dz_drop__T", "x"),
            Stmt::Assign { place: Expr::raw("x"), op: "=", value: Expr::raw("t_2") },
        ];
        elide(&mut s, &silent(), None, "DZ_SCRUB");
        assert_eq!(printed(&s), "T t_1 = x;\nuse(t_1, y.x);\nx = t_2;\n");
    }

    #[test]
    fn the_callers_place_goes_reset_only_until_it_is_assigned() {
        let slot = |x: &str| Stmt::Expr(Expr::call(x, vec![Expr::raw("dz_out")]));
        let mut s = vec![
            Stmt::Decl { ty: "T".into(), name: "t_1".into(), init: Some(Expr::raw("*dz_out")) },
            slot("dz_reset__T"),
            Stmt::Expr(Expr::call("use", vec![Expr::raw("t_1")])),
            slot("dz_drop__T"),
            Stmt::Assign { place: Expr::raw("dz_out").deref(), op: "=", value: Expr::raw("t_2") },
        ];
        elide(&mut s, &silent(), Some("dz_out"), "DZ_SCRUB");
        assert_eq!(printed(&s), "T t_1 = *dz_out;\nuse(t_1);\n*dz_out = t_2;\n");
        // Past a `return` the caller reads it: the reset stays, the silent drop does not.
        let mut s =
            vec![slot("dz_reset__T"), slot("dz_drop__T"), Stmt::Return(Some(Expr::raw("true")))];
        elide(&mut s, &silent(), Some("dz_out"), "DZ_SCRUB");
        assert_eq!(printed(&s), "dz_reset__T(dz_out);\nreturn true;\n");
        // Without the slot, `dz_out` is a pointer like any other.
        let mut s = vec![slot("dz_reset__T"), Stmt::Return(None)];
        let before = printed(&s);
        elide(&mut s, &silent(), None, "DZ_SCRUB");
        assert_eq!(printed(&s), before);
    }

    #[test]
    fn a_parameter_moved_on_ends_with_the_function() {
        let body = || {
            vec![
                Stmt::Decl { ty: "T".into(), name: "t_1".into(), init: Some(Expr::raw("c")) },
                call("dz_reset__T", "c"),
                Stmt::Expr(Expr::call("push", vec![Expr::raw("t_1")])),
                call("dz_drop__T", "c"),
            ]
        };
        let mut s = body();
        elide_body(&mut s, &silent(), &["c".to_owned()], None, "DZ_SCRUB");
        assert_eq!(printed(&s), "T t_1 = c;\npush(t_1);\n");
        // In a nested list, or for a name that is not a parameter, the reset stays.
        let mut s = body();
        elide(&mut s, &silent(), None, "DZ_SCRUB");
        assert_eq!(printed(&s), "T t_1 = c;\ndz_reset__T(&c);\npush(t_1);\n");
    }

    #[test]
    fn a_read_keeps_the_reset_and_the_drop_after_it() {
        let mut s = vec![
            call("dz_reset__T", "x"),
            Stmt::Expr(Expr::call("read", vec![Expr::raw("x").addr()])),
            call("dz_drop__T", "x"),
            Stmt::Return(None),
        ];
        let before = printed(&s);
        elide(&mut s, &silent(), None, "DZ_SCRUB");
        assert_eq!(printed(&s), before);
    }

    #[test]
    fn a_way_out_keeps_the_reset_but_not_the_drop() {
        let mut s = vec![
            call("dz_reset__T", "x"),
            Stmt::If { cond: Expr::raw("c"), then: vec![Stmt::Break], els: Vec::new() },
            call("dz_drop__T", "x"),
            Stmt::Return(Some(Expr::raw("r"))),
        ];
        elide(&mut s, &silent(), None, "DZ_SCRUB");
        assert_eq!(printed(&s), "dz_reset__T(&x);\nif (c) {\n    break;\n}\nreturn r;\n");
    }

    #[test]
    fn a_drop_that_is_not_silent_is_kept() {
        let mut s = vec![call("dz_reset__T", "x"), call("dz_drop__U", "x"), Stmt::Return(None)];
        let before = printed(&s);
        elide(&mut s, &silent(), None, "DZ_SCRUB");
        assert_eq!(printed(&s), before);
    }

    #[test]
    fn the_end_of_the_declaring_block_ends_the_local() {
        let mut s = vec![
            Stmt::Decl { ty: "T".into(), name: "x".into(), init: None },
            call("dz_reset__T", "x"),
            call("dz_drop__T", "x"),
        ];
        elide(&mut s, &silent(), None, "DZ_SCRUB");
        assert_eq!(printed(&s), "T x;\n");
    }

    #[test]
    fn a_reset_that_ends_a_block_counts_after_it() {
        let mut s = vec![
            Stmt::Block(vec![
                Stmt::Decl { ty: "T".into(), name: "t".into(), init: Some(Expr::raw("value")) },
                call("dz_reset__T", "value"),
                Stmt::Assign { place: Expr::raw("*p"), op: "=", value: Expr::raw("t") },
            ]),
            call("dz_drop__T", "value"),
            Stmt::Return(Some(Expr::raw("self"))),
        ];
        elide(&mut s, &silent(), None, "DZ_SCRUB");
        assert_eq!(printed(&s), "{\n    T t = value;\n    *p = t;\n}\nreturn self;\n");
    }

    #[test]
    fn names_in_strings_and_after_members_are_not_the_local() {
        assert!(!mentions("f(\"x\", 'x', a.x, p->x, 1x)", "x"));
        assert!(mentions("f(a, &x)", "x"));
    }
}
