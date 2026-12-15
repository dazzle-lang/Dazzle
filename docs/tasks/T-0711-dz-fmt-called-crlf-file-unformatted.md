---
id: T-0711
title: "dz fmt called a CRLF file unformatted, and indented a raw string's lines"
milestone: none
status: done
kind: bug
area: fmt
---

Found when raylib's binding first ran CI on Windows (2026-12-15): Git for Windows checks text
out with `\r\n` unless a `.gitattributes` says otherwise, and `dz fmt --check` called every
one of the binding's 19 files unformatted, since the formatter writes `\n`. A Windows user
whose editor or checkout writes `\r\n` met the same, and `dz fmt` rewrote every file.

**What it does now.** A file whose every line ends in `\r\n` is written back with `\r\n`; a
file of mixed endings is written with `\n`, as before. The printer writes `\n` and copies a
raw string's text from the source, so only its own line breaks get a `\r`.

**A second bug, found writing the test.** The formatter indented a multi-line raw string's
later lines with the statement around it, in any file: `` let s = `one\ntwo` `` inside a
function became `` `one\n    two` ``, a different string. That broke invariant 10, that the
formatter only changes layout: a raw string's line breaks and what follows them are its
value (D-0159). While a file is formatted, a raw string's line breaks are a private-use
character the source does not hold, as a trailing comment's place is, so no line the
printer indents starts inside one; they are put back last.

`a_crlf_file_keeps_its_line_endings` formats the whole corpus as `\r\n` and holds it to its
`\n` formatting; `a_raw_string_keeps_its_line_breaks_in_any_file` holds a raw string in a
`\r\n`, an `\n` and a mixed file. Not covered: a raw string inside a macro invocation that is
not a format macro, which the formatter copies as written with its later lines made relative
to the first; one whose later lines start left of the invocation's line is still indented.

## Where the code is

| What | Where |
|---|---|
| A file's line endings | `crates/dz_fmt/src/lib.rs`, `keep_line_endings` |
| A raw string's line breaks | `crates/dz_fmt/src/lib.rs`, `Printer::raw_break`, and `ExprKind::RawStr` in `expr_inner` |
| A macro invocation copied as written | `crates/dz_fmt/src/lib.rs`, `ExprKind::MacroCall` in `expr_inner` |
| The tests | `crates/dz_fmt/tests/fmt.rs`, `a_crlf_file_keeps_its_line_endings`, `a_raw_string_keeps_its_line_breaks_in_any_file` |
