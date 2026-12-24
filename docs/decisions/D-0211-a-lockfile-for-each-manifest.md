---
id: D-0211
title: Whether each manifest of a folder has a lockfile of its own
status: open
---

`one.toml` and `two.toml` in one folder wrote the same `dazzle.lock`, and each build dropped what the
other had pinned (GAME-21, T-1001). The game that found it named two ways out: a lock for each manifest,
or one file whose entries for the other manifests stay.

**What is built, until the user says otherwise: a lock for each**, named after its manifest: `one.lock`,
and `dazzle.lock` for `dazzle.toml`, so a project with one manifest sees no change. A manifest that has no
lockfile yet starts from what the folder's `dazzle.lock` pins, so nothing is resolved anew by the change,
and that file is then left alone.

**Not built: one file for the folder.** `dz` knows only the manifest it was given, so it could never drop
an entry: it cannot tell one no longer used from one another manifest needs. And two programs of a folder
could not pin two commits of the same release.

What it costs: a folder with several manifests has several lockfiles to check in, and a library both use
is pinned in each.
