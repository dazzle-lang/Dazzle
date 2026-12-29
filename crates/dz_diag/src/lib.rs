//! The diagnostic model and its renderer.
//!
//! The model is ours; the terminal rendering is delegated to `codespan-reporting`. That
//! split is deliberate: every phase of the compiler builds [`Diagnostic`] values, and the
//! renderer can be replaced (or joined by an LSP serialiser) without any of them changing.

use dz_span::{FileId, SourceMap, Span};

pub mod codes;
pub mod explain;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Severity {
    Error,
    Warning,
    Note,
    Help,
}

/// A span with a message attached. The *primary* label is the one the caret points at.
#[derive(Clone, Debug)]
pub struct Label {
    pub file: FileId,
    pub span: Span,
    pub message: String,
    pub primary: bool,
}

impl Label {
    pub fn primary(file: FileId, span: Span, message: impl Into<String>) -> Label {
        Label { file, span, message: message.into(), primary: true }
    }

    pub fn secondary(file: FileId, span: Span, message: impl Into<String>) -> Label {
        Label { file, span, message: message.into(), primary: false }
    }
}

/// One replacement in one file. An empty span is an insertion at that offset.
///
/// Spans are byte offsets into the file as it is on disk (invariant 2); turning them into
/// whatever an editor counts in is the front end's job, as it is for a [`Label`].
#[derive(Clone, Debug)]
pub struct Edit {
    pub file: FileId,
    pub span: Span,
    pub text: String,
}

/// A change that resolves a diagnostic, when the compiler already worked out what it would
/// be — the missing arms of a `switch`, the signature of a trait method left unwritten.
///
/// The point of carrying it as data rather than as prose in a `help:` line is that it is
/// computed once, by the phase that knows: the help text and the edit can then never
/// disagree, and the language server offers the fix without re-deriving anything (spec
/// §17.1, §17.4).
///
/// A fix is either **certain** — it resolves the diagnostic and changes nothing else a
/// reader would have to check, so `dz fix` applies it unattended — or a **suggestion**, the
/// compiler's best guess at what was meant ("did you mean `count`?"), which an editor offers
/// by its title for someone to pick and `dz fix` never applies. There is no third kind: a
/// change that might be wrong in a way its title does not show is left as prose.
///
/// One suggestion `dz fix` does apply, and only to its own work: one that
/// [revises a fix](Self::revises_fix).
#[derive(Clone, Debug)]
pub struct Fix {
    /// What the editor lists, imperative and short: "add the missing arms".
    pub title: String,
    pub edits: Vec<Edit>,
    /// Applied by `dz fix` without asking, rather than only offered.
    pub certain: bool,
    /// A suggestion that rewrites what a certain fix writes: the `kills` clauses `dz fix`
    /// wrote as a whole parameter, `kills self`, narrowed to what the bodies kill for a
    /// caller that needs the difference (D-0142). Where every edit lands on text `dz fix`
    /// itself wrote in the same run, it is `dz fix` choosing again between two clauses it
    /// could have written, and it applies it. Anywhere else the clause is its author's
    /// promise, and the change is only offered.
    pub revises_fix: bool,
}

#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub severity: Severity,
    /// Stable identifier such as `DZ0412`, so errors can be looked up and tested by name.
    pub code: Option<&'static str>,
    pub message: String,
    pub labels: Vec<Label>,
    /// Trailing `= note:` / `= help:` lines.
    pub notes: Vec<String>,
    /// The edit that resolves this, when one is known. Not rendered in the terminal —
    /// the `help:` line is what a reader there wants — but offered by the LSP as a code
    /// action (spec §17.4).
    pub fix: Option<Fix>,
}

/// Suggest the closest name from `candidates`, for "did you mean" help.
pub fn closest<'a>(target: &str, candidates: impl Iterator<Item = &'a str>) -> Option<String> {
    // The first by name of the nearest: the candidates come from maps, in no order.
    let mut best: Option<(usize, &str)> = None;
    // Allow roughly one edit per three characters, with a floor for short names.
    let limit = (target.chars().count() / 3).max(1) + 1;
    for c in candidates {
        let d = edit_distance(target, c);
        // Never half of the name or more: `exit` is two edits from `Text`, and `int` from `List`.
        let near = d * 2 < target.chars().count().max(c.chars().count());
        if d <= limit && near && best.is_none_or(|best| (d, c) < best) {
            best = Some((d, c));
        }
    }
    best.map(|(_, c)| c.to_owned())
}

/// How many letters to add, drop, change, or swap with the next: `lne` is one from `len`.
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut before: Vec<usize> = Vec::new();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                cur[j] = cur[j].min(before[j - 2] + 1);
            }
        }
        before = std::mem::replace(&mut prev, cur);
    }
    prev[b.len()]
}

impl Diagnostic {
    /// Every place the diagnostic points: its labels and its fix's edits.
    pub fn places(&self) -> impl Iterator<Item = (FileId, Span)> + '_ {
        let edits = self.fix.iter().flat_map(|f| &f.edits);
        self.labels.iter().map(|l| (l.file, l.span)).chain(edits.map(|e| (e.file, e.span)))
    }

    /// The diagnostic, in `file`, with every span passed through `at`: one kept from an
    /// earlier analysis of text that has since moved (T-0023). Nothing in a message says
    /// where it is, so the spans are all there is to move.
    pub fn relocated(&self, file: FileId, at: impl Fn(Span) -> Span) -> Diagnostic {
        let mut d = self.clone();
        for l in &mut d.labels {
            l.file = file;
            l.span = at(l.span);
        }
        for e in d.fix.iter_mut().flat_map(|f| &mut f.edits) {
            e.file = file;
            e.span = at(e.span);
        }
        d
    }

    pub fn error(code: &'static str, message: impl Into<String>) -> Diagnostic {
        Diagnostic {
            severity: Severity::Error,
            code: Some(code),
            message: message.into(),
            labels: Vec::new(),
            notes: Vec::new(),
            fix: None,
        }
    }

    pub fn warning(code: &'static str, message: impl Into<String>) -> Diagnostic {
        Diagnostic {
            severity: Severity::Warning,
            code: Some(code),
            message: message.into(),
            labels: Vec::new(),
            notes: Vec::new(),
            fix: None,
        }
    }

    /// Something the reader of the errors beside it needs, and no fault by itself.
    pub fn note(code: &'static str, message: impl Into<String>) -> Diagnostic {
        Diagnostic { severity: Severity::Note, ..Diagnostic::warning(code, message) }
    }

    /// A hint: nothing is wrong, but there is a better way to write it, which the fix
    /// says. Below a warning; an editor shows it faintly (spec §17.4).
    pub fn hint(code: &'static str, message: impl Into<String>) -> Diagnostic {
        Diagnostic { severity: Severity::Help, ..Diagnostic::warning(code, message) }
    }

    pub fn with_label(mut self, label: Label) -> Diagnostic {
        self.labels.push(label);
        self
    }

    /// Attach the primary span. Most diagnostics only need this.
    pub fn at(self, file: FileId, span: Span, message: impl Into<String>) -> Diagnostic {
        self.with_label(Label::primary(file, span, message))
    }

    /// Attach a second span: where the thing the primary label complains about came
    /// from. A use-after-move needs both ends to be readable at all (spec §6.4).
    pub fn with_secondary(
        self,
        file: FileId,
        span: Span,
        message: impl Into<String>,
    ) -> Diagnostic {
        self.with_label(Label::secondary(file, span, message))
    }

    pub fn with_note(mut self, note: impl Into<String>) -> Diagnostic {
        self.notes.push(format!("note: {}", note.into()));
        self
    }

    pub fn with_help(mut self, help: impl Into<String>) -> Diagnostic {
        self.notes.push(format!("help: {}", help.into()));
        self
    }

    /// Attach the edit that resolves this (spec §17.4). The `help:` line still says it in
    /// words, for a reader in a terminal; this is the same answer as data.
    pub fn with_fix(mut self, title: impl Into<String>, edits: Vec<Edit>) -> Diagnostic {
        self.fix = Some(Fix { title: title.into(), edits, certain: true, revises_fix: false });
        self
    }

    /// Attach a fix that is the compiler's best guess rather than a certainty: offered by an
    /// editor under its title, never applied by `dz fix` (see [`Fix`]).
    pub fn with_suggestion(mut self, title: impl Into<String>, edits: Vec<Edit>) -> Diagnostic {
        self.fix = Some(Fix { title: title.into(), edits, certain: false, revises_fix: false });
        self
    }

    /// "did you mean `name`?", with the suggestion as a fix: the primary span — which must
    /// be exactly the misspelled name — replaced by `name`.
    pub fn did_you_mean(self, name: &str) -> Diagnostic {
        let at = self.primary_span();
        let d = self.with_help(format!("did you mean `{name}`?"));
        match at {
            Some((file, span)) => d.with_suggestion(
                format!("replace with `{name}`"),
                vec![Edit { file, span, text: name.to_owned() }],
            ),
            None => d,
        }
    }

    /// The span a caller should treat as "where this happened".
    pub fn primary_span(&self) -> Option<(FileId, Span)> {
        self.labels
            .iter()
            .find(|l| l.primary)
            .or_else(|| self.labels.first())
            .map(|l| (l.file, l.span))
    }
}

/// A collection of diagnostics, in the order they were reported.
#[derive(Default, Debug, Clone)]
pub struct Diagnostics {
    items: Vec<Diagnostic>,
}

impl Diagnostics {
    pub fn new() -> Diagnostics {
        Diagnostics::default()
    }

    pub fn push(&mut self, d: Diagnostic) {
        self.items.push(d);
    }

    /// Put `d` before the one at `at`, for one that is read before another.
    pub fn insert(&mut self, at: usize, d: Diagnostic) {
        self.items.insert(at, d);
    }

    pub fn extend(&mut self, other: impl IntoIterator<Item = Diagnostic>) {
        self.items.extend(other);
    }

    pub fn iter(&self) -> impl Iterator<Item = &Diagnostic> {
        self.items.iter()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Diagnostic> {
        self.items.iter_mut()
    }

    /// Keep the first of diagnostics that say the same thing about the same place. A macro
    /// that copies a capture to several places would otherwise report one mistake in it
    /// once per copy (spec §12.6).
    pub fn dedup(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.items.retain(|d| {
            let key = (d.severity, d.code, d.message.clone(), d.primary_span());
            seen.insert(key)
        });
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Keep only the diagnostics `keep` accepts: one a later phase found to be wrong is
    /// withdrawn, as an unused-dependency warning is once the checker sees it used.
    pub fn retain(&mut self, keep: impl FnMut(&Diagnostic) -> bool) {
        self.items.retain(keep);
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Drop everything after `len`, used to undo a speculative parse.
    pub fn truncate(&mut self, len: usize) {
        self.items.truncate(len);
    }

    /// Those after `len`, taken out.
    pub fn split_off(&mut self, len: usize) -> Vec<Diagnostic> {
        self.items.split_off(len)
    }

    /// Put each group before the diagnostic that is at its place now, the places in order.
    pub fn insert_groups(&mut self, groups: Vec<(usize, Vec<Diagnostic>)>) {
        for (at, group) in groups.into_iter().rev().filter(|(_, g)| !g.is_empty()) {
            self.items.splice(at..at, group);
        }
    }

    pub fn error_count(&self) -> usize {
        self.items.iter().filter(|d| d.severity == Severity::Error).count()
    }

    pub fn warning_count(&self) -> usize {
        self.items.iter().filter(|d| d.severity == Severity::Warning).count()
    }

    pub fn has_errors(&self) -> bool {
        self.error_count() > 0
    }

    /// Sort by source position so output order does not depend on which phase ran first.
    pub fn sort_by_position(&mut self) {
        self.items.sort_by_key(|d| {
            d.primary_span().map(|(f, s)| (f.0, s.start, s.end)).unwrap_or((u32::MAX, 0, 0))
        });
    }
}

impl IntoIterator for Diagnostics {
    type Item = Diagnostic;
    type IntoIter = std::vec::IntoIter<Diagnostic>;
    fn into_iter(self) -> Self::IntoIter {
        self.items.into_iter()
    }
}

// ---------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------

/// Adapter letting `codespan-reporting` read a [`SourceMap`].
struct MapFiles<'a>(&'a SourceMap);

impl<'a> codespan_reporting::files::Files<'a> for MapFiles<'a> {
    type FileId = FileId;
    type Name = String;
    type Source = &'a str;

    fn name(&'a self, id: FileId) -> Result<String, codespan_reporting::files::Error> {
        self.0.try_get(id).map(|f| f.name()).ok_or(codespan_reporting::files::Error::FileMissing)
    }

    fn source(&'a self, id: FileId) -> Result<&'a str, codespan_reporting::files::Error> {
        self.0.try_get(id).map(|f| f.text()).ok_or(codespan_reporting::files::Error::FileMissing)
    }

    fn line_index(
        &'a self,
        id: FileId,
        byte_index: usize,
    ) -> Result<usize, codespan_reporting::files::Error> {
        self.0
            .try_get(id)
            .map(|f| f.line_index(byte_index))
            .ok_or(codespan_reporting::files::Error::FileMissing)
    }

    fn line_range(
        &'a self,
        id: FileId,
        line_index: usize,
    ) -> Result<std::ops::Range<usize>, codespan_reporting::files::Error> {
        self.0
            .try_get(id)
            .ok_or(codespan_reporting::files::Error::FileMissing)?
            .line_range(line_index)
            .ok_or(codespan_reporting::files::Error::LineTooLarge {
                given: line_index,
                max: self.0.get(id).line_count(),
            })
    }
}

fn to_codespan(d: &Diagnostic) -> codespan_reporting::diagnostic::Diagnostic<FileId> {
    use codespan_reporting::diagnostic as cs;

    let mut out = match d.severity {
        Severity::Error => cs::Diagnostic::error(),
        Severity::Warning => cs::Diagnostic::warning(),
        Severity::Note => cs::Diagnostic::note(),
        Severity::Help => cs::Diagnostic::help(),
    };
    out = out.with_message(&d.message);
    if let Some(code) = d.code {
        out = out.with_code(code);
    }
    out = out.with_labels(
        d.labels
            .iter()
            .map(|l| {
                let style =
                    if l.primary { cs::LabelStyle::Primary } else { cs::LabelStyle::Secondary };
                cs::Label::new(style, l.file, l.span.range()).with_message(&l.message)
            })
            .collect(),
    );
    out.with_notes(d.notes.clone())
}

/// Render diagnostics to a plain string with no ANSI colour — used by snapshot tests.
pub fn render_to_string(map: &SourceMap, diags: &Diagnostics) -> String {
    use codespan_reporting::term::{self, termcolor::NoColor};

    let files = MapFiles(map);
    let config = term::Config::default();
    let mut buf = NoColor::new(Vec::new());
    for d in diags.iter() {
        // Writing into an in-memory buffer cannot fail for well-formed spans; if it ever
        // does, surfacing it as text beats silently dropping the diagnostic.
        if let Err(e) = term::emit(&mut buf, &config, &files, &to_codespan(d)) {
            let _ = std::io::Write::write_fmt(
                &mut buf,
                format_args!("<failed to render diagnostic: {e}>\n"),
            );
        }
    }
    String::from_utf8_lossy(&buf.into_inner()).into_owned()
}

// ---------------------------------------------------------------------------
// JSON
// ---------------------------------------------------------------------------

/// Diagnostics as one JSON document, for a program to read rather than a person: `dz check
/// --format=json`. One diagnostic to a line inside it, so it also reads in a terminal.
///
/// Every span is given twice — as byte offsets into the file exactly as it is on disk
/// (`start`, `end`; invariant 2), which is what an edit is applied with, and as 1-based
/// line and column in characters, which is what a person or an editor counts. A fix's edits
/// are spans and replacement text; `certain` says whether `dz fix` would apply it (see
/// [`Fix`]). Notes and helps are split, with their `note: `/`help: ` prefixes taken off.
///
/// ```json
/// {"diagnostics": [
/// {"code": "DZ0406", "severity": "warning", "message": "variable `n` is never used",
///  "file": "src/main.dz", "line": 3, "column": 9, "labels": [...], "notes": [],
///  "help": ["if that is deliberate, name it `_n`; otherwise remove it"],
///  "fix": {"title": "rename it `_n`", "certain": true, "edits": [...]}}
/// ],
/// "errors": 0, "warnings": 1}
/// ```
pub fn render_json(map: &SourceMap, diags: &Diagnostics) -> String {
    let mut out = String::from("{\"diagnostics\": [");
    for (i, d) in diags.iter().enumerate() {
        out.push_str(if i == 0 { "\n" } else { ",\n" });
        json_diagnostic(&mut out, map, d);
    }
    out.push_str(if diags.is_empty() { "],\n" } else { "\n],\n" });
    out.push_str(&format!(
        "\"errors\": {}, \"warnings\": {}}}\n",
        diags.error_count(),
        diags.warning_count()
    ));
    out
}

fn json_diagnostic(out: &mut String, map: &SourceMap, d: &Diagnostic) {
    let severity = match d.severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Note => "note",
        Severity::Help => "help",
    };
    out.push_str("{\"code\": ");
    match d.code {
        Some(c) => json_str(out, c),
        None => out.push_str("null"),
    }
    out.push_str(", \"severity\": ");
    json_str(out, severity);
    out.push_str(", \"message\": ");
    json_str(out, &d.message);
    // Where it happened, flat, so the common question needs no walk through `labels`.
    match d.primary_span().and_then(|(f, s)| map.try_get(f).map(|file| (file, s))) {
        Some((file, span)) => {
            let at = file.location(span.start as usize);
            out.push_str(", \"file\": ");
            json_str(out, &file.name().replace('\\', "/"));
            out.push_str(&format!(", \"line\": {}, \"column\": {}", at.line, at.column));
        }
        None => out.push_str(", \"file\": null, \"line\": null, \"column\": null"),
    }
    out.push_str(", \"labels\": [");
    for (i, l) in d.labels.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push('{');
        json_span(out, map, l.file, l.span);
        out.push_str(&format!(", \"primary\": {}, \"message\": ", l.primary));
        json_str(out, &l.message);
        out.push('}');
    }
    out.push(']');
    for (key, prefix) in [("notes", "note: "), ("help", "help: ")] {
        out.push_str(&format!(", \"{key}\": ["));
        let lines = d.notes.iter().filter_map(|n| n.strip_prefix(prefix));
        for (i, n) in lines.enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            json_str(out, n);
        }
        out.push(']');
    }
    out.push_str(", \"fix\": ");
    match &d.fix {
        None => out.push_str("null"),
        Some(fix) => {
            out.push_str("{\"title\": ");
            json_str(out, &fix.title);
            out.push_str(&format!(", \"certain\": {}, \"edits\": [", fix.certain));
            for (i, e) in fix.edits.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push('{');
                json_span(out, map, e.file, e.span);
                out.push_str(", \"text\": ");
                json_str(out, &e.text);
                out.push('}');
            }
            out.push_str("]}");
        }
    }
    out.push('}');
}

/// `"file": …, "start": …, "end": …, "line": …, "column": …, "end_line": …, "end_column": …`
fn json_span(out: &mut String, map: &SourceMap, file: FileId, span: Span) {
    let Some(f) = map.try_get(file) else {
        out.push_str(&format!(
            "\"file\": null, \"start\": {}, \"end\": {}, \"line\": null, \"column\": null, \
             \"end_line\": null, \"end_column\": null",
            span.start, span.end
        ));
        return;
    };
    let (a, b) = (f.location(span.start as usize), f.location(span.end as usize));
    out.push_str("\"file\": ");
    json_str(out, &f.name().replace('\\', "/"));
    out.push_str(&format!(
        ", \"start\": {}, \"end\": {}, \"line\": {}, \"column\": {}, \"end_line\": {}, \
         \"end_column\": {}",
        span.start, span.end, a.line, a.column, b.line, b.column
    ));
}

/// A JSON string literal: quotes, backslashes and control characters escaped, everything
/// else — any Unicode — as it is, which JSON allows.
fn json_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Print diagnostics to stderr, in colour when stderr is a terminal or `CLICOLOR_FORCE` asks
/// for it, and never when `NO_COLOR` is set.
pub fn emit_to_stderr(map: &SourceMap, diags: &Diagnostics) {
    use codespan_reporting::term::{
        self,
        termcolor::{BufferWriter, ColorChoice},
    };

    use std::io::IsTerminal;

    let files = MapFiles(map);
    let config = term::Config::default();
    let set = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty() && v != "0");
    // `Auto` looks only at `TERM` and `NO_COLOR`: on Windows, where `TERM` is unset, it
    // coloured output piped to a file or a test, so the terminal is checked here. The
    // website records `dz check`'s output through a pipe and shows its colours, so
    // `CLICOLOR_FORCE` asks for them anyway, as ANSI codes even on a Windows console.
    let choice = if set("NO_COLOR") {
        ColorChoice::Never
    } else if set("CLICOLOR_FORCE") {
        ColorChoice::AlwaysAnsi
    } else if std::io::stderr().is_terminal() {
        ColorChoice::Auto
    } else {
        ColorChoice::Never
    };
    // Each written out whole: a piece at a time, one was thousands of writes of a few bytes,
    // which another program's output cut into (T-0974).
    let writer = BufferWriter::stderr(choice);
    let mut buffer = writer.buffer();
    for d in diags.iter() {
        buffer.clear();
        let _ = term::emit(&mut buffer, &config, &files, &to_codespan(d));
        let _ = writer.print(&buffer);
    }
}
