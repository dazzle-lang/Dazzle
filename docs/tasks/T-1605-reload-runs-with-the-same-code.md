---
id: T-1605
title: "`impl Reload` runs where a file was changed and the code was not"
milestone: none
status: done
kind: bug
area: tooling
filed: 2026-12-31
---

The user, 2026-12-31: "what if we have impl Reload for Texture, which will load the files again? The textures are not src code".

`dz dev reload` with the code as it was said "nothing has changed" and ran nothing, so a texture painted anew was not read
until some code was changed too. `dz dev --watch` did not look at it either.

- A reload that is asked for runs every `reload`, and says "the code has not changed; every `reload` has run again". No library is
  copied or loaded for it. A program with no `impl Reload` is told that nothing has changed, as before.
- `--watch` looks at what `[build] files` names too, which is where the files that go with a program are said.

All of them run, as `dz dev` cannot know which value came from which file. One that takes long to make can keep the time of its file and compare.

A program that writes in a folder of its `files` as it runs asks for a reload each time, with `--watch`.

## Where the code is

| What | Where |
|---|---|
| The asking | `Session::reload`, `watch_files` in `crates/dz/src/dev.rs`; `build_files` in `crates/dz_project/src/lib.rs` |
| The running | `dz_hot_reload`, `dz_hot_between` in `crates/dz_c/src/runtime/swap.c`; `hot_tail` in `crates/dz_c/src/hot.rs` |
| The test | `a_file_the_program_reads_is_read_again_with_the_same_code` in `crates/dz/tests/dev.rs`, on `tests/dev/assets` |
