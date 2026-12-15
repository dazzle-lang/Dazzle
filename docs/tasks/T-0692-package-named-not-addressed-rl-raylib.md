---
id: T-0692
title: "A package is named, not addressed: rl = \"raylib\" finds its repository in an index dz knows, with completion of packages and versions"
milestone: M16
status: open
kind: feature
area: project
---

**The user's idea (2026-12-15), for later:** "Later on I think it would be better to add like
a standard package manager, like not really a package manager but simply say raylib and it
knows that it belongs to that repo, having intellisense and autocomplete on the versions and
packages available. Maybe would be a database on the compiler with these packages."

Today a dependency fetched with git names its URL, `rl = { git =
"https://github.com/dazzle-lang/raylib", version = "0.1.0" }` (spec §3.2, T-0077). The idea
is that a known package is named, `rl = { package = "raylib", version = "0.1.0" }` or
shorter, and `dz` knows which repository that is; the editor completes package names and
the versions each has (its release tags).

**To design with the user first** (spec §3.2 is the language's manifest, so the spelling is
theirs):

1. **Where the index lives.** Compiled into `dz`, as the user suggests, so it works offline
   and is reviewed with each release; or a file in a repository `dz` fetches, so a new
   package needs no new `dz`; or both, the compiled one as the fallback.
2. **What an entry holds:** a name, the repository, a one-line description, maybe the
   systems it builds on. Versions are not in it: they are the repository's tags, which `dz`
   lists with `git ls-remote --tags` as `resolve_version` does.
3. **The spelling in `dazzle.toml`**, and whether a bare string, `rl = "raylib@0.1.0"`, is
   allowed.
4. **Who may add a package**, and whether `dazzle-lang/*` bindings are the only ones at
   first.

Then: `dz_project` resolves a named package to its `git` source (the lock records the URL as
now); the LSP completes names in a `[dependencies]` value and versions from the tags,
cached; `dz add raylib` may write the line. The first entries are this organisation's
bindings, `dazzle-lang/raylib` first (T-0691).

## Where the code is

| What | Where |
|---|---|
| a dependency's sources | `crates/dz_project/src/lib.rs`, around `"a dependency takes one of path, cpp, via or git"` |
| fetching and versions | `crates/dz_project/src/fetch.rs`: `resolve_version`, `tag_candidates` |
| manifest completion | `crates/dz_lsp/src/ide.rs` |
