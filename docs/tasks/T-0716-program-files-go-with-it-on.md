---
id: T-0716
title: A program's files go with it on every target: [build] files
milestone: M18
status: done
kind: feature
area: tooling
---

**The user's call, 2026-12-16**, writing a game for a jam. A web build carried the files
`preload` named (T-0505), but a desktop build did nothing with them: the program in
`build/c/bin` found no `assets/`, and `dz run` found them only when run from the project's
folder, so the first run of a game panicked unless its paths were absolute or
`../../assets/`. Both targets need the same thing, said once.

**What it is.** `files = ["assets"]` in `[build]` (spec §3.1, §16.5), the root's counts,
replaces `preload` in `[build.target.web]`, which is gone (nobody uses Dazzle yet, the
user's call). The paths are checked as `preload`'s were: inside the project, and there.

- **A page** carries them in its `.data` package, as before, and now shows a bar of how
  much has come while it downloads (`web_page.html`'s `setStatus`, which Emscripten calls
  with "Downloading data... (done/total)"). Checked in Firefox with 29 MB served at 4 MB a
  second: the bar fills, and goes once `main` runs.
- **A desktop build** copies them beside the program, after every build, one found up to
  date too: the stamp records what to copy (`carry` lines), so a changed file is copied
  without analysing anything. A copy whose length and time are the source's is left alone;
  what the last copy put there (`obj/dz/files.txt`) and the project no longer names is taken
  away, with the folders it leaves empty; anything else in the folder, a save, stays. A file
  or folder named as the program is refused rather than copied over it.
- **A program that names `files` starts in its own folder**, before `main`
  (`dz_process_start_at_home`): Windows' `GetModuleFileNameW`, Linux's `/proc/self/exe`,
  macOS's `_NSGetExecutablePath`, elsewhere the path it was started by. One that names none
  starts where it was started, as a tool reading the paths it is given must; tests and
  benches are unchanged, since they read the project's files from its folder.

**Left for later**: files a page downloads while the program runs,
[T-0717](T-0717-files-web-page-downloads-in-background.md), which the user set aside as too
much for now.

Tested by `files_names_what_the_project_has` (the refusals),
`a_program_finds_its_files_wherever_it_is_started` (run from another folder; a changed file
copied with the program up to date; an entry and a file dropped and taken away; a save kept),
`a_program_without_files_starts_where_it_is_started` and `files_may_not_be_where_the_program_is`,
and `a_web_build_keeps_what_it_writes` (ignored: it needs Emscripten), whose project now
names `files`. Written on Linux; **checked on Windows on 2026-12-16** with cl, clang,
MinGW's gcc and the bundled TCC. Run from `C:\`, started from Explorer and from a shortcut
that starts it in `C:\`, the program found its files every time
([T-0718](T-0718-program-no-console-c-warns-on.md)). macOS's way to the program's folder
is held by CI.

## Where the code is

| What | Where |
|---|---|
| The key | `crates/dz_project/src/lib.rs` (`BuildConfig::files`, `program_files`) |
| The copy | `crates/dz/src/files.rs` (`carry`), called from `cbuild::cmd`'s `done` |
| What the stamp records | `crates/dz/src/fresh.rs` (`carried`, `Fresh::carried`, `carry` lines) |
| The page's package | `crates/dz/src/cbuild.rs` (`--preload-file`) |
| The page's bar | `crates/dz/src/web_page.html` (`setStatus`) |
| Starting in its folder | `crates/dz_c/src/runtime.rs` (`dz_process_start_at_home`), called by the `main` `crates/dz_c/src/lib.rs` writes |
| Tests | `crates/dz/tests/run.rs` (`files_project` and the tests after it) |
