---
id: T-1168
title: "The editor renames a library's name in the library alone, and shows no error in the application its edit breaks"
milestone: M9
status: done
kind: bug
area: tools
filed: 2026-12-24
---

With an application and its library both open, a rename from the library's file left the application with the old name, "references" left its uses
out, and an edit of the library that broke the application showed nothing there until the application's own file was edited. A file
belongs to the project of the nearest `dazzle.toml`, and a library's does not know who uses it. Found by the tools audit (WT-30, WT-31).

## Where the code is

| What | Where |
|---|---|
| the projects a change marks to be checked again | `Server::mark_project` and `Project::modules` in `crates/dz_lsp/src/lib.rs` |
| the other projects a name is asked of | `Server::others_at`, `Server::others_with` there |
| what the editor is told of a file two projects read | `Server::publish_of`, `Project::published` |
| the folders opened | `folders_opened`, `Server::mark_folders`; let go of in `Server::release` |

**Done** (2026-12-25).

- An edit of a file marks every open project that depends on the file's own, so an application's errors come and go with its library's text.
- **References, implementations, the callers of a function and a rename are asked of every open project that has the file**, and the answers are joined.
  From an application, a name of its library's is followed into the other applications that are open too. A rename is tried on each project, and
  one that would break any of them is refused.
- **An open project** is one with a file open, or the folder the editor was opened at, whose application may have none open while its library
  is edited. A folder that has nothing to do with the open files is let go of after one check.
- Two projects may say different things of one file. The editor is told all of it, each thing once; it was told what the last one checked said.

`dz rename --path libs/items` renames in that project and what it depends on, as before, and its help says so: it cannot know who else uses it.

**Not done**: an application that is not open, in the folder or as a file, is not found. Nothing says where it would be.

Tests: `an_edit_of_a_library_checks_the_applications_open_beside_it` and `a_name_of_a_library_is_followed_into_every_open_application` in
`crates/dz_lsp/src/lib.rs`.
