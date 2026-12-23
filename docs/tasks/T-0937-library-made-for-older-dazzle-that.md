---
id: T-0937
title: A library made for an older Dazzle that does not build says so once
milestone: M12
status: done
kind: feature
area: project
filed: 2026-12-23
---

A library whose `dazzle` line says 0.5, read by 0.6, may use what 0.6 refuses. Its user then reads errors
in code that is not theirs, with nothing saying that a newer version of the library is what they need
(D-0196, point 1).

- One note, above the first error in the module: "`raylib` was written for Dazzle 0.5, and this is 0.6:
  look for a newer version of it". Only where the module's release line is older than this Dazzle's, and
  it has an error. Never for the program's own module without saying it differently: that one is the
  user's to change, and `dz fix` may do it.
- Nothing when the module builds.
- A dependency with an error and no `dazzle` line: say that it does not state which it was made for.
- The line is not kept on `Module` today: it is checked as the manifest is read, and dropped.

## Done (2026-12-23)

`DZ0012`, a note and no error: it is in no count, of `dz check` or of `dz fix`. `Module::dazzle` keeps the
line, and `note_older_modules` puts the note right before the module's first error once everything is
sorted, so the terminal, the JSON and the editor have the one diagnostic. It takes the version compared
against, which is how a test sets it. What was open in D-0196, each time the one that says less:

- **An error counts for the file it is shown in.** One in a program's own code, about a macro or a type
  of the library's, gets no note.
- **Errors about what is around a module** give no note: a missing folder, git, libclang, CMake, two
  modules of one name. A newer version of the module would meet them too.
- **Whose it is.** Fetched by git: look for a newer version. By `path`: the same, "or, if it is yours,
  try `dz fix`", since it is a workspace's member or a copy of a library, and nothing tells which. The
  program's own: `dz fix` and the changelog. `dz fix` writes to the last two and never to a fetched one.
- **No `dazzle` line** is said only of a fetched module. By `path` it is most often the reader's own.
- **An end alone**, `"<0.7"`, says nothing of what the module was written for, and neither does a line that
  cannot be read, which is an error already.
- **In an editor** the note is at the library's first error, linking to the line in its `dazzle.toml`.
  Of the project's own module it is not shown: a line may say 0.5 for years, and each half-typed word
  would bring it back.

## Where the code is

| What | Where |
|---|---|
| Reading the line, and this Dazzle's version | `crates/dz_project/src/compat.rs` |
| Where a manifest's line is read and checked, `wanted_dazzle` and `for_this_dazzle` | `crates/dz_project/src/lib.rs` |
| The note, `note_older_modules` and `older_note` | `crates/dz_project/src/compat.rs` |
| Where it is asked for | `crates/dz_driver/src/lib.rs`, after `sort_by_position`; `cmd_fetch` in `crates/dz/src/main.rs` |
| Where an editor shows it | `crates/dz_lsp/src/lib.rs`, `analyse` |
