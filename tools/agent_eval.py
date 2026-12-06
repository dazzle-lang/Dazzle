#!/usr/bin/env python3
"""An agent eval: fixed requests, run by hand, measured over time (T-0252).

A run is an agent session (Claude Code) the user opens in an empty folder, outside any Dazzle
checkout, and sends one request: `prompt` prints it. The agent is given only the repository's
URL. Afterwards this script reads what the session saved and the folder it left, and records:

- whether it **finished**: the project left behind checks, builds, passes its tests and
  behaves as `tests/agent_eval/requests.toml` says, as the `dz` given here judges it;
- the turns and the time taken, the compile errors met and their codes, and the `dz`
  commands used.

    python3 tools/agent_eval.py prompt paddle               # the message to send
    python3 tools/agent_eval.py record paddle SESSION.jsonl FOLDER --dry-run
    python3 tools/agent_eval.py record paddle SESSION.jsonl FOLDER
    python3 tools/agent_eval.py measure SESSION.jsonl       # the numbers alone
    python3 tools/agent_eval.py render                      # HISTORY.md from history.jsonl

A run by hand is not sealed: the user's own `CLAUDE.md` and memory load, and the network
stays on. So the eval records which machine and model a run was, and compares runs only
within one model. It was a sandbox with its network cut until 2026-12-06, when the user
chose runs by hand over a harness that needs a token and costs money each run.

`record` builds the project and runs what it built, on this machine and as this user: read
what the agent wrote first.
"""

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
import tomllib
from collections import Counter
from datetime import date, datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SUITE = ROOT / "tests" / "agent_eval"
REQUESTS = SUITE / "requests.toml"
HISTORY = SUITE / "history.jsonl"
RENDERED = SUITE / "HISTORY.md"

URL = "https://github.com/dazzle-lang/Dazzle"
PROMPT = "Use the language at {url} to {ask}"


def requests():
    return {r["name"]: r for r in tomllib.loads(REQUESTS.read_text(encoding="utf-8"))["request"]}


def prompt(request, url=URL):
    """The one message the user sends: the request, lower-cased into a sentence."""
    ask = request["ask"]
    return PROMPT.format(url=url, ask=ask[0].lower() + ask[1:])


# ---------------------------------------------------------------------------
# What a transcript says
# ---------------------------------------------------------------------------

COMMANDS = (
    "new agent run build c test bench check fix explain doc examples "
    "placements hir lex parse expand fmt lsp api query rename"
).split()
COMPILES = {"run", "build", "c", "test", "bench", "check", "fix", "placements", "hir"}

# `dz` as a command, by any path: not `crates/dz --root`, and not `x.dz`.
DZ_COMMAND = re.compile(r"(?<![\w.-])dz[ \t]+(" + "|".join(COMMANDS) + r")(?![\w-])([ \t]+search\b)?")
# A diagnostic as printed, and as `--format=json` writes it.
PRINTED = re.compile(r"^(error|warning)\[(DZ\d{4})\]", re.MULTILINE)
AS_JSON = re.compile(r'"code": ?"(DZ\d{4})", ?"severity": ?"(error|warning)"')
# The C compiler's own error, which is always a bug in Dazzle (an error in generated C is the
# compiler's, invariant 7); `#line` names the `.dz`.
C_ERROR = re.compile(r"^[^\s:][^:\n]*\.(?:c|h|cpp|hpp|dz):\d+:(?:\d+:)? (?:fatal )?error:", re.MULTILINE)
CRASH = re.compile(r"^thread '[^']*'(?: \(\d+\))? panicked at", re.MULTILINE)


def events(text):
    for line in text.splitlines():
        try:
            event = json.loads(line)
        except ValueError:
            continue
        if isinstance(event, dict):
            yield event


def blocks(event, kind):
    content = (event.get("message") or {}).get("content")
    if isinstance(content, list):
        yield from (b for b in content if isinstance(b, dict) and b.get("type") == kind)


def text_of(content):
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        return "\n".join(b.get("text", "") for b in content if isinstance(b, dict))
    return ""


def when(event):
    try:
        return datetime.fromisoformat(event["timestamp"].replace("Z", "+00:00"))
    except (KeyError, AttributeError, ValueError):
        return None


def measure(text):
    """The numbers in a session as Claude Code saves it, or as `--output-format stream-json`
    writes it.

    `turns` is the agent's own count where the stream has a result, and otherwise the number
    of messages it sent. `seconds` is from the first event to the last. A diagnostic is
    counted each time the agent was shown it, so one left unfixed through three builds
    counts three times."""
    m = {
        "model": None,
        "turns": 0,
        "seconds": None,
        "cost_usd": None,
        "errors": Counter(),
        "warnings": Counter(),
        "commands": Counter(),
        "c_errors": 0,
        "crashes": 0,
    }
    compiling, messages, times = set(), set(), []
    for event in events(text):
        if event.get("isSidechain"):
            continue
        if stamp := when(event):
            times.append(stamp)
        kind = event.get("type")
        if kind == "system" and event.get("subtype") == "init":
            m["model"] = event.get("model")
        elif kind == "assistant":
            message = event.get("message") or {}
            messages.add(message.get("id") or len(messages))
            m["model"] = m["model"] or message.get("model")
            for use in blocks(event, "tool_use"):
                if use.get("name") != "Bash":
                    continue
                for found in DZ_COMMAND.finditer((use.get("input") or {}).get("command", "")):
                    name, search = found.group(1), found.group(2)
                    m["commands"]["doc search" if name == "doc" and search else name] += 1
                    if name in COMPILES:
                        compiling.add(use.get("id"))
        elif kind == "user":
            for result in blocks(event, "tool_result"):
                # Only what a compile said: `dz explain` and `dz doc` quote codes too.
                if result.get("tool_use_id") not in compiling:
                    continue
                out = text_of(result.get("content"))
                for severity, code in PRINTED.findall(out):
                    m[severity + "s"][code] += 1
                for code, severity in AS_JSON.findall(out):
                    m[severity + "s"][code] += 1
                m["c_errors"] += len(C_ERROR.findall(out))
                m["crashes"] += len(CRASH.findall(out))
        elif kind == "result":
            m["turns"] = event.get("num_turns") or 0
            m["cost_usd"] = event.get("total_cost_usd")
    if not m["turns"]:
        m["turns"] = len(messages)
    if len(times) > 1:
        m["seconds"] = round((max(times) - min(times)).total_seconds())
    return m


# ---------------------------------------------------------------------------
# Did it finish?
# ---------------------------------------------------------------------------


def projects(folder):
    """Every `dazzle.toml` under `folder`, the latest written first."""
    found = []
    for base, dirs, files in os.walk(folder):
        dirs[:] = [d for d in dirs if not d.startswith(".") and d not in ("build", "vendor", "target")]
        if "dazzle.toml" in files:
            found.append(Path(base) / "dazzle.toml")
            dirs[:] = []
    return sorted(found, key=lambda p: p.stat().st_mtime, reverse=True)


def behaves(stdout, run):
    return all(re.search(p, stdout) for p in run.get("expect", [])) and not any(
        re.search(p, stdout) for p in run.get("absent", [])
    )


def verify_project(dz, project, request, log):
    """`builds`, `tests` and `behaves` (None with nothing to run) for one project."""
    out = {"builds": False, "tests": False, "behaves": None if not request.get("runs") else False}
    where = project.parent

    def step(command, cwd):
        log.write(f"$ {' '.join(map(str, command))}  (in {cwd})\n")
        try:
            done = subprocess.run(command, cwd=cwd, capture_output=True, text=True, errors="replace",
                                  stdin=subprocess.DEVNULL, timeout=900)
        except subprocess.TimeoutExpired:
            log.write("timed out\n")
            return None
        except OSError as e:
            log.write(f"{e}\n")
            return None
        log.write(f"{done.stdout}{done.stderr}exit {done.returncode}\n")
        return done if done.returncode == 0 else None

    if not step([dz, "check", "."], where):
        return out
    built = step([dz, "build", "."], where)
    if not built:
        return out
    out["builds"] = True
    out["tests"] = bool(step([dz, "test", "."], where))
    if not request.get("runs"):
        return out
    exe = re.findall(r"^built (.+)$", built.stdout, re.MULTILINE)
    if not exe:
        return out
    exe = (where / exe[-1].strip()).resolve()
    with tempfile.TemporaryDirectory(prefix="dz-eval-") as scratch:
        for name, text in request.get("files", {}).items():
            (Path(scratch) / name).write_text(text, encoding="utf-8")
        out["behaves"] = True
        for run in request["runs"]:
            done = step([str(exe)] + run.get("args", []), scratch)
            if not done or not behaves(done.stdout, run):
                out["behaves"] = False
                break
    return out


def verify(dz, folder, request, log):
    """The best of the projects left: an agent may leave a scratch one beside the real one."""
    best = {"builds": False, "tests": False, "behaves": None if not request.get("runs") else False}
    for project in projects(folder)[:4]:
        log.write(f"== {project}\n")
        got = verify_project(dz, project, request, log)
        if sum(map(bool, got.values())) > sum(map(bool, best.values())):
            best = got
    return best


def finished(record):
    return bool(record["builds"] and record["tests"] and record["behaves"] is not False)


def output_of(command, cwd=ROOT):
    try:
        return subprocess.run(command, capture_output=True, text=True, cwd=cwd, check=True).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return None


def cmd_record(options):
    known = requests()
    if options.request not in known:
        sys.exit(f"error: no request named {options.request}; there are {', '.join(known)}")
    request = known[options.request]
    transcript, folder = Path(options.transcript), Path(options.folder)
    if not transcript.is_file():
        sys.exit(f"error: {transcript} is not a file")
    if not folder.is_dir():
        sys.exit(f"error: {folder} is not a folder")
    m = measure(transcript.read_text(encoding="utf-8", errors="replace"))
    # A path is resolved here, since each step runs in the project's folder; a bare name is
    # found on PATH.
    dz = str(Path(options.dz).resolve()) if os.sep in options.dz or "/" in options.dz else options.dz
    options.dz = dz
    record = {
        # The day of the run, not of recording it, which may be days later.
        "date": date.fromtimestamp(transcript.stat().st_mtime).isoformat(),
        "request": request["name"],
        "mode": "hand",
        "model": options.model or m["model"],
        "dz_version": output_of([options.dz, "--version"], cwd=folder),
        "turns": m["turns"],
        "seconds": m["seconds"],
        "cost_usd": m["cost_usd"],
        "errors": dict(sorted(m["errors"].items())),
        "warnings": dict(sorted(m["warnings"].items())),
        "commands": dict(sorted(m["commands"].items())),
        "c_errors": m["c_errors"],
        "crashes": m["crashes"],
    }
    if options.note:
        record["note"] = options.note
    log_path = folder / "verify.log"
    with open(log_path, "w", encoding="utf-8") as log:
        record.update(verify(options.dz, folder, request, log))
    record["finished"] = finished(record)
    print(json.dumps(record, indent=2))
    print(f"what was run, and what it printed: {log_path}", file=sys.stderr)
    if not options.dry_run:
        write(read() + [record])
        RENDERED.write_text(render(read()), encoding="utf-8")
        print(f"recorded in {HISTORY.relative_to(ROOT)}", file=sys.stderr)


# ---------------------------------------------------------------------------
# The history
# ---------------------------------------------------------------------------


def read(path=HISTORY):
    if not path.exists():
        return []
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines() if line.strip()]


def write(records, path=HISTORY):
    lines = [json.dumps(r, ensure_ascii=False, separators=(", ", ": ")) for r in records]
    path.write_text("".join(line + "\n" for line in lines), encoding="utf-8")


def tally(counts):
    """`DZ0501 ×3, DZ0415`, the commonest first."""
    ordered = sorted(counts.items(), key=lambda kv: (-kv[1], kv[0]))
    return ", ".join(name if n == 1 else f"{name} ×{n}" for name, n in ordered)


def yes(value):
    return {True: "yes", False: "no", None: "—"}[value]


def minutes(seconds):
    return "—" if seconds is None else f"{seconds / 60:.0f}"


def render(records):
    lines = [
        "# The agent eval over time",
        "",
        "Written by `python3 tools/agent_eval.py render` from `history.jsonl`; do not edit it by",
        "hand. [`README.md`](README.md) says what is run and measured. Rows are compared only",
        "within one table, one model's. One run of a request is one sample of something that",
        "varies a lot, so read several.",
    ]
    if not records:
        return "\n".join(lines + ["", "Nothing is recorded yet.", ""])
    groups = {}
    for r in records:
        groups.setdefault(r.get("model") or "unknown model", []).append(r)
    for model, rows in sorted(groups.items()):
        lines += [
            "",
            f"## {model}",
            "",
            "| Date | `dz` | Request | Finished | Built | Tests | Behaves | Turns | Minutes | Errors met | C errors, crashes | `dz` commands | Note |",
            "|---|---|---|---|---|---|---|---:|---:|---|---|---|---|",
        ]
        for r in rows:
            broken = ", ".join(
                f"{r[key]} {what}" for key, what in (("c_errors", "C"), ("crashes", "crashes")) if r.get(key)
            )
            lines.append(
                f"| {r['date']} | {r.get('dz_version') or '—'} | {r['request']} | {yes(r['finished'])} | "
                f"{yes(r['builds'])} | {yes(r['tests'])} | {yes(r['behaves'])} | {r['turns']} | "
                f"{minutes(r.get('seconds'))} | {tally(r['errors'])} | {broken} | {tally(r['commands'])} | "
                f"{r.get('note', '')} |"
            )
    met, warned = Counter(), Counter()
    for r in records:
        met.update(r["errors"])
        warned.update(r["warnings"])
    for title, counts in (("Errors met most often", met), ("Warnings met most often", warned)):
        if counts:
            lines += ["", f"## {title}", "", "Over every run; `dz explain` says what each is.", ""]
            lines += [f"- `{code}`: {n}" for code, n in sorted(counts.items(), key=lambda kv: (-kv[1], kv[0]))[:15]]
    return "\n".join(lines + [""])


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    sub = parser.add_subparsers(dest="command", required=True)
    say = sub.add_parser("prompt", help="the message to send the agent for a request")
    say.add_argument("request", nargs="?", help="its name; every request's without one")
    say.add_argument("--url", default=URL, help=f"the repository the agent is given ({URL})")
    rec = sub.add_parser("record", help="judge a run by hand and add it to the history")
    rec.add_argument("request", help="the request it was, by name")
    rec.add_argument("transcript", help="the session as Claude Code saved it (a .jsonl)")
    rec.add_argument("folder", help="the folder the agent worked in")
    rec.add_argument("--dz", default="dz", help="the `dz` that judges the project (the one on PATH)")
    rec.add_argument("--model", help="the agent's model, where the transcript does not say")
    rec.add_argument("--note", help="anything the numbers do not say, such as the machine")
    rec.add_argument("--dry-run", action="store_true", help="print the record, add nothing")
    again = sub.add_parser("measure", help="the numbers in a transcript")
    again.add_argument("transcript", nargs="+")
    sub.add_parser("render", help="write HISTORY.md from history.jsonl")
    options = parser.parse_args(sys.argv[1:] if argv is None else argv)
    if options.command == "prompt":
        known = requests()
        if options.request and options.request not in known:
            sys.exit(f"error: no request named {options.request}; there are {', '.join(known)}")
        for name, request in known.items():
            if options.request in (None, name):
                print(prompt(request, options.url) if options.request else f"{name}: {prompt(request, options.url)}")
    elif options.command == "record":
        cmd_record(options)
    elif options.command == "measure":
        for path in options.transcript:
            print(path, json.dumps(measure(Path(path).read_text(encoding="utf-8")), indent=2))
    else:
        RENDERED.write_text(render(read()), encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
