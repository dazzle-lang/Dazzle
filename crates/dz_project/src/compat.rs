//! `dazzle = "0.5.1"` in `[module]`: the versions of Dazzle a module is for (spec §3.1, D-0195).

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::Path;
use std::sync::OnceLock;

use dz_diag::{codes, Diagnostic, Diagnostics, Severity};
use dz_span::{FileId, SourceMap};

use crate::{fetch, Module, Workspace};

/// A release of Dazzle. What a build that is not one adds, `0.6.0-dev.1a2b3c4`, is not kept:
/// it has the language of the release it says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u32, u32, u32);

impl Version {
    /// `0.5.1`, `0.6` or `1`: what is left out is 0.
    pub fn parse(text: &str) -> Option<Version> {
        let mut parts = [0; 3];
        for (n, part) in text.split('.').enumerate() {
            // `parse` takes a `+`, which no version has.
            if n == 3 || part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            parts[n] = part.parse().ok()?;
        }
        Some(Version(parts[0], parts[1], parts[2]))
    }

    /// The Dazzle this is.
    pub fn this() -> Version {
        let text = option_env!("DZ_RELEASE").unwrap_or(env!("CARGO_PKG_VERSION"));
        let release = text.split(['-', '+']).next().unwrap_or(text);
        Version::parse(release).unwrap_or(Version(0, 0, 0))
    }

    /// What `dz new` and `dz bind` write: `0.5` in every 0.5.N, since a patch release seldom
    /// has what a new module needs, and one that says 0.5.1 is refused by 0.5.0 (D-0195).
    pub fn line(self) -> String {
        format!("{}.{}", self.0, self.1)
    }

    /// Whether `other` is of a later release line: 0.6.0 than 0.5.3, and 0.5.9 is not.
    fn is_of_an_older_line_than(self, other: Version) -> bool {
        (self.0, self.1) < (other.0, other.1)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// The versions a module says it is for: `from` and newer, and older than `below`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wanted {
    from: Option<Version>,
    below: Option<Version>,
}

impl Wanted {
    /// What a line that cannot be read is taken as, once that is reported.
    pub(crate) const ANY: Wanted = Wanted { from: None, below: None };

    /// `0.5.1`, `>=0.5.1`, `<0.7`, or `>=0.5.1, <0.7`. The error says what is wrong with it.
    pub fn parse(text: &str) -> Result<Wanted, String> {
        let mut wanted = Wanted { from: None, below: None };
        for part in text.split(',').map(str::trim) {
            let (slot, version) = if let Some(v) = part.strip_prefix(">=") {
                (&mut wanted.from, v)
            } else if let Some(v) = part.strip_prefix('<').filter(|v| !v.starts_with('=')) {
                (&mut wanted.below, v)
            } else {
                (&mut wanted.from, part)
            };
            let version = Version::parse(version.trim())
                .ok_or_else(|| format!("`{part}` is not a version of Dazzle"))?;
            if slot.replace(version).is_some() {
                return Err(format!("`{text}` says the same end twice"));
            }
        }
        match wanted {
            Wanted { from: Some(from), below: Some(below) } if from >= below => {
                Err(format!("no version is in `{text}`"))
            }
            _ => Ok(wanted),
        }
    }

    pub fn takes(&self, v: Version) -> bool {
        !self.is_newer_than(v) && self.below.is_none_or(|below| v < below)
    }

    /// Whether `v` is too old, rather than too new.
    pub fn is_newer_than(&self, v: Version) -> bool {
        self.from.is_some_and(|from| v < from)
    }
}

/// As an error says it, after "needs Dazzle": "0.5.1 or newer, and older than 0.7.0".
impl fmt::Display for Wanted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.from, self.below) {
            (Some(from), Some(below)) => write!(f, "{from} or newer, and older than {below}"),
            (Some(from), None) => write!(f, "{from} or newer"),
            (None, Some(below)) => write!(f, "older than {below}"),
            (None, None) => write!(f, "any version"),
        }
    }
}

/// The names `std` had in each release since 0.6, made by `tools/std_names.py` when it is out. A
/// module for an older one yet goes by the first.
const STD_IN: &[(Version, &str)] = &[(Version(0, 6, 0), include_str!("std_names/0.6.txt"))];

/// What `std` had in the release that a module is for. What it has gained since gives way, in that
/// module, to a library's or its own of the same name (spec §3.1, T-0938).
#[derive(Debug)]
pub struct StdNames(HashSet<&'static str>);

impl StdNames {
    /// Whether it had `List`, `List.push`, or a slice had `&[].Search`.
    pub fn has(&self, name: &str) -> bool {
        self.0.contains(name)
    }

    fn of(from: Version, this: Version) -> Option<&'static StdNames> {
        static READ: OnceLock<Vec<StdNames>> = OnceLock::new();
        if !from.is_of_an_older_line_than(this) {
            return None;
        }
        let at = STD_IN.iter().position(|(v, _)| !v.is_of_an_older_line_than(from))?;
        let read = || STD_IN.iter().map(|(_, text)| StdNames(text.lines().collect())).collect();
        READ.get_or_init(read).get(at)
    }
}

impl Module {
    /// The release before this one that the module is for: none where it says this one, or nothing.
    pub fn older_release(&self) -> Option<Version> {
        let (wanted, _) = self.dazzle?;
        wanted.from.filter(|from| from.is_of_an_older_line_than(Version::this()))
    }

    /// Whether the module is for a Dazzle older than `major.minor`, which changed something.
    pub fn is_before(&self, major: u32, minor: u32) -> bool {
        self.older_release().is_some_and(|v| v.is_of_an_older_line_than(Version(major, minor, 0)))
    }

    /// What `std` had in that release.
    pub fn older_std(&self) -> Option<&'static StdNames> {
        StdNames::of(self.older_release()?, Version::this())
    }
}

/// Say, above the first error of each module written for an older Dazzle than `this`, that it
/// was: what is wrong may only be that the language has changed (D-0196). `diags` is in the order
/// it is shown in, and has nothing to say of a module with no error.
///
/// Who reads it decides the words. The program's own module is its author's to change; what git
/// fetched is not, and has newer versions; one named by `path` may be either, a workspace's
/// member or a library copied in. A module with no `dazzle` line is said of only where it was
/// fetched: the reader's own says nothing they do not know.
pub fn note_older_modules(ws: &Workspace, map: &SourceMap, this: Version, diags: &mut Diagnostics) {
    if !diags.has_errors() {
        return;
    }
    // Not the standard library, which is this Dazzle's, nor a header, which is C.
    let mut owners: HashMap<&Path, &Module> = HashMap::new();
    for m in ws.modules().filter(|m| !m.is_prelude() && m.foreign.is_none()) {
        owners.insert(&m.manifest_path, m);
        owners.extend(m.sources.iter().map(|s| (s.as_path(), m)));
    }
    let owner = |file: FileId| owners.get(map.try_get(file)?.path()).copied();

    // Where each module's errors start, and whether one may be about the version.
    let mut firsts: Vec<(usize, &Module, bool)> = Vec::new();
    for (at, d) in diags.iter().enumerate().filter(|(_, d)| d.severity == Severity::Error) {
        let Some(m) = d.primary_span().and_then(|(file, _)| owner(file)) else { continue };
        let of_the_module = !d.code.is_some_and(|c| NOT_THE_MODULES.contains(&c));
        match firsts.iter_mut().find(|(_, first, _)| first.id == m.id) {
            Some((_, _, any)) => *any |= of_the_module,
            None => firsts.push((at, m, of_the_module)),
        }
    }
    let notes: Vec<(usize, Diagnostic)> = firsts
        .iter()
        .filter(|(_, _, any)| *any)
        .filter_map(|&(at, m, _)| Some((at, older_note(m, m.id == ws.root, this)?)))
        .collect();
    // From the last, so that the places of the others stay true.
    for (at, note) in notes.into_iter().rev() {
        diags.insert(at, note);
    }
}

/// Errors about what is around a module, on this machine or in this program, which another
/// version of it would meet too.
const NOT_THE_MODULES: &[&str] = &[
    codes::MANIFEST_MISSING,
    codes::MODULE_CYCLE,
    codes::GIT_FETCH_FAILED,
    codes::GIT_NOT_FETCHED,
    codes::MODULE_NAME_TAKEN,
    codes::CPP_HEADER_FAILED,
    codes::CPP_UNAVAILABLE,
    codes::CPP_CMAKE_FAILED,
    codes::CPP_NOT_BUILT,
];

fn older_note(m: &Module, own: bool, this: Version) -> Option<Diagnostic> {
    let name = match m.name.as_str() {
        "" => "this module".to_owned(),
        name => format!("`{name}`"),
    };
    let fetched = fetch::is_pinned_checkout(&m.manifest_path);
    let note = |message| Diagnostic::note(codes::OLDER_MODULE, message);
    let Some((wanted, span)) = m.dazzle else {
        let unsaid = format!(
            "{name} does not say which Dazzle it was written for, and this is {}",
            this.line()
        );
        return (fetched && !own).then(|| {
            note(unsaid)
                .at(m.manifest, m.name_span, "no `dazzle` line here")
                .with_help("another version of it may be for this one (spec §3.1)")
        });
    };
    // An end alone, `<0.7`, says what the module is not for.
    let from = wanted.from.filter(|from| from.is_of_an_older_line_than(this))?;
    let help = if own {
        "a newer Dazzle may refuse what an older one took: `dz fix` rewrites some of it, and the \
         changelog has the rest (spec §21)"
    } else if fetched {
        "look for a newer version of it"
    } else {
        "look for a newer version of it, or, if it is yours, try `dz fix`, which rewrites some of \
         what changed"
    };
    Some(
        note(format!("{name} was written for Dazzle {}, and this is {}", from.line(), this.line()))
            .at(m.manifest, span, "the Dazzle it was written for")
            .with_help(help),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn takes(wanted: &str, v: &str) -> bool {
        Wanted::parse(wanted).unwrap().takes(Version::parse(v).unwrap())
    }

    /// A release that is out has its list, or nothing would be newer than it: when this fails, make
    /// it as `tools/std_names.py` says and add it to `STD_IN`.
    #[test]
    fn the_release_before_this_has_its_names_kept() {
        let this = Version::this();
        let (last, _) = STD_IN.last().unwrap();
        assert!(last.is_of_an_older_line_than(this) && (last.0, last.1 + 1) == (this.0, this.1));
        for (at, (_, text)) in STD_IN.iter().enumerate() {
            assert!(text.lines().count() > 1000, "{at}");
        }
    }

    #[test]
    fn a_module_goes_by_the_release_it_is_for_or_the_next_one_kept() {
        let this = Version(0, 7, 0);
        let of = |text: &str| StdNames::of(Version::parse(text).unwrap(), this);
        assert!(of("0.7").is_none());
        for older in ["0.6", "0.6.3", "0.5.1"] {
            let had = of(older).unwrap();
            assert!(
                had.has("List") && had.has("List.push") && had.has("Text.parse_i64"),
                "{older}"
            );
            assert!(!had.has("Rng") && !had.has("Deque.truncate") && !had.has("&[].Search"));
        }
    }

    #[test]
    fn a_plain_version_is_that_one_or_newer() {
        assert!(takes("0.5.1", "0.5.1"));
        assert!(takes("0.5.1", "0.5.10"));
        assert!(takes("0.5.1", "0.6.0"));
        assert!(takes("0.5.1", "1.0.0"));
        assert!(!takes("0.5.1", "0.5.0"));
        assert!(!takes("0.5.10", "0.5.9"));
        assert!(takes("0.6", "0.6.0"));
        assert!(takes("0.6", "0.6.4"));
        assert!(!takes("0.6", "0.5.9"));
        assert!(takes(">=0.5.1", "0.5.1"));
    }

    #[test]
    fn a_range_leaves_out_its_end() {
        assert!(takes(">=0.5.1, <0.7", "0.6.9"));
        assert!(!takes(">=0.5.1, <0.7", "0.7.0"));
        assert!(!takes(">=0.5.1,<0.7", "0.5.0"));
        assert!(takes("<0.7", "0.1.0"));
        assert!(!takes("<0.7", "0.7.1"));
        assert!(takes("0.5.1, < 0.7", "0.5.1"));
    }

    #[test]
    fn what_is_no_version_is_said() {
        for bad in
            ["", "latest", "v0.5", "0.5.x", "0.5.1.2", "0..1", "+0.5", "^0.5", "<=0.6", "0.5,"]
        {
            assert!(Wanted::parse(bad).unwrap_err().contains("is not a version"), "{bad}");
        }
        assert!(Wanted::parse("0.5, >=0.6").unwrap_err().contains("twice"));
        assert!(Wanted::parse(">=0.7, <0.6").unwrap_err().contains("no version is in"));
        assert!(Wanted::parse(">=0.7, <0.7").unwrap_err().contains("no version is in"));
    }

    #[test]
    fn a_release_line_is_older_whatever_the_patch() {
        let older = |a: &str, b: &str| {
            Version::parse(a).unwrap().is_of_an_older_line_than(Version::parse(b).unwrap())
        };
        assert!(older("0.5.9", "0.6.0"));
        assert!(older("0.9", "0.10"));
        assert!(older("0.9", "1.0"));
        assert!(!older("0.5.0", "0.5.1"));
        assert!(!older("0.6", "0.5.9"));
    }

    #[test]
    fn this_dazzle_has_a_version() {
        assert!(Version::this() > Version(0, 0, 0));
        assert_eq!(Version(0, 5, 3).line(), "0.5");
        assert!(Wanted::parse(&Version::this().line()).unwrap().takes(Version::this()));
    }
}
