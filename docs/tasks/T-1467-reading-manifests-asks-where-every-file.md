---
id: T-1467
title: Reading a project's manifests asks where every fetched file really is, twice
milestone: M12
status: done
kind: feature
area: driver
filed: 2026-12-27
---

Nothing a fetched package names may lead out of its checkout, through a link either (T-0869, T-0958), so each path was made absolute and followed, and so was the checkout again for each: for a recipe
of some hundred files, most of the `manifests` phase, and more than a second when the disk's cache was cold. A load asks once for each folder now (`RealFolders`), and of a file only whether it
is a link itself, which is followed as before.

`manifests`, `dz check --timings`, 11 runs a side in turn, everything already in the disk's cache: `examples/imgui` 30.9 to 22.8 ms at the least and 37.7 to 30.9 at the median, `examples/roguelike` 35.9 to 17.8 and
55.7 to 21.6. With nothing in the cache the phase was 2.3 s once, on a copy just made; that was not measured again after.

## Where the code is

| What | Where |
|---|---|
| the check | `crates/dz_project/src/fetch.rs`: `RealFolders`, `leads_out` |
| its callers | `crates/dz_project/src/dependencies.rs`: `stays_in_checkout` |
| the tests | `crates/dz_driver/tests/git_sources.rs` |
