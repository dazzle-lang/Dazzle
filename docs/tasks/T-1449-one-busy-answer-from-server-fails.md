---
id: T-1449
title: One busy answer from a server fails a release's build
milestone: M12
status: done
kind: bug
area: tool
filed: 2026-12-27
---

The trial run of the 0.6.0 release lost its Windows target to one `503: Backend.max_conn reached` from GitHub, met while downloading LLVM's license. `tools/release.py` asks again now, after 5, 20 and 60 seconds, where the server
is too busy or cannot be reached; a 404 fails at once.

## Where the code is

| What | Where |
|---|---|
| asking again | `tools/release.py`: `opened` |
