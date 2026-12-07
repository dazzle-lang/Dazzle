---
id: T-0252
title: An agent eval: fixed requests, built offline, measured over time
milestone: M20
status: done
kind: feature
area: llm-tooling
where: `tools/agent_eval.py`, `tests/agent_eval/`
---

**Done 2026-12-06, as the user decided that day: runs by hand, judged and recorded by the
script.** The sandbox and its proxy are gone. A run is the user's: an empty folder, a new
agent session, and only the request's prompt (`python3 tools/agent_eval.py prompt paddle`).
Then `python3 tools/agent_eval.py record paddle SESSION.jsonl FOLDER` reads the saved session
(on Linux, `~/.claude/projects/<that folder's path, with dashes>/<id>.jsonl`), judges the
folder with `dz` and adds a line to `history.jsonl`. `tests/agent_eval/README.md` has the
steps. The first run, the paddle request, was to be **the last step of 0.4** (the user,
2026-12-06). It ran on 2026-12-07, with the rest of the 0.4 plan still open. It finished in
28 turns and about 4 minutes: it built, its 8 tests passed, and the agent met no compile
error. The user told it "use the master, not 0.3" mid-run, so it built `dz` from `master`
(`215a363`). `tests/agent_eval/HISTORY.md` has the row.

| Where the code is | |
|---|---|
| the eval: the prompt, reading a session, judging the folder, history | `tools/agent_eval.py` |
| the requests and what each must print | `tests/agent_eval/requests.toml` |
| how to run it, and what is recorded | `tests/agent_eval/README.md` |
| unit tests of the reading, the judging and the requests | `tools/test_agent_eval.py` |

M20's criterion, made measurable as Breakout was M12's. Without it, whether a change to the
primer, `dz doc` or a diagnostic helped an agent is a guess.

**What it would take.** A handful of fixed requests, each one line as a user would write it
("a command-line word counter", "a small raylib game with a paddle", …), run by an agent in a
clean sandbox with only the repository's URL, the network cut after setup. For each run:
whether it finished, the turns taken, the compile errors met and which codes, and the
`dz` commands it used. Kept per run, as the benchmarks' history is, so a release can say it
got better.

The codes met most often are the input to T-0059 (diagnostics for habits from Rust and C++).

**Decided 2026-12-06 (the user):** **keep the eval, drop the sandboxed harness and its proxy**: the eval reads and records hand runs. Next is still the user's hand run.
