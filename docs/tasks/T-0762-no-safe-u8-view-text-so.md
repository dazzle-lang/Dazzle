---
id: T-0762
title: No safe `&[]u8` view of a text, so `File::write` cannot be given text
milestone: none
status: done
kind: feature
area: stdlib
---

Found 2026-12-20 in a game that saves a JSON file. Low value, said plainly below.

**What it is.** `String` and `str` give one byte at a time (`byte`, `get_byte`) and pieces as
text (`cut_bytes`, `slice_bytes`), but no `&[]u8` of their bytes. A function that takes
bytes cannot be given text without `unsafe`:

```dz
let text = format!("{}\n", line)
file.write(text.as_bytes())   // error[DZ0520]: `String` has no method `as_bytes`

// what the game wrote instead
let bytes = unsafe { (text.as_str().ptr as ^u8)[0..text.byte_len()] }
file.write(bytes)
```

**Why it matters.** For writing a whole file it does not: `File::write_text(path, &str)`
exists, and the game should have used it (it did not find it until later). It matters for
what takes bytes and is handed text:
- `File::write` on a file kept open (a log, a save written in parts),
- a socket,
- a hash or checksum over a text,
- a C function that takes `const uint8_t*` and a length.

Each needs the `unsafe` line above, in code that is otherwise safe. Rust's `as_bytes`, C++'s
`std::string_view::data` and Go's `[]byte(s)` are what writers look for first.

**Why it is this way.** Not refused, only never built: no task asked for it. A `&[]u8` of
a text is safe to hand out: it is only read, and the text stays valid UTF-8. Its name
follows [T-0647](T-0647-one-rule-for-which-std-methods.md)'s rule like any other: it cannot
fail, so it has no `get_` form.

**What it would take.** `fn as_bytes(&self) -> &[]u8 in self@*` on `Text` (so `String` and
`str` both have it), in `std`, with its `in` tie so the view dies with the text. Doc
comment, a test, and `dz api` shows it. Compiler work only (`docs/log/`), no language
change.

## Done (2026-12-20)

`fn as_bytes(&self) -> &[]u8 in self@*` on `Text` (`std/text/text.dz`), so `String` and `str`
both have it; the view dies with the text, and is only read. `tests/run/utf8` sums a
`String`'s and reads a literal's. The tour's text section names it.

## Where the code is

| What | Where |
|---|---|
| the method | `crates/dz_project/src/std/text/text.dz`, `Text::as_bytes` |
