---
id: T-0252
title: An agent eval: fixed requests, built offline, measured over time
milestone: M20
status: open
kind: feature
area: llm-tooling
where: `tools/agent_eval.py`, `tests/agent_eval/`
---

**Built 2026-11-28, not yet run with a real agent.**

**Next: the user tries it by hand first, on another PC**, rather than with a token:

1. Make an empty folder outside any Dazzle checkout and open a new agent session in it.
2. Send only: `Use the language at https://github.com/dazzle-lang/Dazzle to write a small
   raylib game where a paddle keeps a ball from falling.`
3. Afterwards, read the saved session (on Linux,
   `~/.claude/projects/<that folder's path, with dashes>/<id>.jsonl`):
   `python3 tools/agent_eval.py measure <file>` gives turns, codes and `dz` commands, not the
   model or the cost. Then `dz check`, `dz build` and `dz test` in the project it left.

A hand run is not the sandbox's: the user's own `CLAUDE.md` and rules load, and the network
stays on, so it is not recorded in `history.jsonl`. Open, the user's to decide: whether to
cut the harness down to reading and recording hand runs, dropping the sandbox and proxy.

The sandboxed run, if wanted, needs a token and costs money:

```text
export CLAUDE_CODE_OAUTH_TOKEN=...    # from `claude setup-token`
python3 tools/agent_eval.py run --record
```

| Where the code is | |
|---|---|
| the harness: sandbox, proxy, transcript parsing, verification, history | `tools/agent_eval.py` |
| the requests and what each must print | `tests/agent_eval/requests.toml` |
| how to run it, and what is recorded | `tests/agent_eval/README.md` |
| unit tests of the parsing and the requests | `tools/test_agent_eval.py` |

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
