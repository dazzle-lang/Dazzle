---
id: T-0445
title: 'Build profiles: a project''s named builds, their flags, and log levels'
milestone: M14
status: open
kind: design
area: tooling
---

**Asked for by the user on 2026-12-06**, after the profiling API (T-0442): profiling on in a
development build or a release one, but not in what is published, without `#if RELEASE` in
every project ("that's just boilerplate"), with names of the user's own and their own
definitions.

**What exists.** Three build modes, `debug`, `release` and `shipping` (`optimize` in
`[build]`, `--release`, `--shipping`), each defining a flag of the same name; a package's own
`[flags]` with a `doc` and a default, read by `#if` (§12.10), turned on by a dependent
(`flags = [...]`) or for one build (`--flag CHEATS`); `std`'s `TRACK_MEMORY` behind
`--track-memory`. No way to name a combination and pick it by name.

**The direction, from the conversation of 2026-12-06** (the user's, to be written up as a
design for review, not built yet):

- **Named profiles in the root project's manifest**, each a mode and the flags it turns on;
  `dz build --profile qa`. The names are the project's own: one game has `dev` and
  `shipping`, another `debug`, `qa` and `store`.

  ```toml
  [profiles.qa]
  optimize = "release"
  flags    = ["CHEATS", "engine::PROFILE"]   # a dependency's flag, by its package
  ```

- **The profile lists the flags**, not the flag its profiles: the user turned down
  `on = ["dev"]` on a flag, since a library declares flags without knowing the profile names
  of the projects that use it. The root's profile decides for every package below it.
- **Discoverable through the tools**: `dz flags` lists every flag a project can turn on, its
  own and its dependencies', with each `doc`; the language server completes flag names in a
  profile and shows the `doc` on hover (it reads `dazzle.toml` already, for its links,
  `crates/dz_lsp/src/lib.rs`); a misspelt flag in a profile is an error, as in `#if`.
- **`debug`, `release` and `shipping` stay as built-in profiles** a project may override.
- **`std`'s switches are `std`'s flags, turned on as any dependency's are**:
  `flags = ["CHEATS", "engine::DEBUG_DRAW", "std::PROFILE", "std::TRACK_MEMORY"]`. One rule:
  a profile turns on flags, whoever declares them (the user, 2026-12-06: "why is profiling a
  key and not in flags?"). `TRACK_MEMORY` is a `std` flag already (§12.10). Code never writes
  `#if` for them: with `std::PROFILE` off, `Profile::zone(…)` compiles to nothing and
  `Profile::now()` reads zeros (T-0442). The **log level** stays a key of the profile,
  `log = "warn"`, since it picks one of five and a flag holds no value.
- **`println!` is never removed**: a command-line tool's or a web service's output is its job.
  Developer output is a **logging** macro instead, which `std` has none of today. As Odin's
  `core:log`, but four levels (`log_debug!`, `log_info!`, `log_warn!`, `log_error!`; settled 2026-12-09), format
  strings checked at compile time as `println!`'s are, the location added; the profile sets the
  lowest level, and a call below it compiles to nothing; a sink the program may replace at
  start (standard error by default), so a game can show its log in its own console. Dazzle
  has no implicit `context` as Odin does, so the sink is set once, not passed.

**For the user to settle in the design:** the built-in names (Unreal says Development where
Dazzle says release); whether logging wants all five levels; the sink's shape; whether a
profile may inherit another's flags.

| Where the code is | |
|---|---|
| Build modes and `[flags]` in the manifest | `crates/dz_project/src/lib.rs` |
| `#if` and the built-in flags | spec §12.10; `crates/dz_driver/src/cfg.rs` |
| What the language server reads of `dazzle.toml` | `crates/dz_lsp/src/lib.rs` (`dazzle/manifestLinks`) |

**The user's rule (2026-12-06): the compiler never looks for a particular flag.** No code in the compiler asks whether a project has `CHEATS`, `EDITOR` or any other flag by name; a flag is only a name `#if` reads. So a switch whose whole effect is `#if` in `std`'s own code is a `std` flag, `std::PROFILE` as `std::TRACK_MEMORY` (checked 2026-12-06: memory tracking is `std`'s allocator under `#if TRACK_MEMORY`, and the compiler only turns the flag on), and a switch that makes the compiler emit anything different, probes included, is a key of the profile. So the first profiling API (T-0442) is `std`'s alone, a flag; drop time per type and allocations charged to the program's own lines, which need the compiler, would come later as a key.

**Also settled with the user, 2026-12-06:**
- **`std`'s flags are global**, bare in every package as `DEBUG`, `RELEASE` and `SHIPPING` are: `flags = ["CHEATS", "PROFILE", "TRACK_MEMORY"]`, `#if PROFILE`. Their names are reserved, as the built-ins' are.
- **A flag as a value: `#flag(CHEATS)`**, an intrinsic beside `#file` (§12.7) giving a constant `bool`, usable wherever a value is: `let cheats = #flag(CHEATS)`, `if #flag(CHEATS) && key_pressed(Key::F1) { … }`. Today a value needs a `const` per flag set under `#if` (§12.10). Unlike `#if`'s inactive branch, which is parsed and not checked (for code that cannot compile everywhere), code under `if #flag(X)` is checked in every build and only its dead branch is removed by the C compiler, so it cannot rot in a build that leaves it out. An unknown name is an error, as in `#if`; it reads any flag by name and looks for none in particular.

## The user's answers of 2026-12-09 (T-0442)

- **`--profile` is the profiler's** (T-0442): named builds, if they stay, need another name.
- **Instead of named builds, flags on the command line**, as C++'s `-D`: "maybe we do like
  cpp: --flags PROFILE, so that it can also use our custom project flags". `--flag NAME`
  exists already for one build. The profiler in a release build is `--release --profile`
  (T-0442). Open: whether named builds are still wanted beside `--flag` (a combination the
  editor's F5 or CI picks by name).
- **Four log levels**, `log_debug!`, `log_info!`, `log_warn!`, `log_error!`, so none reads as
  `error(…)`, which fails a function (T-0442): `log_error!` is a failure the program
  handles and carries on from, such as a file it could not read. No `fatal!`: the user chose
  one first, then dropped it for `panic!`, which gives a stack trace even for a missing data
  file, and which now writes to the log and flushes it before it aborts (T-0442).
