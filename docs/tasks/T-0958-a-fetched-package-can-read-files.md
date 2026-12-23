---
id: T-0958
title: A fetched package can read files outside its checkout
milestone: M22
status: done
kind: bug
area: packaging
filed: 2026-12-23
---

From the audit of 2026-12-23, B7: **medium**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

By `#load`, a recipe's `root` beside `git`, `import`, and a symlink.

**Done** (2026-12-23). A fetched module reads nothing outside its checkout by any of the four ways it
could:

- `#load` and `#load_bytes` (`DZ0919`, as any file that cannot be read);
- a recipe's `root`, and every path below it, beside a `git` of its own: held to that repository's
  checkout, which was not checked at all;
- a recipe's `import`, a header named with `..` out of the include folder it is found from;
- a symbolic link the repository holds, whichever key or pattern reaches through it.

Paths were compared as text, and only the keys that were listed. Each is now asked where it is read,
as it is written and then through its links. A project's own modules, its `path` dependencies and
its own recipes, fetched libraries' included, are never asked. An absolute path in a recipe is still
left alone, where it names a library installed on the machine.

What it does not hold: a fetched C source may `#include` any file, as C lets it.

## Where the code is

| What | Where |
|---|---|
| whether a path leads out | `crates/dz_project/src/fetch.rs`, `leads_out` |
| manifests | `crates/dz_project/src/lib.rs`, `stays_in_checkout`, `recipe_stays_in_checkout`, `imports_stay_in_checkout`, `dependencies_stay_in_checkout` |
| `#load` | `crates/dz_driver/src/load.rs` |
| tests | `crates/dz_driver/tests/git_sources.rs`, `a_fetched_module_names_nothing_outside_its_checkout`, `a_fetched_module_reads_nothing_outside_its_checkout` |
