//! An edit inside a body puts its texts into the last build's files (T-0424).
//!
//! Putting the files together reads the whole program's pieces: what the store keeps of the
//! modules not lowered (`Pieces::kept`), which instances each file owns, what each file
//! declares, copies and defines. Most edits change none of that. They are inside bodies: every
//! piece lowered keeps its name and the names it reaches, and only its texts change, a
//! function's definition, a location's line and column, a literal. Every decision
//! `pieces::assemble` makes reads a piece's **shape** alone (its words, its prototype, its
//! flags; a type, a table or a native whole), and its texts only to put them in the files. So
//! when what was lowered has the shape it had at the last build, the files are the last
//! build's with the new texts in place of the old.
//!
//! That holds only if the store's pieces are what `kept` would keep of them again: `kept` is
//! reachability, and a piece reached at the last build only through a lowered piece's old
//! shape would be dropped now. A build records that its pieces are **closed** when what it
//! lowered had the shape the store's pieces of the same names had: `kept` then reached, in the
//! merged pieces, everything it reached in the store's. A build that puts only texts in leaves
//! the pieces as closed as they were.
//!
//! **The layout** is written beside the store by every build that lowered only some modules
//! from closed pieces: the modules it lowered, a hash of what else the files are made of (the
//! modules' order, the headers, the program's statics and entry: `Lowered::context`), the
//! files with their size and time once written, and where each piece lowered put its texts.
//! A build that lowers the same modules, from the same context, to pieces of the same shapes
//! as the store's of the last build, finds each changed text in each file the layout says holds
//! it, once, and puts the new one in. Anything else, and the files are put together whole.
//!
//! `DZ_INCREMENTAL=verify` puts the files together whole as well and fails a build whose
//! spliced files differ (`dz`'s `cbuild::write`), which is how the edit corpus holds this.

use std::fmt::Write;

use crate::fast::FastSet;
use crate::idents;
use crate::pieces::{FnPiece, Helper, Pieces, Text};

/// The words of `text` that can name a piece: not those that start with a digit, a number's.
pub(crate) fn names(text: &str) -> impl Iterator<Item = &str> {
    idents(text).filter(|w| !w.as_bytes()[0].is_ascii_digit())
}

/// What the next build needs to put only its texts into this build's files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    /// The modules lowered, as their files' stems, sorted.
    pub stems: Vec<String>,
    pub context: u64,
    /// The pieces were closed under `kept` (always so in a layout that is written).
    pub closed: bool,
    /// A hash of the `#line` renames the files were written with (set by `dz`).
    pub renames: u64,
    /// Every file, with its size and modification time once written (set by `dz`).
    pub files: Vec<(String, u64, u128)>,
    pub sources: Vec<String>,
    /// Each piece lowered, which of its texts, and the file, by index, that holds it.
    pub places: Vec<(String, Text, usize)>,
}

const FORMAT: &str = "dz layout 1";

impl Layout {
    pub fn to_text(&self) -> String {
        let mut out = format!("{FORMAT}\nstems {}\n", self.stems.join(" "));
        let _ = writeln!(
            out,
            "context {}\nclosed {}\nrenames {}",
            self.context, self.closed, self.renames
        );
        for (n, len, time) in &self.files {
            let _ = writeln!(out, "file {n} {len} {time}");
        }
        for s in &self.sources {
            let _ = writeln!(out, "source {s}");
        }
        for (n, t, f) in &self.places {
            let t = match t {
                Text::Def => 'd',
                Text::Copy => 'c',
                Text::String => 's',
                Text::Location => 'l',
            };
            let _ = writeln!(out, "place {n} {t} {f}");
        }
        out
    }

    /// What [`Layout::to_text`] wrote; `None` for anything else.
    pub fn from_text(text: &str) -> Option<Layout> {
        let mut lines = text.lines();
        if lines.next()? != FORMAT {
            return None;
        }
        let mut layout = Layout::default();
        for line in lines {
            let (kind, rest) = line.split_once(' ').unwrap_or((line, ""));
            let mut words = rest.split(' ');
            let mut word = || words.next();
            match kind {
                "stems" => {
                    layout.stems =
                        rest.split(' ').filter(|s| !s.is_empty()).map(str::to_owned).collect()
                }
                "context" => layout.context = rest.parse().ok()?,
                "closed" => layout.closed = rest.parse().ok()?,
                "renames" => layout.renames = rest.parse().ok()?,
                "file" => {
                    let (n, len, time) = (word()?, word()?.parse().ok()?, word()?.parse().ok()?);
                    layout.files.push((n.to_owned(), len, time));
                }
                "source" => layout.sources.push(rest.to_owned()),
                "place" => {
                    let n = word()?;
                    let t = match word()? {
                        "d" => Text::Def,
                        "c" => Text::Copy,
                        "s" => Text::String,
                        "l" => Text::Location,
                        _ => return None,
                    };
                    let f: usize = word()?.parse().ok()?;
                    if f >= layout.files.len() {
                        return None;
                    }
                    layout.places.push((n.to_owned(), t, f));
                }
                _ => return None,
            }
        }
        Some(layout)
    }
}

/// The names of `new`'s pieces whose texts differ from `old`'s, if each has the shape its
/// namesake in `old` has; `None` if one has another shape or no namesake, or, `exact`, if
/// `old` has a piece `new` has not.
pub(crate) fn changed_texts<'n>(
    old: &Pieces,
    new: &'n Pieces,
    exact: bool,
) -> Option<Vec<&'n str>> {
    let mut changed = Vec::new();
    fn each<'n, V>(
        old: &std::collections::BTreeMap<String, V>,
        new: &'n std::collections::BTreeMap<String, V>,
        exact: bool,
        changed: &mut Vec<&'n str>,
        same: impl Fn(&V, &V) -> Option<bool>,
    ) -> Option<()> {
        if exact && old.len() != new.len() {
            return None;
        }
        for (n, v) in new {
            // `Some(true)`: the same, texts too; `Some(false)`: the same shape, other texts.
            if !same(old.get(n)?, v)? {
                changed.push(n.as_str());
            }
        }
        Some(())
    }
    fn whole<V: PartialEq>(a: &V, b: &V) -> Option<bool> {
        (a == b).then_some(true)
    }
    each(&old.fns, &new.fns, exact, &mut changed, |a: &FnPiece, b| {
        let shape = a.module == b.module
            && a.instance == b.instance
            && a.inline == b.inline
            && a.proto == b.proto
            && a.words == b.words;
        shape.then_some(a.def == b.def)
    })?;
    each(&old.helpers, &new.helpers, exact, &mut changed, |a: &Helper, b| {
        let copy = |h: &Helper| h.copied.then(|| crate::pieces::helper_copy(h).0);
        let shape = a.proto == b.proto
            && a.copied == b.copied
            && a.words == b.words
            && a.def.is_empty() == b.def.is_empty()
            && copy(a) == copy(b);
        shape.then_some(a.def == b.def)
    })?;
    each(&old.tables, &new.tables, exact, &mut changed, whole)?;
    each(&old.natives, &new.natives, exact, &mut changed, whole)?;
    each(&old.types, &new.types, exact, &mut changed, whole)?;
    each(&old.hot, &new.hot, exact, &mut changed, whole)?;
    // A literal's and a location's words are what they name: types, and a location its
    // file's literal.
    fn words(s: &str) -> Vec<&str> {
        let mut w: Vec<&str> = names(s).collect::<FastSet<&str>>().into_iter().collect();
        w.sort_unstable();
        w
    }
    let line = |a: &String, b: &String| (words(a) == words(b)).then_some(a == b);
    each(&old.strings, &new.strings, exact, &mut changed, line)?;
    each(&old.locations, &new.locations, exact, &mut changed, line)?;
    Some(changed)
}

/// The files of `layout` with the texts of `new`'s pieces in place of `earlier`'s, those it
/// changed alone, renamed: by the index of each in `layout.files`. `None` if `new` has not the
/// shape of `earlier`, or a changed text is in the glue, or is not in a file once.
pub(crate) fn splice(
    layout: &Layout,
    earlier: &Pieces,
    new: &Pieces,
    read: &dyn Fn(&str) -> Option<String>,
    rename: &dyn Fn(&str) -> String,
) -> Option<Vec<(usize, String)>> {
    let changed: FastSet<&str> = changed_texts(earlier, new, true)?.into_iter().collect();
    // Each file's changes: the text there now, and what takes its place.
    let mut by_file: std::collections::BTreeMap<usize, Vec<(String, String)>> = Default::default();
    for (n, t, f) in layout.places.iter().filter(|(n, _, _)| changed.contains(n.as_str())) {
        if layout.files[*f].0 == "dz_glue.c" {
            return None;
        }
        let (was, now) = (earlier.text(*t, n)?, new.text(*t, n)?);
        if was != now {
            by_file.entry(*f).or_default().push((rename(&was), rename(&now)));
        }
    }
    let mut out = Vec::new();
    for (f, changes) in by_file {
        let text = read(&layout.files[f].0)?;
        let mut at: Vec<(usize, usize, &str)> = Vec::new();
        for (was, now) in &changes {
            let i = text.find(was.as_str())?;
            if text[i + was.len()..].contains(was.as_str()) {
                return None;
            }
            at.push((i, i + was.len(), now));
        }
        at.sort_unstable();
        if at.windows(2).any(|w| w[0].1 > w[1].0) {
            return None;
        }
        let mut spliced = String::with_capacity(text.len());
        let mut copied = 0;
        for (start, end, now) in at {
            spliced.push_str(&text[copied..start]);
            spliced.push_str(now);
            copied = end;
        }
        spliced.push_str(&text[copied..]);
        out.push((f, spliced));
    }
    Some(out)
}
