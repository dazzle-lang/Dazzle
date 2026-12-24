---
id: T-0999
title: dz fmt splits an empty impl over two lines and moves a comment after a method's brace
milestone: M9
status: done
kind: bug
area: tooling
filed: 2026-12-24
---

Found writing the website's page on `#for` (T-0029), whose use is `impl Save for Player {}`. `dz fmt` made
that two lines, `{` and `}`, and the same of an empty trait or struct. And a comment after a member's `}`

```dz
trait T {
    fn f(&self) {}  // nothing by default
}
```

went to the end of the line of the trait's own `}`, where it speaks of the trait. A comment written last
inside a struct, trait, `impl`, enum or union fell out of it, below the `}`; one after a one-line method went
into its body.

**Fixed**: nothing between the braces is `{}`, and a comment on the line where an item or a member ends stays
there, as it did after a field or a constant; the comments before a `}` are printed before it. Test: `tests/fmt/empty_and_trailing.dz`.

## Where the code is

| What | Where |
|---|---|
| An item's braces | `crates/dz_fmt/src/lib.rs`, `braced`, `close` |
| Where a block's own comments end | the same file, `block_body`, `ends` |
| A comment after an item or a member | the same file, the ends of `item` and `member` |
