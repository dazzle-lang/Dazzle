---
id: T-0481
title: "Land the region stack: markers out, log, site"
milestone: M22
status: done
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

**Done (2026-12-08):** the markers are out of `scope_arena.dz`, `scope_pool.dz`,
`checking.dz`, `lower.rs` and `runtime.rs`, and `ScopeArena`'s and `ScopePool`'s doc
comments describe the stack. Dead and gone: T-0471's large-block pool and its window budget
(`hold`, `take_large`, `keeps`, `give_large`, `SCOPE_WINDOW`, `SCOPE_CACHED`, the kept
table), unreachable once a large block of its own was only the checking build's, which never
kept one; the large-block functions are now that build's only (`alloc_large`,
`realloc_large`, `free_large`, `release_large`, no capacity word). The fallback's chunk
notes stay (`give`, `noted`, `note`). Also gone: the `-DDZ_MIMALLOC` hook in the
runtime, left from comparing allocators (D-0156 set mimalloc aside), an allocator switch
nothing used. Every benchmark the same to the millisecond and the page. The log entry is
"Regions on one stack per thread" in `docs/log/m22-placement.md`. The site: the tour's
region animation, its text, and the benchmarks page's note after 0.4.

## Where the code is

| What | Where |
|---|---|
| Markers and the type's doc comment | `crates/dz_project/src/std/memory/scope_arena.dz`, `scope_pool.dz`, `checking.dz`; `open_region` in `crates/dz_c/src/lower.rs`; the pages natives in `crates/dz_c/src/runtime.rs` |
| The log | `docs/log/m22-placement.md` |
| The site | `../dazzle-lang.github.io/src/content/docs/` |
