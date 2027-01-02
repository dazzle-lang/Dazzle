---
id: T-1652
title: A C header in a project behind a link is shown by its whole path
milestone: none
status: done
kind: bug
area: cli
filed: 2027-01-02
---

`dz query snd::mute` said `declared at C:/Users/…/snd/snd.h:3:5` and not `snd/snd.h:3:5` where the project was reached through a link, or by a short name of Windows' such as
`RUNNER~1`: libclang names a header by where it really is, and the project's folder was compared with it as it was written. So did `dz query references`, `dz rename` and `dz api`. GitHub's Windows
machines have such a temporary folder, and the test of T-1638 failed there.

**Done** in `Loaded::shown` (`crates/dz/src/project.rs`), which all of them use. A diagnostic's path was right, since it is made from the one given. What clang itself says of a header it
cannot read has the whole path, with a link or without.
