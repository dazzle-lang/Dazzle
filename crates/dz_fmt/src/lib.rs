//! The Dazzle formatter (`dz fmt`, spec §17.3).
//!
//! Printing is driven entirely by the AST, with two things layered back on top that an
//! AST does not carry:
//!
//! * **Comments**, taken from the lexer's side table and re-attached by source position.
//!   A formatter that eats comments is worse than no formatter.
//! * **Blank lines**, preserved (collapsed to at most one) between declarations and
//!   statements, because they are the author's paragraph breaks.
//!
//! Every layout decision is a pure function of the AST and the current indent, which is
//! what makes formatting idempotent.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;

use dz_ast::*;
use dz_lex::{Comment, CommentKind};
use dz_span::{SourceFile, Span};

const INDENT: &str = "    ";

/// What a project may say of its layout, in `dazzle.toml`'s `[fmt]` (spec §17.3, D-0133).
/// Everything else is the one style every project shares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    /// Soft limit past which parameter lists, struct literals and arrays break one to a
    /// line, and a short arm no longer stays on its `case` line.
    pub max_width: usize,
    /// A `switch` arm whose body is one value — `case 0 { Kind::Rat }` — on one line.
    pub compact_arms: bool,
}

impl Default for Style {
    fn default() -> Self {
        Style { max_width: 100, compact_arms: true }
    }
}

pub fn format(file: &SourceFile, ast: &SourceFileAst, comments: &[Comment]) -> String {
    format_with(file, ast, comments, Style::default())
}

/// [`format`], in a project's own [`Style`].
pub fn format_with(
    file: &SourceFile,
    ast: &SourceFileAst,
    comments: &[Comment],
    style: Style,
) -> String {
    format_expanded_with(file, ast, comments, &HashSet::new(), style)
}

/// [`format`], for a tree in which macro invocations have been expanded (`dz expand`,
/// spec §12.6). Every token a macro wrote is positioned at its invocation's name, so each
/// of `synthetic` — those names' offsets — stands for many nodes. A blank line written
/// before the invocation is kept once, before the first of them, rather than before each.
pub fn format_expanded(
    file: &SourceFile,
    ast: &SourceFileAst,
    comments: &[Comment],
    synthetic: &HashSet<u32>,
) -> String {
    format_expanded_with(file, ast, comments, synthetic, Style::default())
}

fn format_expanded_with(
    file: &SourceFile,
    ast: &SourceFileAst,
    comments: &[Comment],
    synthetic: &HashSet<u32>,
    style: Style,
) -> String {
    let cursor = Cell::new(0);
    let as_written = RefCell::new(Vec::new());
    let consumed = RefCell::new(HashSet::new());
    let src = file.text();
    // Any private-use character the source does not contain can stand in for the place
    // of a trailing comment, since everything printed comes from the source or is ASCII.
    let mark = ('\u{E000}'..='\u{F8FF}').find(|ch| !src.contains(*ch));
    // Another holds a raw string's line breaks while lines are indented (T-0711).
    let raw_break = ('\u{E000}'..='\u{F8FF}').find(|ch| !src.contains(*ch) && Some(*ch) != mark);
    let mut p = Printer {
        file,
        src,
        comments,
        synthetic,
        consumed: &consumed,
        next_comment: &cursor,
        as_written: &as_written,
        mark,
        raw_break,
        out: String::new(),
        indent: 0,
        pending_blank: false,
        comment_end: usize::MAX,
        opened_end: usize::MAX,
        in_head: Cell::new(false),
        in_events: false,
        ends: u32::MAX,
        style,
    };
    p.file_ast(ast);
    let out = p.finish();
    let out = match mark {
        Some(mark) => align_trailing_comments(&out, mark),
        None => out,
    };
    let out = match raw_break {
        Some(b) if out.contains(b) => out.replace(b, "\n"),
        _ => out,
    };
    keep_line_endings(src, out)
}

/// A file whose every line ends in `\r\n`, as Git for Windows checks files out, is
/// written back with `\r\n` (T-0711): with `\n` instead, `dz fmt --check` called every
/// such file unformatted. The printer writes `\n`, and copies a raw string's line breaks
/// from the source, so in such a file those are `\r\n` already and only the printer's
/// own get a `\r`: a raw string's value, which keeps its line breaks as written
/// (D-0159), is unchanged. A file of mixed endings is written with `\n`, as before, since
/// which ending its raw strings hold is then the source's alone.
fn keep_line_endings(src: &str, out: String) -> String {
    let crlf = src.contains("\r\n")
        && src.bytes().enumerate().all(|(i, b)| match b {
            b'\n' => i > 0 && src.as_bytes()[i - 1] == b'\r',
            b'\r' => src.as_bytes().get(i + 1) == Some(&b'\n'),
            _ => true,
        });
    if !crlf {
        return out;
    }
    let mut s = String::with_capacity(out.len() + out.len() / 32);
    let mut prev = '\0';
    for ch in out.chars() {
        if ch == '\n' && prev != '\r' {
            s.push('\r');
        }
        s.push(ch);
        prev = ch;
    }
    s
}

struct Printer<'a> {
    file: &'a SourceFile,
    src: &'a str,
    comments: &'a [Comment],
    /// The next comment still to be placed. Shared with the sub-printers that render a
    /// block inside an expression — an `if` body, an `or { … }` — so a comment written in
    /// such a block is placed there, rather than left queued until after the block.
    next_comment: &'a Cell<usize>,
    /// What is printed as the source has it, a macro's body or an invocation: the comments
    /// in it are printed with it.
    as_written: &'a RefCell<Vec<Span>>,
    /// Offsets that stand for many nodes, and those already asked about (see
    /// [`format_expanded`]).
    synthetic: &'a HashSet<u32>,
    consumed: &'a RefCell<HashSet<u32>>,
    /// Written before a trailing comment, with the column it was written at, so that
    /// [`align_trailing_comments`] can place it once every line is final. `None` only for
    /// a source holding every private-use character; its comments then get one space.
    mark: Option<char>,
    /// What stands for a line break inside a raw string until the file is printed: every
    /// line a statement prints is indented, and a raw string's are its value (D-0159), which
    /// the formatter must not change (T-0711). `None` as for [`Printer::mark`].
    raw_break: Option<char>,
    out: String,
    indent: usize,
    pending_blank: bool,
    /// `out.len()` just after a comment was written, so a second one never joins its line.
    comment_end: usize,
    /// `out.len()` just after a trailing comment went on a line ending in `{`, which still
    /// opens a scope: no blank line follows it.
    opened_end: usize,
    /// Whether a head is being printed, `if … {`, where a `{` begins the block: a struct
    /// literal keeps its parentheses there, `if let &x = (Pair{ a: 1 }).a {` (T-0918).
    in_head: Cell<bool>,
    /// Among a library's events, which are functions written with no `fn`.
    in_events: bool,
    /// Where the block being printed ends: a comment after it is not one of its own.
    ends: u32,
    /// The project's `[fmt]`: the width lines break at, and whether short arms stay on one line.
    style: Style,
}

impl<'a> Printer<'a> {
    // --- output primitives ------------------------------------------------

    fn write_indent(&mut self) {
        for _ in 0..self.indent {
            self.out.push_str(INDENT);
        }
    }

    /// Emit a complete line at the current indent; every line of it, where a block in a
    /// field's default, say, has made it several (T-1504).
    fn line(&mut self, text: &str) {
        self.emit_multiline(text);
    }

    /// Write the blank line an author left, unless it would open a scope: there is never a
    /// blank line at the top of a file or straight after a `{`.
    fn flush_blank(&mut self) {
        if self.pending_blank {
            self.pending_blank = false;
            let at_scope_start = self.out.is_empty()
                || self.out.ends_with("{\n")
                || self.out.len() == self.opened_end;
            if !at_scope_start && !self.out.ends_with("\n\n") {
                self.out.push('\n');
            }
        }
    }

    fn line_of(&self, offset: u32) -> u32 {
        self.file.location(offset as usize).line
    }

    /// How many bytes into its line `offset` is.
    fn column_of(&self, offset: u32) -> usize {
        let before = &self.src[..offset as usize];
        before.len() - before.rfind(['\n', '\r']).map_or(0, |i| i + 1)
    }

    fn text(&self, span: Span) -> &'a str {
        &self.src[span.range()]
    }

    fn finish(mut self) -> String {
        // Anything after the last declaration.
        self.emit_comments_before(u32::MAX);
        while self.out.ends_with("\n\n") {
            self.out.pop();
        }
        if !self.out.ends_with('\n') && !self.out.is_empty() {
            self.out.push('\n');
        }
        self.out
    }

    // --- comments ---------------------------------------------------------

    /// Emit every pending comment that starts before `offset`, keeping a single blank line
    /// where the source had one, so comments stay attached to whatever they were written
    /// above.
    fn emit_comments_before(&mut self, offset: u32) {
        while let Some(c) = self.next_comment() {
            if c.span.start >= offset {
                break;
            }
            self.pass_comment();

            // Written after code — an opening `{`, a closing `}`, anything with no
            // trailing-comment call of its own — it stays after what was printed last,
            // which is that code, rather than moving to a line of its own.
            if c.kind == CommentKind::Line && self.follows_code(c) && self.can_trail() {
                let text = self.trailing_text(c);
                self.trail(&text);
                continue;
            }
            if self.blank_line_before(c.span.start) {
                self.pending_blank = true;
            }
            match c.kind {
                CommentKind::Line => {
                    let text = self.text(c.span).trim_end().to_owned();
                    self.line(&text);
                }
                CommentKind::Block => {
                    // Interior lines keep their indentation *relative to the comment's first
                    // line*, so ASCII art and commented-out code survive being re-indented,
                    // and a second pass changes nothing.
                    let text = self.block_comment(c);
                    self.emit_multiline(&text);
                }
            }
            self.comment_end = self.out.len();
        }
    }

    /// `c`, a block comment, with its later lines relative to its first.
    fn block_comment(&self, c: Comment) -> String {
        let column = self.column_of(c.span.start);
        let lines = self.text(c.span).split('\n').enumerate().map(|(i, l)| {
            let l = l.trim_end();
            let leading = l.len() - l.trim_start_matches([' ', '\t']).len();
            if i == 0 {
                l
            } else {
                &l[leading.min(column)..]
            }
        });
        lines.collect::<Vec<_>>().join("\n")
    }

    /// A trailing comment on the same source line as `end`, e.g. `let a = 1 // why`.
    fn emit_trailing_comment(&mut self, end: u32) {
        if let Some(text) = self.take_trailing_comment(end) {
            self.trail(&text);
        }
    }

    /// The next comment, rendered by [`Self::trailing_text`] and passed over, if it is a
    /// line comment on the same source line as `offset`, and inside the block being printed:
    /// `xs.sort_by(fn(a, b) { return a < b }) // why` has one after the closure's statement
    /// that is not the closure's (T-0826).
    fn take_trailing_comment(&self, offset: u32) -> Option<String> {
        let c = self.next_comment()?;
        if c.kind != CommentKind::Line
            || c.span.start >= self.ends
            || self.line_of(c.span.start) != self.line_of(offset)
        {
            return None;
        }
        self.pass_comment();
        Some(self.trailing_text(c))
    }

    /// Is `c` written after code on its line, as in `let a = 1 // why`?
    fn follows_code(&self, c: Comment) -> bool {
        let start = c.span.start as usize;
        let line_start = self.src[..start].rfind(['\n', '\r']).map_or(0, |i| i + 1);
        !self.src[line_start..start].trim().is_empty()
    }

    /// Can a trailing comment go on the last line printed? Not when there is none, and
    /// not when that line already ends in a comment, which would swallow this one.
    fn can_trail(&self) -> bool {
        self.out.ends_with('\n')
            && !self.out.ends_with("\n\n")
            && self.out.len() != self.comment_end
    }

    /// `c` as it follows code: the comment, preceded by the column it was written at and
    /// the indentation of its line, between marks, for [`align_trailing_comments`].
    fn trailing_text(&self, c: Comment) -> String {
        let text = self.text(c.span).trim_end();
        let Some(mark) = self.mark else { return format!(" {text}") };
        let start = c.span.start as usize;
        let line_start = self.src[..start].rfind(['\n', '\r']).map_or(0, |i| i + 1);
        let before = &self.src[line_start..start];
        let column = before.chars().count();
        let indent = before.chars().take_while(|ch| *ch == ' ' || *ch == '\t').count();
        format!("{mark}{column},{indent}{mark}{text}")
    }

    /// Put `text`, from [`Self::trailing_text`], at the end of the last line printed.
    fn trail(&mut self, text: &str) {
        if self.out.ends_with('\n') {
            self.out.pop();
        }
        let opens = self.out.ends_with('{');
        self.out.push_str(text);
        self.out.push('\n');
        self.comment_end = self.out.len();
        if opens {
            self.opened_end = self.out.len();
        }
    }

    /// Did the author leave a blank line immediately before `offset`?
    fn blank_line_before(&self, offset: u32) -> bool {
        if self.synthetic.contains(&offset) && !self.consumed.borrow_mut().insert(offset) {
            return false;
        }
        let upto = &self.src[..offset as usize];
        let trimmed = upto.trim_end_matches([' ', '\t']);
        let mut newlines = 0;
        for c in trimmed.chars().rev() {
            match c {
                '\n' => newlines += 1,
                ' ' | '\t' | '\r' => {}
                _ => break,
            }
            if newlines >= 2 {
                return true;
            }
        }
        false
    }

    /// Comments, the author's blank line, docs and attributes: everything that comes
    /// before a declaration or a statement.
    fn prologue(&mut self, span: Span, docs: &Docs, attrs: &[Attr]) {
        let anchor = docs.first().map(|d| d.start).unwrap_or(span.start);
        self.emit_comments_before(anchor);
        if self.blank_line_before(anchor) {
            self.pending_blank = true;
        }
        self.docs_and_attrs(docs, attrs);
    }

    /// The doc comments and attributes of a declaration, a variant or a statement, with the
    /// comments written among them and between them and what they are of. Nothing printed those,
    /// so they came out inside the declaration's body (T-1489).
    fn docs_and_attrs(&mut self, docs: &Docs, attrs: &[Attr]) {
        let mut end = 0;
        for d in docs {
            self.emit_comments_before(d.start);
            let text = self.text(*d).trim_end().to_owned();
            self.line(&text);
            end = end.max(d.end);
        }
        for a in attrs {
            self.emit_comments_before(a.span.start);
            let rendered = self.attr(a);
            self.line(&rendered);
            end = end.max(a.span.end);
        }
        if end == 0 {
            return;
        }
        while let Some(c) = self.next_comment() {
            let between = self.src.get(end as usize..c.span.start as usize);
            if !between.is_some_and(|t| t.trim().is_empty()) {
                break;
            }
            self.emit_comments_before(c.span.start + 1);
            end = c.span.end;
        }
    }

    fn attr(&self, a: &Attr) -> String {
        if a.args.is_empty() {
            format!("#[{}]", a.name.name)
        } else {
            let args: Vec<String> = a.args.iter().map(|x| self.attr_arg(x)).collect();
            format!("#[{}({})]", a.name.name, args.join(", "))
        }
    }

    fn attr_arg(&self, a: &AttrArg) -> String {
        match a {
            AttrArg::Ident(i) => i.name.clone(),
            AttrArg::Literal(e) => self.expr(e),
            AttrArg::KeyValue { key, value } => format!("{} = {}", key.name, self.expr(value)),
            AttrArg::Nested(inner) => {
                let s = self.attr(inner);
                s.trim_start_matches("#[").trim_end_matches(']').to_owned()
            }
        }
    }

    // --- file and items ---------------------------------------------------

    fn file_ast(&mut self, ast: &SourceFileAst) {
        let mut first = true;
        for import in &ast.imports {
            self.emit_comments_before(import.span.start);
            if self.blank_line_before(import.span.start) {
                self.pending_blank = true;
            }
            let text = self.import(import);
            self.line(&text);
            self.emit_trailing_comment(import.span.end);
            first = false;
        }
        for item in &ast.items {
            if !first {
                self.pending_blank = true;
            }
            self.item(item);
            first = false;
        }
    }

    fn import(&self, i: &Import) -> String {
        match &i.kind {
            ImportKind::Module { path, alias } => format!(
                "import {}{}",
                dump::path_str(path),
                alias.as_ref().map(|a| format!(" as {}", a.name)).unwrap_or_default()
            ),
            ImportKind::Selective { path, names } => format!(
                "import {}::{{ {} }}",
                dump::path_str(path),
                names.iter().map(|n| n.name.as_str()).collect::<Vec<_>>().join(", ")
            ),
            ImportKind::Cpp { header, alias, .. } => format!(
                "import cpp {}{}",
                self.text(*header),
                alias.as_ref().map(|a| format!(" as {}", a.name)).unwrap_or_default()
            ),
            ImportKind::Error => "import <error>".to_owned(),
        }
    }

    /// A comment on its own line before an arm is that arm's, above its `case`. Left for the
    /// arm's body to place, it went inside the next arm with a body and, before an empty one,
    /// after the whole `switch`.
    fn switch_comments(&self, s: &mut String, before: u32) {
        for c in self.own_line_comments_before(before) {
            s.push_str(&indent_lines(&c));
            s.push('\n');
        }
    }

    fn switch_arm(&self, s: &mut String, arm: &SwitchArm) {
        self.switch_comments(s, arm.span.start);
        let pats: Vec<String> = arm
            .patterns
            .iter()
            .map(|p| match p {
                CasePat::Variant(VariantPat { name, binding: Some(b), mode, .. }) => {
                    format!("{}({}{})", name.name, mode.prefix(), b.name)
                }
                CasePat::Variant(v) => v.name.name.clone(),
                CasePat::Value(v) => self.head(v),
            })
            .collect();
        let head = format!("case {}", pats.join(", "));
        let body = self
            .compact_arm(&arm.body, head.chars().count())
            .unwrap_or_else(|| self.render_block(&arm.body));
        s.push_str(&indent_lines(&format!("{head} {body}")));
        s.push('\n');
    }

    fn switch_default(&self, s: &mut String, def: &Block) {
        // `def` is the block, so a comment above `default` starts before it.
        self.switch_comments(s, def.span.start);
        let body = self.compact_arm(def, "default".len()).unwrap_or_else(|| self.render_block(def));
        s.push_str(&indent_lines(&format!("default {body}")));
        s.push('\n');
    }

    /// `#if` among the cases of a `switch`, its branches' cases one level in (spec §12.10).
    fn switch_cfg(&self, s: &mut String, c: &CfgIf<SwitchCase>) {
        self.switch_comments(s, c.span.start);
        let mut out = String::new();
        let mut next = Some(c);
        while let Some(c) = next.take() {
            out.push_str(&format!("#if {} {{\n", dump::cfg_cond_str(&c.cond)));
            self.switch_branch(&mut out, &c.then, c.then_span);
            match &c.otherwise {
                Some(CfgElse::If(n)) => {
                    out.push_str("} #else ");
                    next = Some(n);
                }
                Some(CfgElse::Else { span, items }) => {
                    out.push_str("} #else {\n");
                    self.switch_branch(&mut out, items, *span);
                    out.push('}');
                }
                None => out.push('}'),
            }
        }
        s.push_str(&indent_lines(&out));
        s.push('\n');
    }

    fn switch_branch(&self, s: &mut String, items: &[SwitchCase], span: Span) {
        for x in items {
            match x {
                SwitchCase::Arm(arm) => self.switch_arm(s, arm),
                SwitchCase::Default(def) => self.switch_default(s, &def.body),
                SwitchCase::CfgIf(c) => self.switch_cfg(s, c),
                // A file with a syntax error is not formatted.
                SwitchCase::Error => {}
            }
        }
        // A comment written last inside the branch stays inside it.
        self.switch_comments(s, span.end.saturating_sub(1));
    }

    /// `#if` and its branches, each branch's contents laid out by `each` one level in
    /// (spec §12.10). `between` puts a blank line between two declarations, as at file scope.
    fn cfg_if<T>(&mut self, c: &CfgIf<T>, between: bool, each: &mut dyn FnMut(&mut Self, &T)) {
        self.cfg_chain("", c, between, each);
    }

    /// One `#if` of a chain, opened with `lead` — nothing for the first, `} #else ` for
    /// each that follows, so `} #else #if B {` is one line.
    fn cfg_chain<T>(
        &mut self,
        lead: &str,
        c: &CfgIf<T>,
        between: bool,
        each: &mut dyn FnMut(&mut Self, &T),
    ) {
        self.line(&format!("{lead}#if {} {{", dump::cfg_cond_str(&c.cond)));
        self.cfg_branch(&c.then, c.then_span, between, each);
        match &c.otherwise {
            Some(CfgElse::If(next)) => self.cfg_chain("} #else ", next, between, each),
            Some(CfgElse::Else { span, items }) => {
                self.line("} #else {");
                self.cfg_branch(items, *span, between, each);
                self.line("}");
            }
            None => self.line("}"),
        }
    }

    fn cfg_branch<T>(
        &mut self,
        items: &[T],
        span: Span,
        between: bool,
        each: &mut dyn FnMut(&mut Self, &T),
    ) {
        self.indent += 1;
        for (i, x) in items.iter().enumerate() {
            if between && i > 0 {
                self.pending_blank = true;
            }
            each(self, x);
        }
        // A comment written last inside the branch stays inside it.
        self.emit_comments_before(span.end.saturating_sub(1));
        self.pending_blank = false;
        self.indent -= 1;
    }

    fn item(&mut self, item: &Item) {
        self.prologue(item.span, &item.docs, &item.attrs);
        let vis = vis_str(item.vis);
        match &item.kind {
            ItemKind::CfgIf(c) => {
                self.cfg_if(c, true, &mut |f, i| f.item(i));
            }
            ItemKind::Fn(f) => self.fn_decl(vis, f),
            ItemKind::Struct(s) => {
                let base =
                    s.base.as_ref().map(|b| format!(" : {}", self.path(b))).unwrap_or_default();
                let view = if s.is_view { "view " } else { "" };
                let head = format!(
                    "{vis}{view}struct {}{}{base} {{",
                    s.name.name,
                    generics_str(&s.generics)
                );
                self.braced(&head, item.span, &s.members);
            }
            ItemKind::Union(u) => {
                self.line(&format!("{vis}union {}{} {{", u.name.name, generics_str(&u.generics)));
                self.indent += 1;
                for (i, v) in u.variants.iter().enumerate() {
                    self.prologue(v.span, &v.docs, &[]);
                    // `Point {}` declares a variant with no payload; a bare `Point` carries
                    // the struct of that name (spec §7.5), so the braces are kept.
                    if v.has_payload && v.fields.is_empty() {
                        self.line(&format!("{} {{}}", v.name.name));
                    } else if v.has_payload {
                        let fields: Vec<String> = v
                            .fields
                            .iter()
                            .map(|f| {
                                // A payload field's default is part of the program, as a
                                // struct field's is: it was dropped here, and with it the
                                // default (T-0236).
                                let default = f
                                    .default
                                    .as_ref()
                                    .map(|d| format!(" = {}", self.expr(d)))
                                    .unwrap_or_default();
                                let tag =
                                    f.tag.map(|s| format!(" {}", self.text(s))).unwrap_or_default();
                                format!("{}: {}{default}{tag}", f.name.name, self.ty(&f.ty))
                            })
                            .collect();
                        self.line(&format!("{} {{ {} }}", v.name.name, fields.join(", ")));
                    } else {
                        self.line(&v.name.name);
                    }
                    let next = u.variants.get(i + 1).map(|v| v.span);
                    self.before_next(next, |f| f.emit_trailing_comment(v.span.end));
                }
                // Methods follow the variants (spec §7.5), as they are in the tree.
                if !u.methods.is_empty() {
                    self.pending_blank = true;
                    self.members(&u.methods);
                }
                self.close(item.span);
            }
            ItemKind::Enum(e) => {
                let backing =
                    e.backing.as_ref().map(|t| format!(" : {}", self.ty(t))).unwrap_or_default();
                self.line(&format!("{vis}enum {}{} {{", e.name.name, backing));
                self.indent += 1;
                for (i, v) in e.variants.iter().enumerate() {
                    self.prologue(v.span, &v.docs, &[]);
                    match &v.value {
                        Some(val) => {
                            let s = format!("{} = {}", v.name.name, self.expr(val));
                            self.line(&s);
                        }
                        None => self.line(&v.name.name),
                    }
                    let next = e.variants.get(i + 1).map(|v| v.span);
                    self.before_next(next, |f| f.emit_trailing_comment(v.span.end));
                }
                self.close(item.span);
            }
            ItemKind::Events(e) => {
                let head = format!("{vis}events{} {{", generics_str(&e.generics));
                self.in_events = true;
                self.braced(&head, item.span, &e.items);
                self.in_events = false;
            }
            ItemKind::Trait(t) => {
                let head = format!(
                    "{vis}trait {}{}{} {{",
                    t.name.name,
                    generics_str(&t.generics),
                    traits_str(&t.supertraits)
                );
                self.braced(&head, item.span, &t.items);
            }
            ItemKind::Impl(i) => {
                let tr = i.trait_path.as_ref().map(|p| self.path(p)).unwrap_or_default();
                // `impl World { … }`, a struct's own methods, names no trait (spec §7.3).
                let head = if i.inherent {
                    format!("impl{} {} {{", generics_str(&i.generics), self.ty(&i.self_ty))
                } else {
                    format!("impl{} {tr} for {} {{", generics_str(&i.generics), self.ty(&i.self_ty))
                };
                self.braced(&head, item.span, &i.items);
            }
            ItemKind::Const(c) => {
                let ty = c.ty.as_ref().map(|t| format!(": {}", self.ty(t))).unwrap_or_default();
                let s = format!("{vis}const {}{} = {}", c.name.name, ty, self.expr(&c.value));
                self.line(&s);
                self.emit_trailing_comment(item.span.end);
            }
            ItemKind::Static(st) => {
                let s = format!(
                    "{vis}static {}: {} = {}",
                    st.name.name,
                    self.ty(&st.ty),
                    self.expr(&st.value)
                );
                self.line(&s);
                self.emit_trailing_comment(item.span.end);
            }
            // A macro's body and an invocation are token patterns whose layout is the
            // author's — a pattern's line breaks show the grammar's shape, and an
            // invocation's follow whatever syntax its macro invents — so both are kept as
            // written (spec §12).
            ItemKind::Macro(m) => {
                let body = self.text(m.body).to_owned();
                let s = format!("{vis}macro {} -> {} {}", m.name.name, m.kind.name, body);
                self.verbatim_block(&s);
                self.printed_as_written(m.body);
            }
            ItemKind::MacroInvocation(c) => {
                let raw = self.text(c.span).to_owned();
                self.verbatim_block(&raw);
                self.printed_as_written(c.span);
                self.emit_trailing_comment(c.span.end);
            }
            ItemKind::Error => self.line("/* <error> */"),
        }
        // `}  // why`, after a block as after a line.
        self.emit_trailing_comment(item.span.end);
    }

    /// `head`, which ends in `{`, its members and the `}`; `{}` where there is nothing between
    /// them, as `impl Save for Player {}` is written (T-0999).
    fn braced(&mut self, head: &str, span: Span, members: &[Member]) {
        if members.is_empty() && !self.comment_inside(span) {
            self.line(&format!("{head}}}"));
            return;
        }
        self.line(head);
        self.indent += 1;
        self.members(members);
        self.close(span);
    }

    /// The `}` that ends `span`, after the comments written last before it, which stay inside.
    fn close(&mut self, span: Span) {
        self.emit_comments_before(span.end.saturating_sub(1));
        self.pending_blank = false;
        self.indent -= 1;
        self.line("}");
    }

    /// The comments inside `span` are placed: they are in text just reproduced as written.
    /// Not the ones before it that are still waiting, as in `area(1, // the width` above a
    /// macro's invocation, which were passed over with them and lost (T-0826).
    fn printed_as_written(&self, span: Span) {
        self.as_written.borrow_mut().push(span);
    }

    /// The next comment still to be placed.
    fn next_comment(&self) -> Option<Comment> {
        loop {
            let c = *self.comments.get(self.next_comment.get())?;
            let as_written = self.as_written.borrow();
            if !as_written.iter().any(|s| s.start <= c.span.start && c.span.start < s.end) {
                return Some(c);
            }
            self.pass_comment();
        }
    }

    fn pass_comment(&self) {
        self.next_comment.set(self.next_comment.get() + 1);
    }

    /// Emit multi-line raw source, re-indenting only its first line.
    fn verbatim_block(&mut self, text: &str) {
        self.flush_blank();
        let mut lines = text.lines();
        if let Some(first) = lines.next() {
            self.write_indent();
            self.out.push_str(first);
            self.out.push('\n');
        }
        for l in lines {
            self.out.push_str(l);
            self.out.push('\n');
        }
    }

    fn members(&mut self, members: &[Member]) {
        // Consecutive fields get their types aligned, which is the style the language's
        // own samples use. The run ends at any non-field member or a blank line. The width
        // counts the visibility too, or a run mixing `pub` and private fields comes out ragged.
        let mut i = 0;
        while i < members.len() {
            let run_end = field_run_end(members, i, self);
            if run_end > i + 1 {
                let width = members[i..run_end]
                    .iter()
                    .filter_map(|m| match &m.kind {
                        MemberKind::Field(f) => Some(field_lhs(m.vis, f).chars().count()),
                        _ => None,
                    })
                    .max()
                    .unwrap_or(0);
                for k in i..run_end {
                    self.before_next(members.get(k + 1).map(|m| m.span), |f| {
                        f.member(&members[k], width);
                    });
                }
                i = run_end;
            } else {
                self.before_next(members.get(i + 1).map(|m| m.span), |f| f.member(&members[i], 0));
                i += 1;
            }
        }
    }

    /// Print one of several that may share a line, `a: i32, b: i32 // why`: a comment after the next
    /// one is the next one's.
    fn before_next(&mut self, next: Option<Span>, print: impl FnOnce(&mut Self)) {
        let ends = self.ends;
        self.ends = next.map_or(ends, |n| ends.min(n.start));
        print(self);
        self.ends = ends;
    }

    fn member(&mut self, m: &Member, align: usize) {
        self.prologue(m.span, &m.docs, &m.attrs);
        let vis = vis_str(m.vis);
        match &m.kind {
            MemberKind::CfgIf(c) => {
                self.cfg_if(c, false, &mut |f, x| f.member(x, 0));
            }
            MemberKind::Field(f) => {
                let lhs = field_lhs(m.vis, f);
                let pad = align.saturating_sub(lhs.chars().count());
                let default =
                    f.default.as_ref().map(|d| format!(" = {}", self.expr(d))).unwrap_or_default();
                let tag = f.tag.map(|s| format!(" {}", self.text(s))).unwrap_or_default();
                let s = format!("{lhs}:{} {}{default}{tag}", " ".repeat(pad), self.ty(&f.ty));
                self.line(&s);
                self.emit_trailing_comment(m.span.end);
            }
            MemberKind::Const(c) => {
                let ty = c.ty.as_ref().map(|t| format!(": {}", self.ty(t))).unwrap_or_default();
                let s = format!("{vis}const {}{} = {}", c.name.name, ty, self.expr(&c.value));
                self.line(&s);
                self.emit_trailing_comment(m.span.end);
            }
            MemberKind::Fn(f) => self.fn_decl(vis, f),
            MemberKind::Ctor(f) => self.special_member(vis, f),
            MemberKind::TypeAlias { is_view, name, bounds, ty } => {
                let s = format!(
                    "{vis}{}type {}{}{}",
                    if *is_view { "view " } else { "" },
                    name.name,
                    if bounds.is_empty() {
                        String::new()
                    } else {
                        format!(
                            ": {}",
                            bounds.iter().map(|b| self.path(b)).collect::<Vec<_>>().join(" + ")
                        )
                    },
                    ty.as_ref().map(|t| format!(" = {}", self.ty(t))).unwrap_or_default()
                );
                self.line(&s);
                self.emit_trailing_comment(m.span.end);
            }
            MemberKind::Tie(t) => {
                let s = format!("{vis}{}", dump::tie_decl_str(t));
                self.line(&s);
                self.emit_trailing_comment(m.span.end);
            }
            MemberKind::Error => self.line("/* <error member> */"),
        }
        self.emit_trailing_comment(m.span.end);
    }

    fn fn_decl(&mut self, vis: &str, f: &FnDecl) {
        // Not in its body, which may hold a function of its own.
        let event = std::mem::take(&mut self.in_events);
        let head = format!(
            "{vis}{}{}{}{}{}{}",
            if f.is_extern { "extern " } else { "" },
            dispatch_str(f.dispatch),
            if f.is_unsafe { "unsafe " } else { "" },
            if f.is_event() || event { "" } else { "fn " },
            f.name.name,
            generics_str(&f.generics)
        );
        self.signature(&head, f);
        self.in_events = event;
    }

    fn special_member(&mut self, vis: &str, f: &FnDecl) {
        let head = format!("{vis}{}", f.name.name);
        self.signature(&head, f);
    }

    /// `: UiElement(w)` — a constructor's base initialiser, which is part of what it
    /// means and so has to survive formatting (spec §7.3, 18.32).
    fn base_init(&mut self, f: &FnDecl) -> String {
        let Some(b) = &f.base_init else { return String::new() };
        let path = self.path(&b.path);
        let args: Vec<String> = b.args.iter().map(|a| self.expr(a)).collect();
        format!(" : {path}({})", args.join(", "))
    }

    fn signature(&mut self, head: &str, f: &FnDecl) {
        let mut params: Vec<String> = Vec::new();
        if let Some(s) = &f.self_param {
            params.push(if s.is_mut { "&mut self".to_owned() } else { "&self".to_owned() });
        }
        for p in &f.params {
            let default =
                p.default.as_ref().map(|d| format!(" = {}", self.expr(d))).unwrap_or_default();
            let dots = if p.variadic { ".." } else { "" };
            let tie = p
                .tie
                .as_ref()
                .map(|t| format!(" in {}", dump::tie_path_str(t)))
                .unwrap_or_default();
            let into = p.into.as_ref().map(|t| format!(" into @{}", t.name)).unwrap_or_default();
            let mutable = if p.is_mut { "mut " } else { "" };
            params.push(format!(
                "{mutable}{}: {dots}{}{tie}{into}{default}",
                p.name.name,
                self.ty(&p.ty)
            ));
        }
        // Fallibility is part of the signature, spelled on the arrow (spec §9.1): dropping
        // the `!` would change what the function means, not how it looks.
        let arrow = if f.fallible { "!->" } else { "->" };
        // A constructor has no return type, and its `: Base(…)` sits where one would
        // (spec §7.3); the two are never both present.
        let ret = match &f.ret {
            Some(t) => format!(" {arrow} {}", self.ty(t)),
            None if f.fallible => format!(" {arrow}"),
            None => self.base_init(f),
        };
        // Where a returned reference points, and what the function kills: part of what it
        // means, so they stay exactly as written (spec §6.7).
        let ret = format!(
            "{ret}{}{}{}{}",
            dump::in_str(&f.ret_ties),
            dump::kills_str(&f.kills, false),
            dump::sends_str(&f.sends),
            dump::lends_str(&f.lends, false)
        );
        let empty_body =
            f.body.as_ref().is_some_and(|b| b.stmts.is_empty() && !self.comment_inside(b.span));
        let open = match &f.body {
            Some(_) if empty_body => " {}",
            Some(_) => " {",
            None => "",
        };

        let inline = format!("{head}({}){ret}{open}", params.join(", "));
        if self.indent * INDENT.len() + inline.chars().count() <= self.style.max_width
            || params.is_empty()
        {
            self.line(&inline);
        } else {
            self.line(&format!("{head}("));
            self.indent += 1;
            for (i, p) in params.iter().enumerate() {
                let comma = if i + 1 < params.len() { "," } else { "" };
                self.line(&format!("{p}{comma}"));
            }
            self.indent -= 1;
            self.line(&format!("){ret}{open}"));
        }

        if let Some(body) = &f.body {
            if !empty_body {
                self.indent += 1;
                self.block_body(body);
                self.indent -= 1;
                self.line("}");
            }
        }
    }

    // --- statements -------------------------------------------------------

    fn block_body(&mut self, b: &Block) {
        // `{ return 1 }  // why`: the comment is after the block, not after its statement.
        let ends = std::mem::replace(&mut self.ends, b.span.end);
        for s in &b.stmts {
            self.stmt(s);
        }
        self.ends = ends;
        // Comments sitting at the end of the block, after the last statement.
        self.emit_comments_before(b.span.end);
    }

    fn stmt(&mut self, s: &Stmt) {
        self.prologue(s.span, &s.docs, &[]);

        match &s.kind {
            StmtKind::CfgIf(c) => {
                self.cfg_if(c, false, &mut |f, x| f.stmt(x));
            }
            StmtKind::Macro(c) => {
                let raw = self.text(c.span).to_owned();
                self.verbatim_block(&raw);
                self.printed_as_written(c.span);
                self.emit_trailing_comment(c.span.end);
            }
            StmtKind::Let(l) => {
                let ty = l.ty.as_ref().map(|t| format!(": {}", self.ty(t))).unwrap_or_default();
                let init =
                    l.init.as_ref().map(|e| format!(" = {}", self.expr(e))).unwrap_or_default();
                let text = format!(
                    "let {}{}{ty}{init}",
                    if l.mutable { "mut " } else { "" },
                    dump::pat_str(&l.pat)
                );
                // Multi-line when the value is a block, an `if` or a `switch`: every line
                // needs the statement's indentation, not only the first.
                self.emit_multiline(&text);
                self.emit_trailing_comment(s.span.end);
            }
            StmtKind::Assign { target, op, value } => {
                let text = format!("{} {} {}", self.expr(target), op.as_str(), self.expr(value));
                self.emit_multiline(&text);
                self.emit_trailing_comment(s.span.end);
            }
            StmtKind::Expr(e) => {
                self.expr_stmt(e);
                self.emit_trailing_comment(s.span.end);
            }
            StmtKind::While(w) => {
                let label = w.label.as_ref().map(|l| format!("{}: ", l.name)).unwrap_or_default();
                let text = if w.is_loop {
                    format!("{label}loop {{")
                } else {
                    format!("{label}while {} {{", self.head(&w.cond))
                };
                // A closure in the condition may span lines, each at the statement's indent.
                self.emit_multiline(&text);
                self.indent += 1;
                self.block_body(&w.body);
                self.indent -= 1;
                self.line("}");
            }
            StmtKind::For(f) => {
                let label = f.label.as_ref().map(|l| format!("{}: ", l.name)).unwrap_or_default();
                let binds: Vec<String> = f.bindings.iter().map(dump::for_binding_str).collect();
                let parallel = match &f.parallel {
                    Some(_) => format!("{} ", self.parallel_word(&f.at_most)),
                    None => String::new(),
                };
                let into = match &f.into {
                    Some(all) => format!(" into {}", self.expr(all)),
                    None => String::new(),
                };
                let text = format!(
                    "{label}{parallel}for {} in {}{into} {{",
                    binds.join(", "),
                    self.head(&f.iter)
                );
                // A closure in the head, `xs.filter(fn(x) { … })`, may span lines (T-0447).
                self.emit_multiline(&text);
                self.indent += 1;
                self.block_body(&f.body);
                self.indent -= 1;
                self.line("}");
            }
            StmtKind::FieldFor(f) => {
                self.line(&format!("{} {{", dump::field_for_str(f)));
                self.indent += 1;
                self.block_body(&f.body);
                self.indent -= 1;
                self.line("}");
            }
            StmtKind::Profile(p) => {
                self.emit_multiline(&format!("#profile({}) {{", self.expr(&p.name)));
                self.indent += 1;
                self.block_body(&p.body);
                self.indent -= 1;
                self.line("}");
            }
            StmtKind::Parallel { at_most, body } => {
                self.emit_multiline(&format!("{} {{", self.parallel_word(at_most)));
                self.indent += 1;
                self.block_body(body);
                self.indent -= 1;
                self.line("}");
            }
            StmtKind::Defer(inner) => {
                // `defer` takes a statement, so render the inner one and prefix it. The
                // pending blank line has to be settled first, or it lands between `defer`
                // and its statement.
                // So do the comments between them, or they were cut out of the middle of
                // what was printed (T-0826).
                for c in self.own_line_comments_before(inner.span.start) {
                    self.emit_multiline(&c);
                    self.comment_end = self.out.len();
                }
                self.flush_blank();
                let mark = self.out.len();
                let indent_at = self.indent;
                self.stmt(inner);
                let ended_in_comment = self.comment_end == self.out.len();
                let rendered = self.out.split_off(mark);
                let prefix = INDENT.repeat(indent_at);
                let body = rendered.strip_prefix(&prefix).unwrap_or(&rendered).to_owned();
                self.write_indent();
                self.out.push_str("defer ");
                self.out.push_str(&body);
                if ended_in_comment {
                    self.comment_end = self.out.len();
                }
            }
            StmtKind::Item(item) => self.item(item),
            StmtKind::Ignore => self.line("ignore"),
            StmtKind::Error => self.line("/* <error> */"),
        }
    }

    /// Statement-position expressions whose bodies are blocks print multi-line.
    fn expr_stmt(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::If(_) | ExprKind::Switch(_) | ExprKind::Block(_) | ExprKind::Unsafe(_) => {
                let text = self.expr(e);
                self.emit_multiline(&text);
            }
            _ => {
                let text = self.expr(e);
                self.emit_multiline(&text);
            }
        }
    }

    /// Write pre-rendered text that may already contain newlines, indenting each line.
    /// A line left empty — a paragraph break inside a nested block — stays empty rather
    /// than collecting trailing whitespace.
    fn emit_multiline(&mut self, text: &str) {
        self.flush_blank();
        for l in text.split('\n') {
            if !l.is_empty() {
                self.write_indent();
                self.out.push_str(l);
            }
            self.out.push('\n');
        }
    }

    // --- types and expressions --------------------------------------------

    fn ty(&self, t: &Type) -> String {
        match &t.kind {
            TypeKind::Array { size, elem } => {
                format!("[{}]{}", self.expr(size), self.ty(elem))
            }
            TypeKind::Slice { mutable, elem } => {
                format!("[]{}{}", if *mutable { "mut " } else { "" }, self.ty(elem))
            }
            TypeKind::Ptr { mutable, inner } => {
                format!("^{}{}", if *mutable { "mut " } else { "" }, self.ty(inner))
            }
            TypeKind::OwnPtr { mutable, inner } => {
                format!("own ^{}{}", if *mutable { "mut " } else { "" }, self.ty(inner))
            }
            TypeKind::Ref { mutable, inner } => {
                format!("&{}{}", if *mutable { "mut " } else { "" }, self.ty(inner))
            }
            TypeKind::Optional(i) => format!("{}?", self.ty(i)),
            TypeKind::Expand(i, per) => match per {
                Some(p) => format!("..{} per {}", self.ty(i), self.ty(p)),
                None => format!("..{}", self.ty(i)),
            },
            TypeKind::Group(inner) => format!("({})", self.ty(inner)),
            TypeKind::Tuple(elems) => {
                if let [one] = &elems[..] {
                    if !matches!(one.kind, TypeKind::Expand(..)) {
                        return format!("({},)", self.ty(one));
                    }
                }
                format!("({})", elems.iter().map(|e| self.ty(e)).collect::<Vec<_>>().join(", "))
            }
            TypeKind::Fn {
                params,
                param_names,
                ret,
                fallible,
                ret_ties,
                kills,
                sends,
                lends,
                main_thread,
                is_unsafe,
                view,
            } => {
                format!(
                    "{}{}{}fn({}){}{}{}{}{}",
                    if *main_thread { "#[main_thread] " } else { "" },
                    if *is_unsafe { "unsafe " } else { "" },
                    if *view { "view " } else { "" },
                    params
                        .iter()
                        .zip(param_names)
                        .map(|(p, n)| match n {
                            Some(n) => format!("{}: {}", n.name, self.ty(p)),
                            None => self.ty(p),
                        })
                        .collect::<Vec<_>>()
                        .join(", "),
                    ret.as_ref()
                        .map(|r| format!(
                            " {} {}",
                            if *fallible { "!->" } else { "->" },
                            self.ty(r)
                        ))
                        .unwrap_or_default(),
                    dump::in_str(ret_ties),
                    dump::kills_str(kills, true),
                    dump::sends_in(sends, true),
                    dump::lends_str(lends, true)
                )
            }
            TypeKind::Path(p) => self.path(p),
            TypeKind::Const(inner) => format!("const {}", self.ty(inner)),
            TypeKind::SelfType => "Self".to_owned(),
            TypeKind::Error => "/* <error type> */".to_owned(),
        }
    }

    fn path(&self, p: &Path) -> String {
        p.segments
            .iter()
            .map(|s| {
                if s.generics.is_empty() {
                    s.name.name.clone()
                } else {
                    let args: Vec<String> = s.generics.iter().map(|g| self.ty(g)).collect();
                    format!("{}<{}>", s.name.name, args.join(", "))
                }
            })
            .collect::<Vec<_>>()
            .join("::")
    }

    /// `e` where a struct literal may be written as it is: a statement, or between brackets.
    fn expr(&self, e: &Expr) -> String {
        self.expr_where(e, false)
    }

    /// `parallel`, or `parallel(n)` with the most threads that run it (spec §22.3).
    fn parallel_word(&self, at_most: &Option<Box<Expr>>) -> String {
        match at_most {
            Some(n) => format!("parallel({})", self.expr(n)),
            None => "parallel".to_owned(),
        }
    }

    /// `e` right before a block's `{`, as [`Printer::in_head`] says.
    fn head(&self, e: &Expr) -> String {
        self.expr_where(e, true)
    }

    fn expr_where(&self, e: &Expr, in_head: bool) -> String {
        let outer = self.in_head.replace(in_head);
        let text = self.expr_prec(e, 0);
        self.in_head.set(outer);
        text
    }

    /// Render `e`, parenthesising it when its own precedence is looser than `min`.
    fn expr_prec(&self, e: &Expr, min: u8) -> String {
        let literal =
            matches!(e.kind, ExprKind::StructLit { .. } | ExprKind::DotInfer { init: Some(_), .. });
        if expr_precedence(e) < min || (literal && self.in_head.get()) {
            let outer = self.in_head.replace(false);
            let body = self.expr_inner(e);
            self.in_head.set(outer);
            format!("({body})")
        } else {
            self.expr_inner(e)
        }
    }

    fn expr_inner(&self, e: &Expr) -> String {
        match &e.kind {
            ExprKind::RawStr(v) => match self.raw_break {
                Some(b) => v.replace('\n', &b.to_string()),
                None => v.clone(),
            },
            ExprKind::Int(v) | ExprKind::Float(v) | ExprKind::Str(v) | ExprKind::Char(v) => {
                v.clone()
            }
            ExprKind::Bool(b) => b.to_string(),
            ExprKind::Null => "null".to_owned(),
            ExprKind::Type(ty) => self.ty(ty),
            ExprKind::None => "none".to_owned(),
            ExprKind::Path(p) => self.path(p),
            ExprKind::DotInfer { name, init } => match init {
                Some(fields) => format!(".{}{}", name.name, self.struct_body(fields)),
                None => format!(".{}", name.name),
            },
            ExprKind::DotLit(fields) => format!(".{}", self.struct_body(fields)),
            ExprKind::ArrayLit(elems) => self.array_lit(e.span, elems),
            ExprKind::StructLit { path, fields } => {
                format!("{}{}", self.path(path), self.struct_body(fields))
            }
            ExprKind::Call { callee, args } => {
                let rendered: Vec<String> = args.iter().map(|a| self.expr(a)).collect();
                format!("{}({})", self.expr_prec(callee, 14), rendered.join(", "))
            }
            ExprKind::Index { base, index } => {
                format!("{}[{}]", self.expr_prec(base, 14), self.expr(index))
            }
            ExprKind::Field { base, name, generics } if generics.is_empty() => {
                format!("{}.{}", self.expr_prec(base, 14), name.name)
            }
            ExprKind::Field { base, name, generics } => {
                let args: Vec<String> = generics.iter().map(|g| self.ty(g)).collect();
                format!("{}.{}<{}>", self.expr_prec(base, 14), name.name, args.join(", "))
            }
            ExprKind::Unary { op, operand } => {
                format!("{}{}", op.as_str(), self.expr_prec(operand, 13))
            }
            ExprKind::Binary { op, lhs, rhs } => {
                let (mut l, mut r) = binary_prec(*op);
                // Comparison is non-associative (§11.1): `(a == b) == c` keeps its
                // parentheses, since `a == b == c` does not parse.
                if matches!(
                    op,
                    BinaryOp::Eq
                        | BinaryOp::Ne
                        | BinaryOp::Lt
                        | BinaryOp::Gt
                        | BinaryOp::Le
                        | BinaryOp::Ge
                ) {
                    l = r;
                }
                // `(n as i32) < m`: a left operand whose last part is a cast keeps its
                // parentheses before `<`. Bare, the parser reads `<` after a cast's type as
                // generic arguments when they close (spec §11.1), so whether the output
                // re-reads the same would depend on what follows; with them it always does.
                // The other operators after a type do not read as anything else.
                if *op == BinaryOp::Lt && ends_in_cast(lhs) {
                    l = 16;
                }
                // `(a & b) == c`: a bitwise operand of a comparison keeps its parentheses,
                // which the parser requires (DZ0222, spec §11.1), though they change nothing.
                if op.is_comparison() {
                    let bitwise = |e: &Expr| {
                        matches!(
                            e.kind,
                            ExprKind::Binary {
                                op: BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor,
                                ..
                            }
                        )
                    };
                    if bitwise(lhs) {
                        l = 16;
                    }
                    if bitwise(rhs) {
                        r = 16;
                    }
                }
                format!("{} {} {}", self.expr_prec(lhs, l), op.as_str(), self.expr_prec(rhs, r))
            }
            ExprKind::Cast { expr, ty } => {
                format!("{} as {}", self.expr_prec(expr, 12), self.ty(ty))
            }
            ExprKind::Range { start, end, inclusive } => format!(
                "{}{}{}",
                start.as_ref().map(|s| self.expr_prec(s, 6)).unwrap_or_default(),
                if *inclusive { "..=" } else { ".." },
                end.as_ref()
                    .map(|s| match (&s.kind, start) {
                        // `..row_of(e) or return false`: a leading `..` takes the `or` with
                        // its operand, as the parser reads it (T-0520).
                        (ExprKind::Or { .. }, None) => self.expr_prec(s, 0),
                        _ => self.expr_prec(s, 6),
                    })
                    .unwrap_or_default()
            ),
            ExprKind::Ref { mutable, expr } => {
                format!("&{}{}", if *mutable { "mut " } else { "" }, self.expr_prec(expr, 13))
            }
            ExprKind::Deref(inner) => format!("{}^", self.expr_prec(inner, 14)),
            ExprKind::Move(inner) => format!("move({})", self.expr(inner)),
            ExprKind::Or { expr, clause } => {
                // The operand first: it comes first in the source, and rendering is also
                // where the comments inside a block are placed, in order.
                let operand = self.expr_prec(expr, 1);
                let c = match clause.as_ref() {
                    OrClause::Value(v) => self.expr_prec(v, 2),
                    OrClause::Block { binding, body } => self.closure_block(binding, body),
                    OrClause::Ignore(_) => "ignore".to_owned(),
                    OrClause::Unreachable(_) => "unreachable".to_owned(),
                };
                format!("{operand} or {c}")
            }
            ExprKind::Block(b) => self.render_block(b),
            ExprKind::Unsafe(b) => format!("unsafe {}", self.render_block(b)),
            ExprKind::Closure(c) => {
                let params: Vec<String> = c
                    .params
                    .iter()
                    .map(|p| match &p.ty {
                        Some(t) => format!("{}: {}", p.name.name, self.ty(t)),
                        None => p.name.name.clone(),
                    })
                    .collect();
                let arrow = if c.fallible { "!->" } else { "->" };
                let ret =
                    c.ret.as_ref().map(|r| format!(" {arrow} {}", self.ty(r))).unwrap_or_default();
                let head = format!("fn({}){ret}", params.join(", "));
                // A comment still waiting is printed in the block, from before it or inside.
                let holds_comment =
                    self.next_comment().is_some_and(|x| x.span.start < c.body.span.end);
                let block = self.render_block(&c.body);
                // One statement, `fn(a, b) { return a.hp < b.hp }`, stays on its line when
                // it fits, as a short arm does (spec §7.8, D-0133).
                let lines: Vec<&str> = block.lines().collect();
                let one = (c.body.stmts.len() == 1 && lines.len() == 3 && !holds_comment)
                    .then(|| format!("{{ {} }}", lines[1].trim()));
                let width = |b: &str| (self.indent + 1) * INDENT.len() + head.len() + 1 + b.len();
                match one {
                    Some(b) if width(&b) <= self.style.max_width => format!("{head} {b}"),
                    _ => format!("{head} {block}"),
                }
            }
            ExprKind::If(i) => {
                let head = match &i.binding {
                    Some(b) => format!(
                        "if let {}{}{} = {}",
                        b.mode.prefix(),
                        if b.mutable { "mut " } else { "" },
                        b.pat.as_ref().map_or_else(|| b.name.name.clone(), dump::pat_str),
                        self.head(&i.cond)
                    ),
                    None => format!("if {}", self.head(&i.cond)),
                };
                let mut s = format!("{head} {}", self.render_block(&i.then));
                if let Some(e) = &i.else_branch {
                    s.push_str(" else ");
                    s.push_str(&self.expr_inner(e));
                }
                s
            }
            ExprKind::Switch(sw) => {
                let mut s = format!("switch {} {{", self.head(&sw.subject));
                // `switch x { // why` — or the first `case` would take it as its own.
                // Not one after the whole of a `switch` written on one line.
                let first = sw.arms.first().map(|a| a.span.start);
                let first = first.or(sw.default.as_ref().map(|d| d.at.start));
                let cfg = sw.conditional.first().map(|(_, c)| c.span.start);
                let first = first.into_iter().chain(cfg).min();
                if self.next_comment().is_some_and(|c| c.span.start < first.unwrap_or(e.span.end)) {
                    s.push_str(
                        &self.take_trailing_comment(sw.subject.span.end).unwrap_or_default(),
                    );
                }
                s.push('\n');
                let mut conditional = sw.conditional.iter().peekable();
                for (i, arm) in sw.arms.iter().enumerate() {
                    while let Some((_, c)) = conditional.next_if(|(at, _)| *at <= i) {
                        self.switch_cfg(&mut s, c);
                    }
                    self.switch_arm(&mut s, arm);
                }
                for (_, c) in conditional {
                    self.switch_cfg(&mut s, c);
                }
                for def in sw.default.iter().chain(&sw.again) {
                    self.switch_default(&mut s, &def.body);
                }
                // After the last arm, before the `}`.
                self.switch_comments(&mut s, e.span.end);
                s.push('}');
                s
            }
            ExprKind::Return(v) => match v {
                Some(v) => format!("return {}", self.expr_prec(v, 0)),
                None => "return".to_owned(),
            },
            ExprKind::Break { label } => match label {
                Some(l) => format!("break {}", l.name),
                None => "break".to_owned(),
            },
            ExprKind::Continue { label } => match label {
                Some(l) => format!("continue {}", l.name),
                None => "continue".to_owned(),
            },
            ExprKind::Intrinsic { name, args } => {
                let a: Vec<String> = args.iter().map(|x| self.expr(x)).collect();
                if FORMAT_MACROS.contains(&name.name.as_str()) {
                    format!("{}!({})", name.name, a.join(", "))
                } else if args.is_empty() {
                    format!("#{}", name.name)
                } else {
                    format!("#{}({})", name.name, a.join(", "))
                }
            }
            ExprKind::MacroCall(c) => {
                self.printed_as_written(c.span);
                // As written, its later lines made relative to the line it starts on: the
                // statement around it indents every line it prints, so keeping them
                // absolute would push them further right on each pass.
                let start = c.span.start as usize;
                let line_start = self.src[..start].rfind('\n').map_or(0, |n| n + 1);
                let base: String = self.src[line_start..start]
                    .chars()
                    .take_while(|ch| *ch == ' ' || *ch == '\t')
                    .collect();
                let text = self.text(c.span);
                let mut lines = text.split('\n');
                let mut out = lines.next().unwrap_or("").to_owned();
                for l in lines {
                    out.push('\n');
                    out.push_str(l.strip_prefix(base.as_str()).unwrap_or(l));
                }
                out
            }
            ExprKind::Tuple(elems) => {
                let e: Vec<String> = elems.iter().map(|x| self.expr(x)).collect();
                if e.len() == 1 {
                    format!("({},)", e[0])
                } else {
                    format!("({})", e.join(", "))
                }
            }
            ExprKind::Pair { key, value } => format!("{}: {}", self.expr(key), self.expr(value)),
            ExprKind::Named { name, value } => format!("{}: {}", name.name, self.expr(value)),
            ExprKind::Error => "/* <error> */".to_owned(),
        }
    }

    /// `[a, b, c]` on one line, unless a comment is written inside it: then one element to a
    /// line, each comment where it was, after its element or on a line of its own above it
    /// (T-0092). A table of rows with a comment each, a palette or a chord progression, is
    /// how such a literal is documented, and joining it moved every comment past the end.
    fn array_lit(&self, span: Span, elems: &[Expr]) -> String {
        if !self.comment_inside(span) {
            let rendered: Vec<String> = elems.iter().map(|x| self.expr(x)).collect();
            let inline = format!("[{}]", rendered.join(", "));
            // Past the width, one element to a line, as a struct literal breaks (T-0308 row
            // 8): eight `Point`s on one line were 280 columns. An element over several lines
            // is judged by the line the array starts on: kept inline for that alone, four
            // strings before a `format!` with an `if` in it were 250 columns (T-0333).
            let first_line = inline.split('\n').next().unwrap_or("");
            if first_line.chars().count() + self.indent * INDENT.len() <= self.style.max_width
                || elems.len() < 2
            {
                return inline;
            }
            let mut s = "[\n".to_owned();
            for r in &rendered {
                s.push_str(&indent_lines(&format!("{r},")));
                s.push('\n');
            }
            s.push(']');
            return s;
        }
        let mut s = "[".to_owned();
        // A comment after the `[` itself stays on its line; one after a first element on
        // that line is the element's.
        let first = elems.first().map_or(span.end, |x| x.span.start);
        if self.next_comment().is_some_and(|c| c.span.start < first) {
            if let Some(text) = self.take_trailing_comment(span.start) {
                s.push_str(&text);
            }
        }
        s.push('\n');
        for x in elems {
            for c in self.own_line_comments_before(x.span.start) {
                s.push_str(&indent_lines(&c));
                s.push('\n');
            }
            let mut line = format!("{},", self.expr(x));
            if let Some(text) = self.take_trailing_comment(x.span.end) {
                line.push_str(&text);
            }
            s.push_str(&indent_lines(&line));
            s.push('\n');
        }
        // What is written after the last element, before the `]`.
        for c in self.own_line_comments_before(span.end) {
            s.push_str(&indent_lines(&c));
            s.push('\n');
        }
        s.push(']');
        s
    }

    /// The comments still to be placed that start before `offset`, as the lines they are
    /// printed as, each passed over: a comment inside an expression laid out over several
    /// lines, which goes on a line of its own.
    fn own_line_comments_before(&self, offset: u32) -> Vec<String> {
        let mut out = Vec::new();
        while let Some(c) = self.next_comment() {
            if c.span.start >= offset {
                break;
            }
            self.pass_comment();
            out.push(match c.kind {
                CommentKind::Line => self.text(c.span).trim_end().to_owned(),
                CommentKind::Block => self.block_comment(c),
            });
        }
        out
    }

    fn struct_body(&self, fields: &[FieldInit]) -> String {
        if fields.is_empty() {
            return "{}".to_owned();
        }
        let rendered: Vec<String> = fields
            .iter()
            .map(|f| match &f.name {
                Some(n) => format!("{}: {}", n.name, self.expr(&f.value)),
                None => self.expr(&f.value),
            })
            .collect();
        let inline = format!("{{ {} }}", rendered.join(", "));
        if inline.chars().count() + self.indent * INDENT.len() <= self.style.max_width
            && !inline.contains('\n')
        {
            inline
        } else {
            let mut s = "{\n".to_owned();
            for r in &rendered {
                s.push_str(&indent_lines(&format!("{r},")));
                s.push('\n');
            }
            s.push('}');
            s
        }
    }

    /// An arm's block on its `case` line, `{ Kind::Rat }`, when the project keeps short arms
    /// compact (D-0133): its one statement is a value — a literal, a name, a variant, a
    /// struct literal, a field, or an operator or cast of those — with no comment inside, and
    /// the line fits. A call or a `return` keeps its lines, so what has an effect, or leaves,
    /// stands on a line of its own. `head` is the `case …` before it.
    fn compact_arm(&self, b: &Block, head: usize) -> Option<String> {
        if !self.style.compact_arms || b.stmts.len() != 1 || self.comment_inside(b.span) {
            return None;
        }
        let stmt = &b.stmts[0];
        let StmtKind::Expr(e) = &stmt.kind else { return None };
        if !stmt.docs.is_empty() || !is_plain_value(e) {
            return None;
        }
        let v = self.expr(e);
        let body = format!("{{ {v} }}");
        // The arm sits one indent in from the `switch`.
        let width = (self.indent + 1) * INDENT.len() + head + 1 + body.chars().count();
        (width <= self.style.max_width && !body.contains('\n')).then_some(body)
    }

    fn render_block(&self, b: &Block) -> String {
        if b.stmts.is_empty() && !self.comment_inside(b.span) {
            return "{}".to_owned();
        }
        // Nested blocks inside an expression are rendered by re-entering a sub-printer, so
        // statement layout is identical wherever a block appears. It shares the comment
        // cursor, so the comments written inside the block land inside it. It starts on the
        // `{`, so a comment written after that is kept there.
        let mut sub = Printer {
            file: self.file,
            src: self.src,
            comments: self.comments,
            synthetic: self.synthetic,
            consumed: self.consumed,
            next_comment: self.next_comment,
            as_written: self.as_written,
            mark: self.mark,
            raw_break: self.raw_break,
            out: "{\n".to_owned(),
            indent: 0,
            pending_blank: false,
            comment_end: usize::MAX,
            opened_end: usize::MAX,
            in_head: Cell::new(false),
            in_events: false,
            ends: b.span.end,
            style: self.style,
        };
        sub.block_body(b);
        let (open, body) = sub.out.split_once('\n').unwrap_or_default();
        let mut s = format!("{open}\n");
        if !body.is_empty() {
            for l in body.trim_end_matches('\n').split('\n') {
                if !l.is_empty() {
                    s.push_str(INDENT);
                    s.push_str(l);
                }
                s.push('\n');
            }
        }
        s.push('}');
        s
    }

    /// Is a comment still to be placed inside `span`? An otherwise empty block holding one
    /// must not print as `{}`, which would lose it.
    fn comment_inside(&self, span: Span) -> bool {
        self.comments[self.next_comment.get()..]
            .iter()
            .take_while(|c| c.span.start < span.end)
            .any(|c| span.start <= c.span.start)
    }

    fn closure_block(&self, binding: &Option<Ident>, body: &Block) -> String {
        let rendered = self.render_block(body);
        match binding {
            Some(b) => {
                // `{ it -> ...` — splice the binding in after the opening brace, and before
                // any comment written after it.
                if rendered == "{}" {
                    format!("{{ {} -> }}", b.name)
                } else if let Some(rest) = rendered.strip_prefix('{') {
                    format!("{{ {} ->{}", b.name, rest)
                } else {
                    rendered
                }
            }
            None => rendered,
        }
    }
}

// --- the check --------------------------------------------------------------

/// [`format_with`], held to invariant 10: the text it gives parses to the same tree and has
/// every comment, or it is not given (T-0826). The error says what would have changed. A fault
/// of the formatter then costs a file its formatting, never its contents.
pub fn format_checked(
    file: &SourceFile,
    ast: &SourceFileAst,
    comments: &[Comment],
    style: Style,
) -> Result<String, &'static str> {
    format_checked_against(file, ast, comments, comments, style)
}

/// [`format_checked`], told of `comments` and held to `all`: a test's way to a formatter that
/// loses one.
#[doc(hidden)]
pub fn format_checked_against(
    file: &SourceFile,
    ast: &SourceFileAst,
    comments: &[Comment],
    all: &[Comment],
    style: Style,
) -> Result<String, &'static str> {
    let out = format_with(file, ast, comments, style);
    if out == file.text() {
        return Ok(out);
    }
    let id = dz_span::FileId(0);
    let lexed = dz_lex::lex(id, &out);
    let parsed = dz_parse::parse(id, &out, &lexed.tokens);
    if lexed.diagnostics.has_errors() || parsed.diagnostics.has_errors() {
        return Err("the result does not parse");
    }
    if dump::dump(&out, &parsed.ast) != dump::dump(file.text(), ast) {
        return Err("the result is another program");
    }
    // By their words, in any order: a comment may move with what it is about.
    let words = |src: &str, comments: &[Comment]| {
        let mut all: Vec<String> = comments
            .iter()
            .map(|c| src[c.span.range()].split_whitespace().collect::<Vec<_>>().join(" "))
            .collect();
        all.sort();
        all
    };
    if words(&out, &lexed.comments) != words(file.text(), all) {
        return Err("the result loses a comment");
    }
    Ok(out)
}

// --- helpers ---------------------------------------------------------------

/// Place every trailing comment, now that the lines it follows are final. Each keeps the
/// column it was written at, counted from its line's indentation so that it moves with a
/// re-indented line, but never comes closer than one space to the code. Adjacent lines
/// whose comments were written at one column stay aligned, at the column the widest needs:
/// the README's samples line their comments up, and re-indenting must not undo that.
fn align_trailing_comments(out: &str, mark: char) -> String {
    struct Trailing<'s> {
        code: &'s str,
        comment: &'s str,
        written_at: usize,
        wants: usize,
    }
    let lines: Vec<&str> = out.split('\n').collect();
    let trailing: Vec<Option<Trailing>> = lines
        .iter()
        .map(|l| {
            let (code, rest) = l.split_once(mark)?;
            let (place, comment) = rest.split_once(mark)?;
            let (column, indent) = place.split_once(',')?;
            let (column, indent): (usize, usize) = (column.parse().ok()?, indent.parse().ok()?);
            let code = code.trim_end();
            let own_indent = code.len() - code.trim_start_matches(' ').len();
            let wants = (own_indent + column.saturating_sub(indent)).max(code.chars().count() + 1);
            Some(Trailing { code, comment, written_at: column, wants })
        })
        .collect();

    let mut result = String::with_capacity(out.len());
    let mut i = 0;
    while i < lines.len() {
        if i > 0 {
            result.push('\n');
        }
        let Some(first) = &trailing[i] else {
            result.push_str(lines[i]);
            i += 1;
            continue;
        };
        let mut end = i + 1;
        while trailing
            .get(end)
            .is_some_and(|t| t.as_ref().is_some_and(|t| t.written_at == first.written_at))
        {
            end += 1;
        }
        let column = trailing[i..end].iter().flatten().map(|t| t.wants).max().unwrap_or(0);
        for (k, t) in trailing[i..end].iter().flatten().enumerate() {
            if k > 0 {
                result.push('\n');
            }
            let pad = column - t.code.chars().count();
            result.push_str(t.code);
            result.push_str(&" ".repeat(pad));
            result.push_str(t.comment);
        }
        i = end;
    }
    result
}

/// End of a run of consecutive fields with no blank line between them.
fn field_run_end(members: &[Member], start: usize, p: &Printer<'_>) -> usize {
    let mut i = start;
    while i < members.len() {
        let is_field = matches!(members[i].kind, MemberKind::Field(_));
        if !is_field {
            break;
        }
        // A blank line ends the alignment group, as does a doc comment or attribute.
        if i > start
            && (p.blank_line_before(members[i].span.start)
                || !members[i].docs.is_empty()
                || !members[i].attrs.is_empty())
        {
            break;
        }
        i += 1;
    }
    i
}

fn indent_lines(text: &str) -> String {
    text.split('\n')
        .map(|l| if l.is_empty() { l.to_owned() } else { format!("{INDENT}{l}") })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Everything a field writes before its `:`, which is what a run of fields aligns on.
fn field_lhs(vis: Vis, f: &Field) -> String {
    let own = if f.is_own { "own " } else { "" };
    format!("{}{own}{}", vis_str(vis), f.name.name)
}

fn vis_str(v: Vis) -> &'static str {
    match v {
        Vis::Private => "",
        Vis::Protected => "protected ",
        Vis::Module => "pub(module) ",
        Vis::Public => "pub ",
    }
}

/// `virtual ` / `override ` — part of what a method means, so it survives formatting
/// (spec §7.3, 18.32).
fn dispatch_str(d: Dispatch) -> &'static str {
    match d {
        Dispatch::Static => "",
        Dispatch::Virtual => "virtual ",
        Dispatch::Override => "override ",
    }
}

fn generics_str(g: &Generics) -> String {
    if g.is_empty() {
        return String::new();
    }
    let params: Vec<String> = g
        .params
        .iter()
        .map(|p| {
            let dots = if p.is_pack { ".." } else { "" };
            let mut s = if p.is_view {
                format!("view {dots}{}", p.name.name)
            } else if p.is_ref {
                format!("ref {}", p.name.name)
            } else {
                format!("{dots}{}", p.name.name)
            };
            if !p.bounds.is_empty() {
                let b: Vec<String> = p.bounds.iter().map(dump::path_str).collect();
                s = format!("{s}: {}", b.join(" + "));
            }
            if let Some(d) = &p.default {
                s = format!("{s} = {}", dump::type_str(d));
            }
            s
        })
        .collect();
    format!("<{}>", params.join(", "))
}

fn traits_str(traits: &[Path]) -> String {
    if traits.is_empty() {
        String::new()
    } else {
        format!(" : {}", traits.iter().map(dump::path_str).collect::<Vec<_>>().join(" + "))
    }
}

/// Precedence of an expression's outermost operator, mirroring spec §11.1. Used to decide
/// where parentheses are required so re-parsing yields the same tree.
fn expr_precedence(e: &Expr) -> u8 {
    match &e.kind {
        ExprKind::Or { .. } => 1,
        ExprKind::Binary { op, .. } => binary_prec(*op).0,
        ExprKind::Range { .. } => 5,
        ExprKind::Return(_) | ExprKind::Break { .. } => 2,
        ExprKind::Cast { .. } => 12,
        ExprKind::Unary { .. } | ExprKind::Ref { .. } => 13,
        _ => 15,
    }
}

/// Whether `e`, printed without parentheses of its own, ends in a cast's type: a cast, or
/// an operator whose right operand does. A cast binds tighter than every binary operator, so
/// it is never parenthesised as a right operand, and nothing else lets it end the text.
/// Whether `e` is a plain value, which a compact arm may hold: nothing in it is called,
/// returns or jumps (D-0133).
fn is_plain_value(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Str(_)
        | ExprKind::RawStr(_)
        | ExprKind::Char(_)
        | ExprKind::Bool(_)
        | ExprKind::Null
        | ExprKind::None
        | ExprKind::Path(_) => true,
        ExprKind::DotInfer { init, .. } => {
            init.as_ref().is_none_or(|fields| fields.iter().all(|f| is_plain_value(&f.value)))
        }
        ExprKind::StructLit { fields, .. } | ExprKind::DotLit(fields) => {
            fields.iter().all(|f| is_plain_value(&f.value))
        }
        ExprKind::Field { base, .. } => is_plain_value(base),
        ExprKind::Unary { operand, .. } => is_plain_value(operand),
        ExprKind::Binary { lhs, rhs, .. } => is_plain_value(lhs) && is_plain_value(rhs),
        ExprKind::Cast { expr, .. } => is_plain_value(expr),
        _ => false,
    }
}

fn ends_in_cast(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Cast { .. } => true,
        ExprKind::Binary { rhs, .. } => ends_in_cast(rhs),
        _ => false,
    }
}

/// Minimum precedence required of each operand, so left-associativity is preserved.
fn binary_prec(op: BinaryOp) -> (u8, u8) {
    use BinaryOp::*;
    match op {
        Or => (2, 3),
        And => (3, 4),
        Eq | Ne | Lt | Gt | Le | Ge => (4, 5),
        BitOr => (6, 7),
        BitXor => (7, 8),
        BitAnd => (8, 9),
        Shl | Shr => (9, 10),
        Add | Sub => (10, 11),
        Mul | Div | Rem => (11, 12),
    }
}
