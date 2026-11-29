# The agent eval

M20's criterion, measured (T-0252): an agent given the repository's URL installs `dz`, makes
a project and works with no network after setup. Whether a change to the primer, `dz doc` or
a diagnostic helped is otherwise a guess.

## Running it

Linux, with `bwrap`, a C++ compiler, Claude Code and, for `paddle`, raylib's X11 and OpenGL
development packages. Rust too, while the latest release lacks what the guide needs and the
agent builds `dz` from source.

```bash
claude setup-token                         # once; or use an API key
```

```bash
export CLAUDE_CODE_OAUTH_TOKEN=...         # or ANTHROPIC_API_KEY
```

```bash
python3 tools/agent_eval.py run --record
```

Every run costs money: `--budget` caps a turn (5 USD) and `--timeout` its minutes (30). The
commands the agent runs can read the token, and during setup they can reach GitHub, so use
one you can revoke.

| To | Add |
|---|---|
| test this checkout's compiler, primer and `dz doc` before pushing | `--dz target/release/dz` |
| run one request, several times | `--request words --repeat 3` |
| compare models | `--model opus` (the default is `sonnet`) |
| see what the sandbox installed | `--keep` |

Transcripts, the projects the agent wrote and the harness's `verify.log` are under
`target/agent_eval/`.

## What a run is

The requests are in [`requests.toml`](requests.toml). Each gets its own sandbox: an empty
home, the system read-only, Rust's toolchain, and nothing of this machine's user, so no
`CLAUDE.md`, memory or earlier `dz`.

1. **Setup**, with GitHub, the website and crates.io reachable: the agent is given the
   repository's URL and told to install what it needs.
2. **The network is cut.** Only the agent's own API stays, and a request's `allow`.
3. **The request**, one line, in the same conversation.
4. **The harness decides**, in the sandbox: does the project check, build, pass its tests
   and behave.

With `--dz` there is no setup: that `dz` is installed and the request says the language.

The agent has no web search and no subagents, and no `WebFetch` after the cut.

## What is recorded

One line of `history.jsonl` per run, and [`HISTORY.md`](HISTORY.md) written from it:

| | |
|---|---|
| `finished` | `builds`, `tests` and, where the request runs the program, `behaves` |
| `ended` | `done`, or why the agent stopped: `timed out`, its budget, `setup failed` |
| `turns`, `setup_turns` | as Claude Code counts them, and likewise `seconds` and `cost_usd` |
| `errors`, `warnings` | each code, counted each time a compile showed it to the agent |
| `commands` | the `dz` commands it ran |
| `cpp_errors`, `crashes` | C++ errors and compiler panics: Dazzle's bugs, to be filed |
| `refused` | hosts it tried to reach after the cut and could not |

An API failure records nothing and stops the eval.

The codes met most often are what T-0059 (diagnostics for habits from Rust and C++) works
from. `python3 tools/agent_eval.py measure <file.jsonl>` reads a transcript again.

One run of a request is one sample of something that varies a lot: compare several, and only
within one model and mode.
