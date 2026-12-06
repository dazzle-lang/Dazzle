//! Each function body's checked tree and findings, kept from one analysis to the next
//! (T-0023, stage 2).
//!
//! The editor checks the whole program on every pause in typing, and a keystroke changes
//! one body. Checking a body reads the signatures, which the first three passes build, and
//! writes three things: its own HIR body, its diagnostics, and the `T?`s written in it,
//! which [`crate::Ctx::refuse_optional_nullables`] checks once every `impl` is known. So
//! while the program's **interface** is unchanged (every file's text with the insides of
//! its function bodies cut out, plus what the caller salts it with), a body whose own text
//! is unchanged would be checked into the same three things, at the same offsets from its
//! start. Those are kept, and put back where its text now is instead of checking it.
//!
//! Its symbols, implementations and generic parameters are numbered by the passes before,
//! which read the interface alone, so they mean in the kept tree what they meant when it
//! was built. A body that points anywhere outside its own text — a diagnostic naming a
//! declaration, say — cannot be moved with it, so it is not kept and is checked every time.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use dz_ast::{FnDecl, Item, ItemKind, Member, MemberKind};
use dz_diag::Diagnostic;
use dz_hir::ty::Ty;
use dz_hir::{Body, BodyOwner};
use dz_project::ModuleId;
use dz_resolve::ParsedFile;
use dz_span::{FileId, SourceMap, Span};

/// What [`crate::check_from_reusing`] keeps between analyses of one program.
#[derive(Default)]
pub struct BodyReuse {
    interface: u64,
    entries: HashMap<Key, Kept>,
    /// Bodies the last check put back, and bodies it checked: for tests and timings.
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

/// What checking a body made, with every span counted from the start of its text.
struct Kept {
    body: Body,
    diags: Vec<Diagnostic>,
    optionals: Vec<(Span, Ty)>,
}

/// What checking a body makes, where it now is: its tree, its diagnostics, and the `T?`s
/// written in it.
pub(crate) type Made = (Body, Vec<Diagnostic>, Vec<(FileId, Span, Ty)>);

/// One check's use of a [`BodyReuse`]: what the last one kept, and what this one keeps.
pub(crate) struct Session {
    old: HashMap<Key, Kept>,
    new: HashMap<Key, Kept>,
    reused: usize,
    checked: usize,
}

impl BodyReuse {
    pub(crate) fn begin(&mut self, interface: u64) -> Session {
        if self.interface != interface {
            self.entries.clear();
            self.interface = interface;
        }
        let old = std::mem::take(&mut self.entries);
        Session { old, new: HashMap::new(), reused: 0, checked: 0 }
    }

    /// The interface the last check found, salt included: what any other cache of the
    /// program's analysis that reads only the interface and `std` can be keyed on.
    pub fn interface(&self) -> u64 {
        self.interface
    }

    pub(crate) fn end(&mut self, s: Session) {
        self.entries = s.new;
        self.reused = s.reused;
        self.checked = s.checked;
    }
}

/// A function's key, and the extent of its text: from its declaration to its closing
/// brace. `None` for one with no body.
pub(crate) fn key(
    map: &SourceMap,
    file: FileId,
    owner: &BodyOwner,
    f: &FnDecl,
) -> Option<(Key, Span)> {
    f.body.as_ref()?;
    let source = map.try_get(file)?;
    let text = source.text().get(f.span.range())?;
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    let key = Key { file: source.name().to_owned(), owner: format!("{owner:?}"), text: h.finish() };
    Some((key, f.span))
}

impl Session {
    /// Put back what checking `key`'s body made, moved to `extent`, if it was kept.
    pub(crate) fn reuse(&mut self, key: &Key, file: FileId, extent: Span) -> Option<Made> {
        let kept = self.old.remove(key)?;
        let at = |s: Span| shift(s, extent.start, 0);
        let mut body = kept.body.clone();
        body.relocate(file, at);
        let diags = kept.diags.iter().map(|d| d.relocated(file, at)).collect();
        let optionals = kept.optionals.iter().map(|(s, t)| (file, at(*s), t.clone())).collect();
        self.reused += 1;
        self.new.insert(key.clone(), kept);
        Some((body, diags, optionals))
    }

    /// Keep what checking `key`'s body at `extent` in `file` made, unless some of it points
    /// outside that text and so could not be moved with it.
    pub(crate) fn keep(
        &mut self,
        key: Key,
        file: FileId,
        extent: Span,
        body: &Body,
        diags: &[Diagnostic],
        optionals: &[(FileId, Span, Ty)],
    ) {
        self.checked += 1;
        let within = |s: Span| extent.start <= s.start && s.end <= extent.end;
        let movable = body.file == file
            && body.spans().all(within)
            && diags.iter().all(|d| d.places().all(|(f, s)| f == file && within(s)))
            && optionals.iter().all(|(f, s, _)| *f == file && within(*s));
        if !movable {
            return;
        }
        let back = |s: Span| shift(s, 0, extent.start);
        let mut body = body.clone();
        body.relocate(file, back);
        let diags = diags.iter().map(|d| d.relocated(file, back)).collect();
        let optionals = optionals.iter().map(|(_, s, t)| (back(*s), t.clone())).collect();
        self.new.insert(key, Kept { body, diags, optionals });
    }
}

/// `s`, `add` bytes further on and `sub` back.
fn shift(s: Span, add: u32, sub: u32) -> Span {
    Span::new((s.start + add - sub) as usize, (s.end + add - sub) as usize)
}

/// Every file's text with the insides of its functions' bodies cut out, and `salt`, hashed:
/// everything a body's check reads but its own text.
///
/// Only a block written in the file is cut, one whose text starts with `{`. A function a
/// macro wrote has the invocation as its body's place, and the invocation also says what
/// its signature is, so it stays.
pub(crate) fn interface(
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    map: &SourceMap,
    salt: u64,
) -> u64 {
    let mut cuts: HashMap<FileId, Vec<Span>> = HashMap::new();
    for parsed in files.values() {
        for pf in parsed {
            for item in &pf.ast.items {
                bodies_of(item, &mut |f| {
                    if let Some(b) = &f.body {
                        cuts.entry(pf.file).or_default().push(b.span);
                    }
                });
            }
        }
    }
    hash_cut(map, cuts, salt)
}

/// `map`'s files, each with `cuts` left out where the cut is a written block, and `salt`.
///
/// Hashed as tokens, not text, so what changes no declaration changes nothing: a blank
/// line, a comment, a doc comment, indentation (T-0023). A newline is a token, since it
/// ends a statement, so a run of them counts as one. Nothing kept depends on where the
/// interface's text lies: a kept body points only inside its own text, and is moved with
/// it. `std`'s files are compiled into the compiler, so their names stand for their text;
/// manifests are short, and are hashed as text; imported headers are left to the salt, which
/// names each one.
///
/// Each file's tokens are hashed once per text and cuts on a thread, and that hash kept: a
/// keystroke changes one file, and both editor caches ask, so lexing every file twice was
/// about a seventh of a keystroke on the roguelike (T-0023).
pub fn hash_cut(map: &SourceMap, mut cuts: HashMap<FileId, Vec<Span>>, salt: u64) -> u64 {
    let mut h = DefaultHasher::new();
    salt.hash(&mut h);
    for file in map.iter() {
        let name = file.name();
        name.hash(&mut h);
        let text = file.text();
        // An imported C or C++ header is in the key already, through the salt: each
        // `Header` is made anew when one of its files changes on disk. Hashing its text too
        // would read megabytes on every keystroke (SDL3's are 3 MB), and lexing it as Dazzle
        // would cost tens of milliseconds.
        if !name.ends_with(".dz") && !name.ends_with(".toml") && !name.ends_with(".lock") {
            continue;
        }
        if name.starts_with("<std>") {
            continue;
        }
        if !name.ends_with(".dz") {
            text.hash(&mut h);
            continue;
        }
        let mut spans: Vec<(u32, u32)> = cuts
            .remove(&file.id())
            .unwrap_or_default()
            .into_iter()
            .filter(|s| text.get(s.range()).is_some_and(|t| t.starts_with('{')))
            .map(|s| (s.start, s.end))
            .collect();
        spans.sort_unstable();
        let mut th = DefaultHasher::new();
        text.hash(&mut th);
        let key = (th.finish(), spans);
        let kept = TOKENS_HASHED.with_borrow(|kept| kept.get(&key).copied());
        let digest = kept.unwrap_or_else(|| {
            let digest = hash_tokens(file.id(), text, &key.1);
            TOKENS_HASHED.with_borrow_mut(|kept| {
                if kept.len() >= TOKENS_HASHED_KEPT {
                    kept.clear();
                }
                kept.insert(key, digest);
            });
            digest
        });
        digest.hash(&mut h);
    }
    h.finish()
}

/// How many files' token hashes a thread keeps before it starts again: the editor's
/// project is a few hundred files at most, a test thread analyses thousands.
const TOKENS_HASHED_KEPT: usize = 4096;

/// A file's text's hash and the cuts in it, sorted.
type TokensKey = (u64, Vec<(u32, u32)>);

thread_local! {
    /// [`hash_tokens`] of a file, by its text's hash and its cuts.
    static TOKENS_HASHED: std::cell::RefCell<HashMap<TokensKey, u64>> =
        std::cell::RefCell::new(HashMap::new());
}

/// `text`'s tokens hashed, with those inside `cuts` (sorted), doc comments and repeated
/// newlines left out.
fn hash_tokens(file: FileId, text: &str, cuts: &[(u32, u32)]) -> u64 {
    use dz_lex::TokenKind;
    let mut h = DefaultHasher::new();
    let mut cut = cuts.iter().peekable();
    let mut ended = false;
    for token in dz_lex::lex(file, text).tokens {
        while cut.peek().is_some_and(|c| c.1 <= token.span.start) {
            cut.next();
        }
        if cut.peek().is_some_and(|c| c.0 <= token.span.start) {
            continue;
        }
        match token.kind {
            TokenKind::DocComment => continue,
            TokenKind::Terminator if ended => continue,
            _ => {}
        }
        ended = token.kind == TokenKind::Terminator;
        token.kind.hash(&mut h);
        text.get(token.span.range()).hash(&mut h);
    }
    h.finish()
}

/// Every function declared in `item`, each where it is written: a method copied into its
/// struct from an `impl` block is found in the block.
fn bodies_of(item: &Item, f: &mut dyn FnMut(&FnDecl)) {
    let members = |ms: &[Member], f: &mut dyn FnMut(&FnDecl)| {
        for m in ms.iter().filter(|m| m.file.is_none()) {
            if let MemberKind::Fn(d) | MemberKind::Ctor(d) = &m.kind {
                f(d);
            }
        }
    };
    match &item.kind {
        ItemKind::Fn(d) => f(d),
        ItemKind::Struct(s) => members(&s.members, f),
        ItemKind::Union(u) => members(&u.methods, f),
        ItemKind::Trait(t) => members(&t.items, f),
        ItemKind::Impl(i) => members(&i.items, f),
        _ => {}
    }
}
