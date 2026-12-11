---
id: T-0441
title: '#load and #load_bytes: a file''s contents as a constant'
milestone: M12
status: done
kind: design
area: language
---

**Asked for by the user on 2026-12-06**: "one thing we need actually is `#load` to load files
directly to a string, and `#load_bytes`, and other variations". Rust's `include_str!` and
`include_bytes!`, Zig's `@embedFile`.

**What it is.** Two intrinsics beside `#file` and `#location` (§12.7), whose `#` already
means "the compiler does this at compile time" (§12.8):

```dz
const LEVEL: &str = #load("levels/1.txt")          // a `const &str`, checked as UTF-8
const ICON: &[]u8 = #load_bytes("art/icon.png")    // a `const &[]u8`
```

- the path is a string literal, relative to the source file that names it;
- a missing or unreadable file is an error at the literal, saying which path was tried;
  `#load` of text that is not UTF-8 is an error that suggests `#load_bytes`;
- the file is an input of its module: editing it rebuilds that module, as editing the source
  does (the module record's source hash, `crates/dz/src/reuse.rs`), and the build stamp
  sees it;
- the C output holds the bytes as a static array, so they cost nothing at run time.

**For the user before building:** "other variations". Candidates: a whole folder
(`#load_dir`, a list of name and bytes), a file read only in a debug build and from disk in a
release one, or a size limit past which the build warns. None is asked for yet.

A language change: a §21 row, §12.7's table, and a case in `typed/` and `typeerrors/`.

**Done 2026-12-11 (r256)**, the user's call that day, to give the roguelike its tables as data
(T-0138): `#load` and `#load_bytes` as above, with none of the "other variations", which
stay unasked. `docs/log/m12.md` has how.

## Where the code is

| Piece | Location |
|---|---|
| Reading the files, after macros, into the source map | `crates/dz_driver/src/load.rs`; `dz_macro::intrinsic_literals` finds the literals |
| What was read, by file and the literal's offset | `dz_span::SourceMap::loaded`, `Loaded` |
| The checks, `DZ0918` to `DZ0920` | `crates/dz_check/src/check.rs`, `fn load` |
| The C: a static array, a brace initializer past 16,000 bytes | `crates/dz_c/src/lib.rs` `byte_literal`, `loaded_bytes`; the `"load"` arm in `lower.rs` |
| A loaded file as an input | `crates/dz/src/fresh.rs` (stamp), `reuse.rs` `source_hash`, `dz_driver` `layer_keys` |
| Tests | `tests/run/load`, `tests/workspace/typed/src/load.dz`, the end of `typeerrors/src/errors.dz` |
