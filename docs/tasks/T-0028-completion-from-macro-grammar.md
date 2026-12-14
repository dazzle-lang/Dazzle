---
id: T-0028
title: Completion from a macro's grammar
milestone: M9
status: done
kind: deferral
area: editor
where: `dz_lsp/src/ide.rs`, `completion`
---

**What works and what does not.** §17.4 item 5. Inside a macro invocation, completion
offers the **captured code** — a state machine's locals, `btn.` and its methods — because
that code is ordinary Dazzle and the checker sees it after expansion. What it does not offer
is the **macro's own grammar**: the pattern's literal words, and which part of the pattern the
cursor is in.

```dz
state_machine! {
    state Idle { … }        // `state` is the macro's word; completion does not suggest it
    │                       // cursor here: the editor cannot say what may come next
}
```

**Why it matters.** A macro with a grammar of its own is a small language, and the editor
treats it as unstructured text. That is the opposite of the trade §12 makes: macros are
*declared* with a `syntax` and a `pattern` precisely so the compiler knows the grammar
rather than taking a token soup — and then the one consumer that would most benefit from
knowing it does not use it. For a user, a macro's vocabulary is the least discoverable thing
in the language: there is no signature to hover, and the only way to learn `state` is to read
the macro's declaration.

This is also one of the `llm-tooling` concerns in a different guise: a model writing a macro
invocation is guessing at the grammar, and guessing is where it invents
([T-0061](T-0061-api-dump-dz-api-module.md) is the same problem for module APIs).

**What it would take.** The grammar is **in the macro's declaration**, parsed and checked
(§12.1–12.3), so nothing has to be inferred. Three pieces:

1. Map the cursor's offset to a **position in the pattern** — which fragment it is inside,
   or which alternative of a repetition. This is the real work: the expander matches a whole
   invocation, and what is wanted is a partial match over a half-typed one that says "we are
   here in the pattern". The lexer and parser never bail (invariant 1), so the tokens are
   available; the matcher needs a mode that reports how far it got rather than failing.
2. From that position, offer the pattern's **literal tokens** and the **fragment kinds**
   expected next (§12.2) — an `expr` position should fall through to ordinary expression
   completion, which already works.
3. Signature help, which falls out of the same position: show the pattern with the current
   fragment highlighted, the way a function's parameters are shown.

`ide.rs`'s queries take an `Analysis` and an offset and are tested without a client, so each
of these is a unit test over positions in a `tests/expand` fixture.

## Done (2026-12-14)

Pieces 1 and 2; signature help, piece 3, is T-0656.

`dz_macro::next::next_at` finds the invocation around the cursor in the buffer as parsed,
cuts its tokens at the cursor (leaving out the word being typed), and matches them with an
`Eof` standing for the cursor. The matcher, given that position as its `probe`, records
what it tests there: each word of the pattern it looks for, each fragment kind that could
begin there, and a fragment that runs up to the cursor and may go on (`Found`). Matching
never backtracks, so that is exactly what may come next. No partial-match mode was needed
beyond the recording: an `Eof` is what the matcher already stops at.

Completion offers the words (`state`, between a machine's states) as keywords, detail "in
`#machine`'s pattern". Where code may be typed, inside a `code`, `expr` or `type` fragment,
the language's own completion follows them; where only the macro's words or a new name may
come, nothing else is offered. A prefix that does not match the pattern offers the usual
completion. The macro is found by name among the program's declarations, the file's own
module first.

| What | Where |
|---|---|
| What may come next | `crates/dz_macro/src/next.rs`: `next_at`, `Next` |
| The matcher's probe | `crates/dz_macro/src/matcher.rs`: `Matcher::probe`, `Found` |
| Completion | `crates/dz_lsp/src/ide.rs`: `completion`, `Query::macro_next` |
| Tests | `crates/dz_macro/src/next.rs`'s tests; `crates/dz_lsp/tests/macros.rs`: `between_states_completion_offers_the_pattern_s_words`, `inside_a_state_body_completion_is_ordinary_code` |

