---
id: T-0481
title: "Land the region stack: markers out, log, site"
milestone: M22
status: open
kind: feature
area: memory
---

The region stack went to `master` as the prototype it was built as (T-0476): comments say
"experiment, T-0476", and code from the designs it replaced is still there. To finish it:

- **Comments.** Every "experiment" marker in the files below becomes the doc comment of the
  design as it is, citing D-0156 and T-0476 for the measurements. The type's doc comment on
  `ScopeArena` still describes chunks from the C heap and T-0471's large blocks; rewrite it
  for the stack.
- **Dead code.** What only the replaced designs used: T-0471's large-block pool
  (`take_large`, `give_large`, `hold`, `m_kept`) is reached only from the checking build's
  path now, and the window pool (`SCOPE_WINDOW`, `SCOPE_CACHED`) maybe not at all. Find what
  nothing calls (`tokensave` or `cargo build` warnings will not see Dazzle code: search for
  each name's uses), delete it, and keep what the checking build and the fallback need.
- **The log.** `docs/log/m22-placement.md` gets an entry: what the stack is, the numbers
  against 0.4 (D-0156's tables), what was tried and set aside, the fallback.
- **The website** (`../dazzle-lang.github.io`, its `master` branch only, under its own
  `CLAUDE.md`): find what it says regions cost or where their memory comes from (search
  `src/content/docs/` for "region", "chunk", "arena", "heap") and fix what is now wrong;
  `npm run build && npm run check`; commit and push there with this task.
- **The benchmarks page** on the site shows 0.4's numbers; the stack's are for the next
  release, so leave it until then.

## Where the code is

| What | Where |
|---|---|
| Markers and the type's doc comment | `crates/dz_project/src/std/memory/scope_arena.dz`, `scope_pool.dz`, `checking.dz`; `open_region` in `crates/dz_c/src/lower.rs`; the pages natives in `crates/dz_c/src/runtime.rs` |
| The log | `docs/log/m22-placement.md` |
| The site | `../dazzle-lang.github.io/src/content/docs/` |
