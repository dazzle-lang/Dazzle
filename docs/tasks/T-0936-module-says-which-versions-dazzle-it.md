---
id: T-0936
title: A module says which versions of Dazzle it is for
milestone: M12
status: done
kind: feature
area: project
filed: 2026-12-23
---

A library had no way to say which Dazzle it needs, so one read by an older `dz` failed with errors about
its source. The rule is D-0195's.

## Done (2026-12-23)

r358. `crates/dz_project/src/compat.rs` reads the text and says which version this is: the release's tag,
or the crate's version. `Loader::for_this_dazzle` (`src/lib.rs`) checks it as soon as a manifest is
parsed, before its keys are judged, since a newer version may have keys this one has not. A module that
does not fit stops the load once every manifest has been read, so nothing else is said of it.

`master` says 0.5.0 until the next release is made, so a library that says 0.5.1 is refused by a `dz`
built from it before then.

Tests: `crates/dz_project/tests/dazzle_version.rs`, the unit tests of `compat.rs`, and `dz new`'s and
`dz bind`'s own, whose projects now have the key.
