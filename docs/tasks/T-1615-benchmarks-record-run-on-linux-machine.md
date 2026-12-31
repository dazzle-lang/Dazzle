---
id: T-1615
title: Benchmarks: record a run on the Linux machine, with debug builds by Cranelift
milestone: none
status: open
kind: feature
area: tooling
filed: 2026-12-31
---

The website's benchmarks page still shows debug builds through C, 0.6's. Since [T-1606](T-1606-debug-builds-made-by-cranelift.md) Cranelift makes them, in
less time, and the tools and the page are ready for it ([T-1613](T-1613-benchmarks-debug-build-by-cranelift-has.md)). Every number on the page is of one Linux
machine, so the run is to be made there (the user, 2026-12-31), with nothing else running:

```bash
git pull
cargo build --release -p dz
python3 tools/release.py tcc --target x86_64-linux --out build/tcc
mkdir -p target/release/lib && cp -r build/tcc/lib/tcc target/release/lib/
python3 tools/bench_programs.py --record --markdown tests/bench_programs/RESULTS.md
python3 tools/bench_scale.py --sizes 100 --modes debug,release --markdown scale.md
```

Then:

- commit what the first wrote, `latest.json`, `history.jsonl`, `HISTORY.md` and `RESULTS.md`. The page's charts read `latest.json`, and show a row
  "Cranelift" once a run has it.
- In the website's `src/content/docs/project/benchmarks.mdx`, write again what is by hand: the text under "Debug build" and the tables of "At scale", from `scale.md`,
  with a column "Dazzle, Cranelift".
- Run the site's deploy.
