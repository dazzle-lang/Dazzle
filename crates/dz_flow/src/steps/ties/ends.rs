//! What an event ends (spec §6.7, "What kills what"): the one place where two paths are compared.
//!
//! An event is at a path, `q`, and says what happens there ([`Kind`]). A view is of what is at
//! another, `p`. [`meet`] walks the two together and says how they lie; [`ends`] is a table over
//! that and the kind. A step that may be the same step is the same.

use super::place::{Hop, Root};
use crate::steps::{Element, End};

/// What happens at a path.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Kind {
    /// It is moved, dropped, or its storage goes: everything there and under it ends.
    Gone,
    /// Another value is written over it: what the old one owned ends, and what was in a payload.
    /// Its own bytes stay.
    Written,
    /// C's code may have written it, where it is: the same, but that an object of C++'s is still
    /// the one it was, so its own bytes stay too.
    Changed,
    /// The memory it is, one a tie names, is let go or moved: what is in its own bytes ends, and
    /// what they own behind a pointer of its own stays where it is.
    Memory,
}

/// How a view's path lies from an event's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lie<'p> {
    /// Beside it: two steps on the way are known to differ.
    Apart,
    /// The event is somewhere under what is viewed.
    Above,
    /// At the event's place, or under it by these steps.
    Under(&'p [Hop]),
    /// One of them is somewhere no step says. From where they part, the view's path has these.
    Perhaps(&'p [Hop]),
}

pub type PathRef<'p> = (Root, &'p [Hop]);

/// How `p` lies from `q`.
pub fn meet<'p>(q: PathRef<'_>, p: PathRef<'p>) -> Lie<'p> {
    if q.0 != p.0 {
        return Lie::Apart;
    }
    let (q, p) = (q.1, p.1);
    let mut i = 0;
    loop {
        match (q.get(i), p.get(i)) {
            (None, _) => return Lie::Under(&p[i..]),
            (Some(_), None) => return Lie::Above,
            (Some(a), Some(b)) => match same(a, b) {
                Same::Yes => i += 1,
                Same::No => return Lie::Apart,
                Same::Unknown => {
                    // A view in a place's own bytes is in none of the memory that place owns, so
                    // what happens there happens under it.
                    if matches!(b, Hop::Within(_))
                        && i + 1 == p.len()
                        && q[i..].iter().any(Hop::is_let_go)
                    {
                        return Lie::Above;
                    }
                    return Lie::Perhaps(&p[i..]);
                }
            },
        }
    }
}

enum Same {
    /// Or it may be.
    Yes,
    No,
    /// They are of two shapes, and one may hold the other or share its bytes.
    Unknown,
}

fn same(a: &Hop, b: &Hop) -> Same {
    use Hop as H;
    let known = |apart: bool| if apart { Same::No } else { Same::Yes };
    match (a, b) {
        // One number is one place, until it is given again; and 0 is any.
        (H::Under(n), H::Under(m)) | (H::Within(n), H::Within(m)) if n == m && *n != 0 => Same::Yes,
        (H::Under(_) | H::Within(_), _) | (_, H::Under(_) | H::Within(_)) => Same::Unknown,
        (H::Field(x), H::Field(y)) => known(x != y),
        (H::Overlaid(x), H::Overlaid(y)) if x == y => Same::Yes,
        // They share their bytes.
        (H::Overlaid(_), H::Overlaid(_)) => Same::Unknown,
        (H::Field(_), H::Overlaid(_)) | (H::Overlaid(_), H::Field(_)) => Same::No,
        (H::AnyField, H::Field(_) | H::Overlaid(_) | H::AnyField)
        | (H::Field(_) | H::Overlaid(_), H::AnyField) => Same::Yes,
        (H::Part(x), H::Part(y)) => known(x != y),
        (H::AnyPart, H::AnyPart | H::Part(_) | H::Parts(..))
        | (H::Part(_) | H::Parts(..), H::AnyPart) => Same::Yes,
        (H::Parts(from, _), H::Part(i)) | (H::Part(i), H::Parts(from, _)) => {
            known(matches!(from, End::Front(f) if i < f))
        }
        (H::Parts(..), H::Parts(..)) => Same::Yes,
        (H::Element(x), H::Element(y)) => known(elements_apart(x, y)),
        (H::Element(_) | H::Range, H::Range) | (H::Range, H::Element(_)) => Same::Yes,
        (H::Key(x, true), H::Key(y, true)) => known(x != y),
        (H::Key(..), H::Key(..)) => Same::Yes,
        (H::Key(..), H::Element(_) | H::Range) | (H::Element(_) | H::Range, H::Key(..)) => {
            Same::Yes
        }
        (H::Payload(x), H::Payload(y)) if x == y => Same::Yes,
        (H::Some, H::Some)
        | (H::Ok, H::Ok)
        | (H::Error, H::Error)
        | (H::Owned, H::Owned)
        | (H::Inline, H::Inline)
        | (H::Object, H::Object) => Same::Yes,
        (
            H::Field(_)
            | H::Overlaid(_)
            | H::AnyField
            | H::Part(_)
            | H::Parts(..)
            | H::AnyPart
            | H::Element(_)
            | H::Key(..)
            | H::Range
            | H::Payload(_)
            | H::Some
            | H::Ok
            | H::Error
            | H::Owned
            | H::Inline
            | H::Object,
            _,
        ) => Same::Unknown,
    }
}

/// Two elements known apart: two literals that differ, or one unchanging name plus two numbers
/// that differ, whatever the width that the sum wraps at (spec §5.1).
fn elements_apart(x: &Element, y: &Element) -> bool {
    match (x, y) {
        (Element::Literal(a), Element::Literal(b)) => a != b,
        (Element::Name { name: a, plus: i }, Element::Name { name: b, plus: j }) => {
            a == b && (i - j) % 256 != 0
        }
        (Element::Any | Element::Literal(_) | Element::Name { .. }, _) => false,
    }
}

/// Whether the event `kind` at `q` ends a view of what is at `p`.
pub fn ends(kind: Kind, q: PathRef<'_>, p: PathRef<'_>) -> bool {
    let lie = meet(q, p);
    match (kind, lie) {
        (_, Lie::Apart | Lie::Above) => false,
        (Kind::Gone, Lie::Under(_) | Lie::Perhaps(_)) => true,
        // What the old value owned, or what was in a payload; and what may be either.
        (Kind::Written, Lie::Under(rest) | Lie::Perhaps(rest)) => {
            rest.iter().any(|h| h.is_let_go() || matches!(h, Hop::Under(_)))
        }
        (Kind::Changed, Lie::Under(rest) | Lie::Perhaps(rest)) => {
            rest.iter().any(|h| h.is_let_go() && *h != Hop::Object || matches!(h, Hop::Under(_)))
        }
        (Kind::Memory, Lie::Under(rest)) => !rest.contains(&Hop::Owned),
        (Kind::Memory, Lie::Perhaps(_)) => true,
    }
}

/// Whether the event ends the right to what the view struct with a `drop` at `p` lent: it is
/// dropped, moved, or written over there or above.
pub fn ends_lender(q: PathRef<'_>, p: PathRef<'_>) -> bool {
    matches!(meet(q, p), Lie::Under(_) | Lie::Perhaps(_))
}

#[cfg(test)]
mod tests {
    use super::super::place::Place;
    use super::*;
    use crate::steps::NameId;

    /// `x.f^[0]~/?1`: a name, then steps. `^` goes into owned memory, `~` into text kept in place,
    /// `<0>` into a payload, `/?n` somewhere under, `/.n` somewhere in the bytes.
    fn path(s: &str) -> (Root, Vec<Hop>) {
        let root = match s.as_bytes()[0] {
            b'x' => Root::Name(NameId(0)),
            b'y' => Root::Name(NameId(1)),
            b'c' => Root::Caller(Place(9)),
            other => panic!("{other}"),
        };
        let mut hops = Vec::new();
        let mut rest = &s[1..];
        while !rest.is_empty() {
            let stop = |from: usize, chars: &[char]| {
                rest[from..].find(chars).map_or(rest.len(), |i| i + from)
            };
            let (hop, used) = match rest.as_bytes()[0] {
                b'.' => {
                    let end = stop(1, &['.', '^', '[', '~', '<', '/', '!']);
                    let hop = match &rest[1..end] {
                        "?" => Hop::AnyField,
                        n if n.parse::<usize>().is_ok() => Hop::Part(n.parse().unwrap()),
                        n => match n.strip_prefix('u') {
                            Some(m) => Hop::Overlaid(m.into()),
                            None => Hop::Field(n.into()),
                        },
                    };
                    (hop, end)
                }
                b'^' => (Hop::Owned, 1),
                b'~' => (Hop::Inline, 1),
                b'!' => (Hop::Object, 1),
                b'[' => {
                    let end = rest.find(']').unwrap();
                    let hop = match &rest[1..end] {
                        "_" => Hop::Element(Element::Any),
                        ".." => Hop::Range,
                        n => match n.strip_prefix('i') {
                            Some(plus) => Hop::Element(Element::Name {
                                name: NameId(7),
                                plus: plus.parse().unwrap_or(0),
                            }),
                            None => Hop::Element(Element::Literal(n.parse().unwrap())),
                        },
                    };
                    (hop, end + 1)
                }
                b'<' => {
                    let end = rest.find('>').unwrap();
                    let hop = match &rest[1..end] {
                        "some" => Hop::Some,
                        n => Hop::Payload(n.parse().unwrap()),
                    };
                    (hop, end + 1)
                }
                b'/' => {
                    let end = stop(2, &['.', '^', '[', '~', '<', '/', '!']);
                    let n = rest[2..end].parse().unwrap();
                    (if rest.as_bytes()[1] == b'?' { Hop::Under(n) } else { Hop::Within(n) }, end)
                }
                _ => panic!("{rest}"),
            };
            hops.push(hop);
            rest = &rest[used..];
        }
        (root, hops)
    }

    use Kind::{Changed, Gone, Memory, Written};

    /// The spec's rules as rows: the event, the view, whether the view ends, and the rule.
    #[rustfmt::skip]
    const TABLE: &[(Kind, &str, &str, bool, &str)] = &[
        // "Moving or dropping a place kills every tie under it, inline storage included."
        (Gone, "x", "x", true, "a dropped name"),
        (Gone, "x", "x.a.b", true, "a field of it, inline"),
        (Gone, "x", "x.items^[0]", true, "what it owned"),
        (Gone, "x.a", "x.b", false, "another field"),
        (Gone, "x.a", "x", false, "what holds it"),
        (Gone, "x", "y", false, "another name"),
        (Gone, "x", "c", false, "what the caller gave"),
        // "Writing a place kills what the old value owned, and its payload." Not its bytes.
        (Written, "x.at", "x.at.x", false, "body.at = Vec2{…} leaves &body.at.x"),
        (Written, "x.at", "x.at", false, "the place itself is written where it is"),
        (Written, "x.name", "x.name.m_store~", true, "body.name = … frees its text"),
        (Written, "x.items", "x.items.m_data^[0]", true, "a list's array"),
        (Written, "x", "x.items.m_data^[0]", true, "written over above"),
        (Written, "x", "x<some>", true, "an optional's payload, as the variant may change"),
        (Written, "x", "x<0>.f", true, "a union's payload"),
        (Written, "x", "x.ua", true, "a member of a C union, which another may take over"),
        (Written, "x<some>", "x<some>", false, "writing the payload itself leaves a reference to it"),
        (Written, "x<some>", "x<some><some>", true, "a reference into a payload further in"),
        (Written, "x<some>", "x<some>.m_data^[0]", true, "what the old payload owned"),
        (Written, "x<some>", "x", false, "the optional itself"),
        // "A kill through `xs[i]` is a kill through `xs[j]`", unless known apart.
        (Written, "x^[_]", "x^[0].m_store~", true, "any element is this one"),
        (Written, "x^[0]", "x^[1].m_store~", false, "two literals"),
        (Written, "x^[0]", "x^[0].m_store~", true, "one literal"),
        (Written, "x^[i0]", "x^[i1].m_store~", false, "one name, two numbers"),
        (Written, "x^[i0]", "x^[i0].m_store~", true, "one name"),
        (Written, "x^[i0]", "x^[0].m_store~", true, "a name may be any number"),
        (Written, "x^[0]", "x^[..]", false, "a slice of the elements, whose bytes stay"),
        (Gone, "x^[0]", "x^[..]", true, "a slice of the elements, one of which is gone"),
        // "A view inside an element dies with the array"; what it owns behind a pointer stays.
        (Memory, "x.m_data^", "x.m_data^[0]", true, "an element, as the list grows"),
        (Memory, "x.m_data^", "x.m_data^[_].name", true, "&list[i].name"),
        (Memory, "x.m_data^", "x.m_data^[_].m_store~", true, "list[i].as_str(), a short text in place"),
        (Memory, "x.m_data^", "x.m_data^[_].m_data^[_]", false, "a view into one inner list"),
        (Memory, "x.m_data^", "x.m_data^[..]", true, "a slice of it"),
        (Memory, "x.m_data^", "x", false, "the list itself"),
        (Memory, "x.m_data^", "x.m_len", false, "another field"),
        (Memory, "x.m_store~", "x.m_store~", true, "push_str may move a text"),
        (Memory, "x.a^", "x.b^[0]", false, "another array of the same struct"),
        // "ended by a kill of its place, or of anything holding it, not by one strictly inside it".
        (Memory, "x.hero.pack.m_data^", "x.hero", false, "h.pack.push(5) leaves h"),
        (Written, "x.hero.pack", "x.hero", false, "so does a new pack"),
        // "Its caller cannot tell where, so takes it as anywhere": a result of another type.
        (Memory, "x.pack.m_data^", "x/.1", false, "in a place's own bytes, so in no array of it"),
        (Memory, "x.m_data^", "x.m_data^[_]/.1", true, "in the bytes of an element that moved"),
        (Written, "x", "x/.1", false, "in the bytes, which are written where they are"),
        (Written, "x<some>", "x/.1", false, "in the bytes, so in no payload"),
        (Gone, "x.pack", "x/.1", true, "may be that field"),
        // `@*`: "a change made through such a result is a change anywhere under the place".
        (Memory, "x.pack.m_data^", "x/?1", true, "may be in that array"),
        (Written, "x.name", "x/?1", true, "may be in that text"),
        (Memory, "x/?1.m_data^", "x.pack.m_data^[0]", true, "a list somewhere in x is any"),
        (Memory, "x/?1.m_data^", "x.pack.m_data^[0].m_data^[0]", true, "at any depth"),
        (Memory, "x/?1.m_data^", "y.m_data^[0]", false, "but only in x"),
        // One number is one place: what is done through a reference does not end the reference.
        (Memory, "x/?1.m_data^", "x/?1", false, "l.push(1), l a list somewhere in x"),
        (Memory, "x/?1.m_data^", "x/?2", true, "another reference somewhere in x"),
        (Memory, "x/?1.m_data^", "x/?1.m_data^[0]", true, "an element of l"),
        (Memory, "x/?0.m_data^", "x/?0", true, "two that may be any"),
        (Written, "x/?1", "x/?1", false, "writing over what it refers to"),
        // "An object of C++'s is kept where C++ made it" (§15.2): another written over it is elsewhere.
        (Written, "x", "x.n!", true, "t = c::Node() ends &t.n"),
        (Written, "x", "x", false, "and leaves a reference to the object, which finds the new one"),
        (Changed, "x", "x.n!", false, "t.grow() leaves &t.n"),
        (Changed, "x", "x/?1", true, "and ends t.at(), which may be in what it owns"),
        (Changed, "x", "x.uflag", true, "C may give a tagged union another member"),
        (Changed, "x", "x.n", false, "and a field of a struct is where it was"),
        // Steps of two shapes, or that name no one step.
        (Written, "x.?", "x.a.m_store~", true, "a #for's field is any"),
        (Gone, "x.0", "x.1", false, "two parts of a tuple"),
        (Gone, "x<0>", "x<1>", true, "two variants share their bytes"),
        (Gone, "x.ua", "x.ub", true, "two members of a C union share theirs"),
        (Gone, "x.a", "x.ub", false, "a field beside the union"),
    ];

    #[test]
    fn what_ends_what() {
        let mut wrong = Vec::new();
        for (kind, q, p, want, rule) in TABLE {
            let ((qr, q_hops), (pr, p_hops)) = (path(q), path(p));
            let got = ends(*kind, (qr, &q_hops), (pr, &p_hops));
            if got != *want {
                wrong.push(format!("{kind:?} at {q}, a view of {p}: {got}. {rule}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn what_a_guard_lent_ends_with_it() {
        #[rustfmt::skip]
        let rows = [
            ("x", "x", true, "the guard itself"),
            ("x", "x^[0]", true, "what holds it"),
            ("x^[_]", "x^[0]", true, "one of a list of them"),
            ("x.pixels", "x", false, "a change to a part of it"),
            ("y", "x", false, "another"),
        ];
        for (q, p, want, rule) in rows {
            let ((qr, q), (pr, p)) = (path(q), path(p));
            assert_eq!(ends_lender((qr, &q), (pr, &p)), want, "{rule}");
        }
    }
}
