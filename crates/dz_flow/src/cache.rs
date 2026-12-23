//! Each body's ownership findings, kept from one analysis to the next (T-0023).
//!
//! The editor analyses the whole program on every pause in typing, and ownership is most of
//! that: on the roguelike, about a second of a release build's two and a half, spread over
//! some three hundred bodies, of which a keystroke changes one. A body is checked against
//! other functions' signatures alone ([`crate::check_files`]), so what it is told depends on
//! two things only:
//!
//! - **its own text**, from its declaration's first byte to its closing brace;
//! - **the program's interface**: every file's text with the insides of its function bodies
//!   cut out, which holds every signature, type, clause and macro a body can read, plus
//!   whatever the caller adds to the key (the `#if` flags, the headers imported).
//!
//! While the interface is unchanged, a body whose text is unchanged is told what it was told
//! before, moved by however far edits above it in its file moved it. A finding that points
//! outside its own body (a declaration elsewhere, say) cannot be moved that way, so a body
//! with one is not kept and is checked every time; that is a body with an error in it, and
//! there are few of those.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use dz_diag::Diagnostic;
use dz_hir::{Body, BodyOwner, Hir};
use dz_span::{FileId, SourceMap, Span};

/// What [`crate::check_files_cached`] keeps between analyses of one program.
#[derive(Default)]
pub struct BodyCache {
    /// The interface the entries were found under.
    interface: u64,
    entries: HashMap<Key, Vec<Diagnostic>>,
    /// Bodies answered from the cache by the last analysis, and bodies checked: for tests,
    /// and for `--timings`.
    pub reused: usize,
    pub checked: usize,
}

/// A body, by where it is and what it says.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    file: String,
    owner: String,
    text: u64,
}

/// A body's key and where its text starts, or `None` when it has no text of its own to
/// key on (a body the checker made up).
pub(crate) fn key(map: &SourceMap, body: &Body) -> Option<(Key, Span)> {
    let file = map.try_get(body.file)?;
    let extent = extent(body);
    let text = file.text().get(extent.range())?;
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    let key =
        Key { file: file.name().to_owned(), owner: format!("{:?}", body.owner), text: h.finish() };
    Some((key, extent))
}

/// From the declaration to the end of the body.
pub(crate) fn extent(body: &Body) -> Span {
    let root = body.block(body.root).span;
    Span::new(body.span.start.min(root.start) as usize, body.span.end.max(root.end) as usize)
}

/// Every file's text with its functions' bodies cut out, and `salt`, hashed.
///
/// What is cut is the inside of a function's own block, written in the file
/// ([`dz_check::reuse::hash_cut`]): a function a macro wrote keeps the invocation, which
/// also says what its signature is. A constant's or a default's initialiser stays: another
/// body may read its value.
pub(crate) fn interface(hir: &Hir, map: &SourceMap, salt: u64) -> u64 {
    let mut cuts: HashMap<FileId, Vec<Span>> = HashMap::new();
    for (_, body) in hir.bodies() {
        let function = matches!(
            body.owner,
            BodyOwner::Fn(_)
                | BodyOwner::Method { .. }
                | BodyOwner::Ctor { .. }
                | BodyOwner::Copy(_)
                | BodyOwner::Drop(_)
        );
        if function {
            cuts.entry(body.file).or_default().push(body.block(body.root).span);
        }
    }
    dz_check::reuse::hash_cut(map, cuts, salt)
}

impl BodyCache {
    /// Start an analysis under `interface`: what was found under another is dropped.
    pub(crate) fn begin(&mut self, interface: u64) {
        if self.interface != interface {
            self.entries.clear();
            self.interface = interface;
        }
        self.reused = 0;
        self.checked = 0;
    }

    /// What `key`'s body was told before, moved to where it now starts, in `file`.
    pub(crate) fn get(&self, key: &Key, file: FileId, start: u32) -> Option<Vec<Diagnostic>> {
        let found = self.entries.get(key)?;
        Some(found.iter().map(|d| d.relocated(file, |s| shift(s, start, 0))).collect())
    }

    /// Keep what `key`'s body, starting at `extent`, was told, unless some of it lies
    /// outside the body and so could not be moved with it.
    pub(crate) fn kept(
        next: &mut HashMap<Key, Vec<Diagnostic>>,
        key: Key,
        file: FileId,
        extent: Span,
        found: &[Diagnostic],
    ) {
        let inside =
            |f: FileId, s: Span| f == file && extent.start <= s.start && s.end <= extent.end;
        if found.iter().all(|d| d.places().all(|(f, s)| inside(f, s))) {
            let relative =
                found.iter().map(|d| d.relocated(file, |s| shift(s, 0, extent.start))).collect();
            next.insert(key, relative);
        }
    }

    pub(crate) fn replace(&mut self, next: HashMap<Key, Vec<Diagnostic>>) {
        self.entries = next;
    }
}

/// `s`, `add` bytes further on and `sub` back.
fn shift(s: Span, add: u32, sub: u32) -> Span {
    Span::new((s.start + add - sub) as usize, (s.end + add - sub) as usize)
}
