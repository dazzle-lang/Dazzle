---
id: T-0423
title: A raw string cannot hold a backtick, and one that does ends it with a misleading error
milestone: none
status: done
kind: design
area: language
---

**Partly the user's decision.** Found 2026-12-06 by the agent that built an SDL2 + OpenGL
3.3 game (see [T-0404](T-0404-c-struct-with-no-name-its.md) for its other findings), writing
GLSL shaders as raw strings.

**What it is.** A raw string is written between backticks (§2.5) and ends at the next
backtick, with no escape. So text that holds a backtick, here a GLSL comment quoting a
name, ends the string early:

```dz
const FRAG: &str = `
#version 330 core
// scale by `gain`, then clamp
out vec4 color;
void main() { color = vec4(1.0); }
`
```

`dz check` says only this, pointing inside the shader:

```text
error[DZ0202]: expected a declaration, found `gain`
3 │ // scale by `gain`, then clamp
  │              ^^^^ not the start of a declaration
```

Nothing says a raw string ended there, or that a backtick cannot be in one.

**Why it matters.** Raw strings are where shaders, SQL, JSON, regular expressions and
Markdown go, and Markdown and shell text use backticks all the time. Today the only way is to
leave the backtick out, or to build the text at run time. Small for most programs, but the
error makes it cost far more than it should: the reader looks for a mistake in Dazzle code
that is not there.

**Why it is this way.** §2.5's rule, `[PROPOSED]`, picked backticks so a Windows path or a
regular expression needs no escapes, and said nothing about a backtick inside. `raw_string`
in `crates/dz_lex/src/lexer.rs` stops at the first one.

**What it would take.** Two parts.

1. **The message, compiler work only, needing no decision.** When a parse error follows a
   raw string that ended on the same line, with no space between the closing backtick and
   the next token (`` `gain` `` above), add a note on DZ0202 (and whatever the parser
   reports there): "a raw string ended at this backtick; a raw string cannot hold a
   backtick (spec §2.5)". The lexer and parser never bail (invariant 1), so this is a note
   on the existing diagnostic, not a new error. A `tests/errors` case.

2. **A way to hold a backtick: a language change** (a §21 row, a `D-NNNN`, and §2.5 made
   `[DECIDED]`). Options:
   - **Any number of backticks opens, and the same number closes**, as Markdown's code spans
     do: ``` `` it's `gain` here `` ```. Costs: two backticks alone are then an opening, so
     an empty raw string is written `""`; and a string can neither start nor end with a
     backtick unless a space is trimmed, which Markdown does and a raw string should not.
   - **Hashes around the backticks**, as Rust's `r#"…"#`: ``#`… `gain` …`#``, closing only at
     a backtick followed by the same number of `#`. Nothing starts with `` #` `` today (`#[`
     is an attribute), and the content is never trimmed. The usual choice, and what an agent
     knowing Rust expects.
   - **A file's text at compile time**, an `include_str!`-like macro, so a shader lives in a
     `.glsl` file the editor highlights. Worth having anyway for shaders, but it does not
     answer a backtick in a literal.

## Where the code is

| What | Where |
|---|---|
| The lexer | `raw_string`, `crates/dz_lex/src/lexer.rs`; `TokenKind::RawStr` |
| The rule | spec §2.5, `docs/spec/02-lexical-structure.md` |
| DZ0202 | the parser's top-level declaration loop, `crates/dz_parse` |

**Decided 2026-12-06 (the user):** **hashes**, Rust's way: `` #`…`# `` holds a backtick, more hashes for more. Part 1, the better error, is built with it.

**Done 2026-12-10 (r241, D-0159).** Hashes, and the note on an error where a raw string ended early.
