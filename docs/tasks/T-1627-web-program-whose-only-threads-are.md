---
id: T-1627
title: A web program whose only threads are a parallel for runs on one
milestone: none
status: done
kind: bug
area: concurrency
filed: 2027-01-01
---

**Done 2027-01-01.** A web build has threads where the program starts one (spec §16.5, T-0503), which `dz` asks of its C: whether it names the runtime's `thread_start` or `parallel_run`. A `parallel for` calls
`parallel_range`, which was not looked for, so a program with no other threads was built without, and its loops ran their passes in turn. The answers were right, and eight passes that sleep never ran two at once.

Such a page now needs the two headers a threaded page needs, as the specification says: of the examples, the roguelike's.

| Where the code is | |
|---|---|
| What is looked for | `starts_threads` in `crates/dz/src/cbuild.rs` |
| The test | `a_web_build_has_threads_only_when_it_starts_one` in `crates/dz/tests/run/web.rs` |
