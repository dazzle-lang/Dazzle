//! `dazzle = "0.5.1"` in `[module]`: the versions of Dazzle a module is for (spec §3.1, D-0195).

use std::fmt;

/// A release of Dazzle. What a build that is not one adds, `0.6.0-dev.1a2b3c4`, is not kept:
/// it has the language of the release it says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u32, u32, u32);

impl Version {
    /// `0.5.1`, `0.6` or `1`: what is left out is 0.
    fn parse(text: &str) -> Option<Version> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn takes(wanted: &str, v: &str) -> bool {
        Wanted::parse(wanted).unwrap().takes(Version::parse(v).unwrap())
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
    fn this_dazzle_has_a_version() {
        assert!(Version::this() > Version(0, 0, 0));
        assert_eq!(Version(0, 5, 3).line(), "0.5");
        assert!(Wanted::parse(&Version::this().line()).unwrap().takes(Version::this()));
    }
}
