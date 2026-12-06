# The agent eval

M20's criterion, measured (T-0252): an agent given only the repository's URL installs `dz`,
makes a project and gets it working. Whether a change to the primer, `dz doc` or a diagnostic
helped is otherwise a guess.

## A run

The requests are in [`requests.toml`](requests.toml). A run is one request, given by hand to
an agent session (Claude Code) on any machine:

1. Make an empty folder outside any Dazzle checkout and open a new session in it.
2. Send only the request's prompt, which names the repository and nothing else:

   ```bash
   python3 tools/agent_eval.py prompt paddle
   ```

3. Let it work until it says it is done. Answer only what it asks; give no hints.
4. Judge and record it, with the session as Claude Code saved it (on Linux,
   `~/.claude/projects/<the folder's path, with dashes>/<id>.jsonl`) and the folder:

   ```bash
   python3 tools/agent_eval.py record paddle SESSION.jsonl FOLDER --note "laptop, Windows"
   ```

   `--dry-run` prints the record and adds nothing. `--dz PATH` picks the compiler that judges
   the project; it is the one on `PATH` otherwise. `record` builds the project and runs what
   it built, on this machine and as this user, so read what the agent wrote first.

A run by hand is not sealed: the machine's own `CLAUDE.md`, memory and tools load, and the
network stays on. `--note` says what was unusual. Until 2026-12-06 the eval ran each request
in a sandbox with its network cut after setup; the user chose runs by hand over a harness that
needs a token and costs money every run.

## What is recorded

One line of `history.jsonl` per run, and [`HISTORY.md`](HISTORY.md) written from it:

| | |
|---|---|
| `finished` | `builds`, `tests` and, where the request runs the program, `behaves`, as `record` judges the folder: `dz check`, `dz build`, `dz test`, then the program run on the request's files |
| `turns`, `seconds` | messages the agent sent, and the time from the session's first event to its last |
| `errors`, `warnings` | each code, counted each time a compile showed it to the agent |
| `commands` | the `dz` commands it ran |
| `c_errors`, `crashes` | C compiler errors and compiler panics: Dazzle's bugs, to be filed |
| `model`, `dz_version`, `note` | the agent's model as the session says, the judging `dz`, and the note |

`verify.log`, in the folder, has every command `record` ran and what it printed.

The codes met most often are what diagnostics for habits from other languages (T-0059) work
from. `python3 tools/agent_eval.py measure SESSION.jsonl` reads a session's numbers alone.

One run of a request is one sample of something that varies a lot: compare several, and only
within one model.
