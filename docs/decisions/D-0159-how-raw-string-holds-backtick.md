---
id: D-0159
title: How a raw string holds a backtick
status: decided
---

**Decided 2026-12-06 by the user, in T-0423; built 2026-12-10 (r241).** Spec §2.5.

**The problem.** A raw string is written between backticks and ends at the next one, with no
escape (§2.5), so text holding a backtick, a GLSL comment quoting a name, Markdown, a shell
command, cannot be written as one. Worse, the string ends early without a word, and the
error lands on the text after it, `expected a declaration, found `gain``, inside what the
reader takes to be a shader.

**The options.** Any number of backticks opening and the same number closing, as Markdown's
code spans; hashes around the backticks, as Rust's `r#"…"#`; or a file's text at compile time
(`#load`, T-0441), which is worth having for shaders anyway but does not answer a backtick in
a literal.

**The resolution: hashes.** `` #`…`# `` holds a backtick and ends only at a backtick followed
by one `#`; `` ##`…`## `` holds `` `# ``, and so on. Nothing starts with `#` and a backtick
(`#[` is an attribute, `#name` a macro's), the content is never trimmed, and it is what an
agent knowing Rust expects. Markdown's way would make two backticks alone an opening, so an
empty raw string could not be written, and a string could not start or end with a backtick.

With it, an error right where a raw string closed, with no space between, carries a note
saying the string ended there and how to hold a backtick.
