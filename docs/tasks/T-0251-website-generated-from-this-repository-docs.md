---
id: T-0251
title: The website's hand-written pages fall behind the language
milestone: M20
status: open
kind: feature
area: tooling
where: the repository `dazzle-lang/dazzle-lang.github.io`; `scripts/sync.mjs`, `.github/workflows/deploy.yml` and `src/content/docs/` there
---

**Found 2026-11-28, reading the website's repository: most of what this task asked for is
done.** `scripts/sync.mjs` there generates the specification and the decisions from this
repository's `master`, and builds the playground's compiler from it; the deploy workflow runs
on every push there and once a day. So a spec or decision change reaches the site by itself
within a day, and need not be copied. The task as first written, "the website is written by
hand", described an earlier site.

**What can still fall behind** is hand-written in that repository's `src/content/docs/`: the
landing page, Start, the Tour, the comparisons, the status page and the roadmap. That day,
`tour/threads.md` still listed T-0266, T-0268, T-0248 and §22.8's query as not built, and
`tour/safety.mdx` warned of the data race T-0268 had closed.

**What it would take.** Either a habit (a change that finishes a listed feature edits the
page), or generating what can be generated: a page's "not built yet" table from task ids,
failing the build when one is `done`; the roadmap from `docs/spec/19-roadmap.md`; the
release list from `docs/releases/`.
