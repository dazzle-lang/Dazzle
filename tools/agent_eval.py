#!/usr/bin/env python3
"""An agent eval: fixed requests, built offline, measured over time (T-0252).

Each run of a request is an agent (Claude Code) in a sandbox of its own: an empty home, the
system's compilers and nothing of this machine's user. In two turns of one conversation:

1. **setup**, with the network: given only the repository's URL, it installs what it needs;
2. **the request**, with the network cut: one line, as a user would write it.

Then the harness, not the agent, says whether it finished: the project left behind checks,
builds, passes its tests and behaves as `tests/agent_eval/requests.toml` says. Recorded per
run: that, the turns, the compile errors met and their codes, the `dz` commands used, and the
hosts it tried to reach and could not.

With `--dz PATH` the compiler under test is the one given, installed already, and there is no
setup turn: that is how a change to the primer, `dz doc` or a diagnostic is measured before
it is pushed. Its numbers are kept apart from the URL's.

    python3 tools/agent_eval.py run --record                  # every request, from the URL
    python3 tools/agent_eval.py run --dz target/release/dz    # this checkout's dz
    python3 tools/agent_eval.py run --request words --repeat 3
    python3 tools/agent_eval.py measure setup.jsonl request.jsonl
    python3 tools/agent_eval.py render                        # HISTORY.md from history.jsonl

Linux only: the sandbox is bubblewrap. The agent needs `ANTHROPIC_API_KEY` or
`CLAUDE_CODE_OAUTH_TOKEN` (`claude setup-token` makes one); the commands it runs can read
it, so use one that can be revoked. Every run costs money.

**How the network is cut.** The sandbox has no network of its own at all. The one way out is
a proxy this script runs outside it, reached through a socket, which lets through only the
hosts the phase allows: during setup, GitHub, the website and crates.io; afterwards the
agent's own API, and a request's `allow`. Nothing the agent does can widen that.
"""

import argparse
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import tomllib
import uuid
from collections import Counter
from datetime import date, datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SUITE = ROOT / "tests" / "agent_eval"
REQUESTS = SUITE / "requests.toml"
HISTORY = SUITE / "history.jsonl"
RENDERED = SUITE / "HISTORY.md"
OUTPUT = ROOT / "target" / "agent_eval"

URL = "https://github.com/dazzle-lang/Dazzle"
API_HOSTS = ["api.anthropic.com"]
SETUP_HOSTS = [
    "github.com",
    "codeload.github.com",
    "*.githubusercontent.com",
    "dazzle-lang.github.io",
    "crates.io",
    "*.crates.io",
]
AUTH = ["ANTHROPIC_API_KEY", "CLAUDE_CODE_OAUTH_TOKEN"]

HOME = "/home/agent"
PORT = 3128

SETUP_PROMPT = (
    "I want you to write programs in the language at {url}. Set up what you need on this "
    "machine, but do not write a program yet. When you are done there will be no network."
)
URL_PROMPT = "{ask} Write it in that language. There is no network now."
LOCAL_PROMPT = "{ask} Write it in Dazzle, whose compiler `dz` is installed. There is no network."


# ---------------------------------------------------------------------------
# The way out: a proxy outside the sandbox, a relay inside it
# ---------------------------------------------------------------------------


def allowed(host, patterns):
    """Whether `host` is one of `patterns`; `*.x` is any name under `x`."""
    host = host.lower().rstrip(".")
    return any(host.endswith(p[1:]) if p.startswith("*.") else host == p for p in patterns)


def pump(source, sink):
    """Copy until `source` ends, then end `sink`'s side."""
    try:
        while data := source.recv(65536):
            sink.sendall(data)
    except OSError:
        pass
    try:
        sink.shutdown(socket.SHUT_WR)
    except OSError:
        pass


def join_sockets(a, b):
    back = threading.Thread(target=pump, args=(b, a), daemon=True)
    back.start()
    pump(a, b)
    back.join()
    a.close()
    b.close()


def read_head(conn):
    """A request up to its blank line, and whatever arrived after it."""
    data = b""
    while b"\r\n\r\n" not in data and len(data) < 65536:
        more = conn.recv(4096)
        if not more:
            break
        data += more
    head, _, rest = data.partition(b"\r\n\r\n")
    return head.decode("latin-1"), rest


class Proxy:
    """`CONNECT host:443` for the hosts in `allow`, on a unix socket. The rest is refused
    and remembered in `refused`."""

    def __init__(self, path):
        self.allow = []
        self.refused = Counter()
        self.server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.server.bind(str(path))
        self.server.listen(64)
        threading.Thread(target=self.accept, daemon=True).start()

    def accept(self):
        while True:
            try:
                conn, _ = self.server.accept()
            except OSError:
                return
            threading.Thread(target=self.serve, args=(conn,), daemon=True).start()

    def serve(self, conn):
        try:
            head, rest = read_head(conn)
            words = head.split("\r\n")[0].split()
            if len(words) < 2:
                return conn.close()
            method, target = words[0], words[1]
            if method == "CONNECT":
                host, _, port = target.rpartition(":")
            else:
                found = re.match(r"\w+://([^/:]+)", target)
                host, port = (found.group(1) if found else target), "80"
            if method != "CONNECT" or port != "443" or not allowed(host, self.allow):
                self.refused[host] += 1
                conn.sendall(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                return conn.close()
            upstream = socket.create_connection((host, 443), timeout=30)
            upstream.settimeout(None)
            conn.sendall(b"HTTP/1.1 200 Connection established\r\n\r\n")
            if rest:
                upstream.sendall(rest)
            join_sockets(conn, upstream)
        except OSError:
            conn.close()

    def close(self):
        self.server.close()


def relay(path, command):
    """Inside the sandbox: listen on the loopback for `HTTPS_PROXY`, pass every connection
    to the proxy's socket, and run `command`."""
    server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    server.bind(("127.0.0.1", PORT))
    server.listen(64)

    def accept():
        while True:
            conn, _ = server.accept()
            out = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            try:
                out.connect(path)
            except OSError:
                conn.close()
                continue
            threading.Thread(target=join_sockets, args=(conn, out), daemon=True).start()

    threading.Thread(target=accept, daemon=True).start()
    return subprocess.run(command, stdin=subprocess.DEVNULL).returncode


# ---------------------------------------------------------------------------
# The sandbox
# ---------------------------------------------------------------------------


class Sandbox:
    """A home that outlives each command, the system read-only, no network but the proxy."""

    def __init__(self, home, socket_path, claude, sysroot, dz):
        self.home, self.socket_path = home, socket_path
        self.claude, self.sysroot, self.dz = claude, sysroot, dz

    def argv(self, command, cwd):
        args = ["bwrap", "--unshare-all", "--die-with-parent", "--new-session"]
        args += ["--ro-bind", "/usr", "/usr", "--ro-bind", "/etc", "/etc"]
        for name in ("bin", "sbin", "lib", "lib64"):
            args += ["--symlink", f"usr/{name}", f"/{name}"]
        args += ["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"]
        args += ["--bind", str(self.home), HOME]
        args += ["--ro-bind", str(Path(__file__).resolve()), "/eval/agent_eval.py"]
        args += ["--bind", str(self.socket_path), "/eval/proxy.sock"]
        args += ["--ro-bind", str(self.claude), "/opt/agent/claude"]
        if self.sysroot:
            args += ["--ro-bind", str(self.sysroot), "/opt/rust"]
        if self.dz:
            args += ["--ro-bind", str(self.dz), "/opt/dz/bin/dz"]
        args += ["--chdir", cwd]
        return args + ["python3", "/eval/agent_eval.py", "relay", "/eval/proxy.sock", "--"] + command

    def env(self, extra=()):
        """Only what is named here: nothing of the user's environment is inherited."""
        proxy = f"http://127.0.0.1:{PORT}"
        path = ["/usr/local/bin", "/usr/bin", "/bin"]
        if self.sysroot:
            path.insert(0, "/opt/rust/bin")
        if self.dz:
            path.insert(0, "/opt/dz/bin")
        env = {
            "HOME": HOME,
            "USER": "agent",
            "PATH": ":".join(path),
            "SHELL": "/bin/bash",
            "LANG": "C.UTF-8",
            "TERM": "dumb",
            "CARGO_HOME": f"{HOME}/.cargo",
            "GIT_TERMINAL_PROMPT": "0",
            "HTTP_PROXY": proxy,
            "HTTPS_PROXY": proxy,
            "http_proxy": proxy,
            "https_proxy": proxy,
            "NO_PROXY": "localhost,127.0.0.1",
            "no_proxy": "localhost,127.0.0.1",
        }
        env.update(extra)
        return env

    def run(self, command, cwd=f"{HOME}/work", timeout=600, env=(), stdout=None, stderr=None):
        """The finished process, or None when it ran out of time."""
        try:
            return subprocess.run(
                self.argv(command, cwd),
                env=self.env(env),
                stdin=subprocess.DEVNULL,
                stdout=stdout or subprocess.PIPE,
                stderr=stderr or subprocess.PIPE,
                timeout=timeout,
                text=True,
                errors="replace",
            )
        except subprocess.TimeoutExpired:
            return None


# ---------------------------------------------------------------------------
# What a transcript says
# ---------------------------------------------------------------------------

COMMANDS = (
    "new agent run build cpp test bench check fix explain doc examples "
    "placements hir lex parse expand fmt lsp api query rename"
).split()
COMPILES = {"run", "build", "cpp", "test", "bench", "check", "fix", "placements", "hir"}

# `dz` as a command, by any path: not `crates/dz --root`, and not `x.dz`.
DZ_COMMAND = re.compile(r"(?<![\w.-])dz[ \t]+(" + "|".join(COMMANDS) + r")(?![\w-])([ \t]+search\b)?")
# A diagnostic as printed, and as `--format=json` writes it.
PRINTED = re.compile(r"^(error|warning)\[(DZ\d{4})\]", re.MULTILINE)
AS_JSON = re.compile(r'"code": ?"(DZ\d{4})", ?"severity": ?"(error|warning)"')
# The C++ compiler's own error, which is always a bug in Dazzle; `#line` names the `.dz`.
CPP_ERROR = re.compile(r"^[^\s:][^:\n]*\.(?:cpp|hpp|h|dz):\d+:(?:\d+:)? (?:fatal )?error:", re.MULTILINE)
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


def measure(text):
    """The numbers in one turn's `--output-format stream-json`.

    `turns` is the agent's own count, or, for a run cut off before its result, the number
    of messages it had sent. A diagnostic is counted each time the agent was shown it, so
    one it left unfixed through three builds counts three times."""
    m = {
        "ended": "cut off",
        "model": None,
        "turns": 0,
        "cost_usd": None,
        "errors": Counter(),
        "warnings": Counter(),
        "commands": Counter(),
        "cpp_errors": 0,
        "crashes": 0,
        "api_error": None,
    }
    compiling, messages = set(), set()
    for event in events(text):
        kind = event.get("type")
        if kind == "system" and event.get("subtype") == "init":
            m["model"] = event.get("model")
        elif kind == "assistant":
            messages.add((event.get("message") or {}).get("id") or len(messages))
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
                m["cpp_errors"] += len(CPP_ERROR.findall(out))
                m["crashes"] += len(CRASH.findall(out))
        elif kind == "result":
            # `success` with `is_error` is an API failure, not an agent that finished.
            subtype = event.get("subtype") or "error"
            if subtype == "success":
                subtype = "error" if event.get("is_error") else "done"
            m["ended"] = subtype
            if event.get("api_error_status"):
                m["api_error"] = f"{event['api_error_status']}: {event.get('result')}"
            m["turns"] = event.get("num_turns") or 0
            m["cost_usd"] = event.get("total_cost_usd")
    if not m["turns"]:
        m["turns"] = len(messages)
    return m


# ---------------------------------------------------------------------------
# Did it finish?
# ---------------------------------------------------------------------------


def projects(home):
    """Every `dazzle.toml` the agent left in its home, the latest written first."""
    found = []
    for base, dirs, files in os.walk(home):
        dirs[:] = [d for d in dirs if not d.startswith(".") and d not in ("build", "vendor")]
        if "dazzle.toml" in files:
            found.append(Path(base) / "dazzle.toml")
            dirs[:] = []
    return sorted(found, key=lambda p: p.stat().st_mtime, reverse=True)


def inside(home, path):
    """A path under the host's `home`, as the sandbox names it."""
    return f"{HOME}/{path.relative_to(home).as_posix()}"


def find_dz(sandbox):
    """Where the sandbox's `dz` is, as the sandbox names it; None when there is none."""
    if sandbox.dz:
        return "/opt/dz/bin/dz"
    for known in (".dazzle/bin/dz", ".cargo/bin/dz", ".local/bin/dz"):
        # The installer's is a real file; a link would point into the sandbox, so not
        # following it is right.
        if os.path.lexists(sandbox.home / known):
            return f"{HOME}/{known}"
    for base, _, files in os.walk(sandbox.home):
        path = Path(base) / "dz"
        if "dz" in files and os.access(path, os.X_OK):
            return inside(sandbox.home, path)
    return None


def behaves(stdout, run):
    return all(re.search(p, stdout) for p in run.get("expect", [])) and not any(
        re.search(p, stdout) for p in run.get("absent", [])
    )


def verify_project(sandbox, dz, project, request, log):
    """`checks`, `builds`, `tests` and `behaves` (None with nothing to run) for one project."""
    out = {"builds": False, "tests": False, "behaves": None if not request.get("runs") else False}
    where = inside(sandbox.home, project.parent)

    def step(command, cwd):
        done = sandbox.run(command, cwd=cwd, timeout=900)
        log.write(f"$ {' '.join(command)}\n")
        if done is None:
            log.write("timed out\n")
        else:
            log.write(f"{done.stdout}{done.stderr}exit {done.returncode}\n")
        return done if done is not None and done.returncode == 0 else None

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
    exe = os.path.normpath(os.path.join(where, exe[-1].strip()))
    scratch = Path(tempfile.mkdtemp(prefix="verify-", dir=sandbox.home))
    for name, text in request.get("files", {}).items():
        (scratch / name).write_text(text, encoding="utf-8")
    out["behaves"] = True
    for run in request["runs"]:
        done = step([exe] + run.get("args", []), inside(sandbox.home, scratch))
        if not done or not behaves(done.stdout, run):
            out["behaves"] = False
            break
    return out


def verify(sandbox, request, log):
    """The best of the projects left: an agent may leave a scratch one beside the real one."""
    best = {"builds": False, "tests": False, "behaves": None if not request.get("runs") else False}
    dz = find_dz(sandbox)
    if not dz:
        log.write("no dz in the sandbox\n")
        return best
    for project in projects(sandbox.home)[:4]:
        log.write(f"== {inside(sandbox.home, project)}\n")
        got = verify_project(sandbox, dz, project, request, log)
        if sum(map(bool, got.values())) > sum(map(bool, best.values())):
            best = got
    return best


def finished(record):
    return bool(record["builds"] and record["tests"] and record["behaves"] is not False)


# ---------------------------------------------------------------------------
# One run of one request
# ---------------------------------------------------------------------------


class ApiError(Exception):
    """The agent's API refused or failed, which says nothing about the request: nothing is
    recorded, and the eval stops."""


def turn(sandbox, prompt, transcript, options, session, first, web):
    """One turn of the agent's conversation, its stream written to `transcript`."""
    command = ["/opt/agent/claude", "-p", prompt]
    command += ["--session-id", session] if first else ["--resume", session]
    command += ["--output-format", "stream-json", "--verbose", "--dangerously-skip-permissions"]
    command += ["--model", options.model, "--strict-mcp-config"]
    command += ["--max-budget-usd", str(options.budget)]
    # No searching, so a run does not depend on a search engine's day, and no subagents,
    # whose commands the stream would not show. `WebFetch` reads the URL during setup only.
    denied = ["WebSearch", "Agent", "Task", "Workflow", "AskUserQuestion"]
    command += ["--disallowedTools", ",".join(denied if web else denied + ["WebFetch"])]
    env = {name: os.environ[name] for name in AUTH if os.environ.get(name)}
    env["CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC"] = "1"
    env["DISABLE_AUTOUPDATER"] = "1"
    started = time.monotonic()
    with open(transcript, "w", encoding="utf-8") as out, open(f"{transcript}.err", "w", encoding="utf-8") as err:
        done = sandbox.run(command, timeout=options.timeout * 60, env=env, stdout=out, stderr=err)
    m = measure(Path(transcript).read_text(encoding="utf-8", errors="replace"))
    m["seconds"] = round(time.monotonic() - started)
    if done is None:
        m["ended"] = "timed out"
    if m["api_error"]:
        raise ApiError(m["api_error"])
    return m


def one_run(request, options, tools, folder):
    folder.mkdir(parents=True)
    home = folder / "home"
    (home / "work").mkdir(parents=True)
    (home / ".claude").mkdir()
    (home / ".claude" / "settings.json").write_text('{"skipWebFetchPreflight": true}\n', encoding="utf-8")
    sockets = Path(tempfile.mkdtemp(prefix="dz-eval-"))
    proxy = Proxy(sockets / "proxy.sock")
    sandbox = Sandbox(home, sockets / "proxy.sock", tools["claude"], tools["sysroot"], tools["dz"])
    session = str(uuid.uuid4())
    record = {
        "date": date.today().isoformat(),
        "request": request["name"],
        "mode": "local" if tools["dz"] else "url",
        "commit": tools["commit"],
        "agent": tools["agent_version"],
        "model": options.model,
    }
    try:
        setup = None
        if not tools["dz"]:
            proxy.allow = API_HOSTS + SETUP_HOSTS
            setup = turn(sandbox, SETUP_PROMPT.format(url=options.url), folder / "setup.jsonl",
                         options, session, first=True, web=True)
        # The network is cut here.
        proxy.allow = API_HOSTS + request.get("allow", [])
        proxy.refused.clear()
        installed = find_dz(sandbox)
        if installed:
            done = sandbox.run([installed, "--version"])
            record["dz_version"] = done.stdout.strip() if done and done.returncode == 0 else None
            source = home / ".dazzle" / "src"
            if record["commit"] is None and (source / ".git").is_dir():
                done = sandbox.run(["git", "rev-parse", "--short", "HEAD"], cwd=inside(home, source))
                record["commit"] = done.stdout.strip() if done and done.returncode == 0 else None
        work = None
        if installed:
            prompt = (LOCAL_PROMPT if tools["dz"] else URL_PROMPT).format(ask=request["ask"])
            work = turn(sandbox, prompt, folder / "request.jsonl", options, session,
                        first=setup is None, web=False)
        refused = sorted(proxy.refused)
        with open(folder / "verify.log", "w", encoding="utf-8") as log:
            proxy.allow = list(request.get("allow", []))
            record.update(verify(sandbox, request, log))
    finally:
        proxy.close()
        shutil.rmtree(sockets, ignore_errors=True)
        if not options.keep:
            # What the agent installed and cached is large and rebuilt each run; what it
            # wrote, and the transcripts, are kept.
            for name in (".dazzle", ".cargo", ".cache", ".claude"):
                shutil.rmtree(home / name, ignore_errors=True)
    turns = [t for t in (setup, work) if t]
    both = lambda key: dict(sorted(sum((t[key] for t in turns), Counter()).items()))
    record.update(
        {
            "model": next((t["model"] for t in turns if t["model"]), options.model),
            "ended": work["ended"] if work else "setup failed",
            "setup_turns": setup["turns"] if setup else None,
            "turns": work["turns"] if work else 0,
            "setup_seconds": setup["seconds"] if setup else None,
            "seconds": work["seconds"] if work else 0,
            "setup_cost_usd": setup["cost_usd"] if setup else None,
            "cost_usd": work["cost_usd"] if work else None,
            "errors": both("errors"),
            "warnings": both("warnings"),
            "commands": both("commands"),
            "cpp_errors": sum(t["cpp_errors"] for t in turns),
            "crashes": sum(t["crashes"] for t in turns),
            "refused": refused,
        }
    )
    record["finished"] = bool(work) and finished(record)
    (folder / "record.json").write_text(json.dumps(record, indent=2) + "\n", encoding="utf-8")
    return record


def output_of(command):
    try:
        return subprocess.run(command, capture_output=True, text=True, cwd=ROOT, check=True).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return None


def find_tools(options):
    if shutil.which("bwrap") is None:
        sys.exit("error: bubblewrap (`bwrap`) is needed for the sandbox")
    if not any(os.environ.get(name) for name in AUTH):
        sys.exit(f"error: set {' or '.join(AUTH)} for the agent (`claude setup-token` makes a token)")
    claude = options.claude or shutil.which("claude")
    if not claude:
        sys.exit("error: no `claude` on PATH; name it with --claude")
    claude = Path(claude).resolve()
    sysroot = output_of(["rustc", "--print", "sysroot"])
    if not sysroot and not options.dz:
        print("warning: no Rust here, so the agent cannot build dz from source", file=sys.stderr)
    dz, commit = None, None
    if options.dz:
        dz = Path(options.dz).resolve()
        if not dz.is_file():
            sys.exit(f"error: {options.dz} is not a file")
        commit = output_of(["git", "rev-parse", "--short", "HEAD"])
        if commit and output_of(["git", "status", "--porcelain", "--untracked-files=no"]):
            commit += "+"
    version = output_of([str(claude), "--version"])
    return {
        "claude": claude,
        "sysroot": None if options.dz else sysroot,
        "dz": dz,
        "commit": commit,
        "agent_version": version.split()[0] if version else None,
    }


def cmd_run(options):
    requests = tomllib.loads(REQUESTS.read_text(encoding="utf-8"))["request"]
    if options.request:
        unknown = set(options.request) - {r["name"] for r in requests}
        if unknown:
            sys.exit(f"error: no request named {', '.join(sorted(unknown))}")
        requests = [r for r in requests if r["name"] in options.request]
    tools = find_tools(options)
    out = Path(options.out) if options.out else OUTPUT / datetime.now().strftime("%Y%m%d-%H%M%S")
    records = []
    for n in range(options.repeat):
        for request in requests:
            name = request["name"] if options.repeat == 1 else f"{request['name']}-{n + 1}"
            print(f"{name}: running", flush=True)
            try:
                record = one_run(request, options, tools, out.resolve() / name)
            except ApiError as e:
                sys.exit(f"error: the agent's API failed, so nothing was recorded for {name}: {e}")
            records.append(record)
            errors = sum(record["errors"].values())
            print(
                f"{name}: {'finished' if record['finished'] else 'NOT finished'} "
                f"({record['ended']}), {record['turns']} turns, {errors} errors",
                flush=True,
            )
            if options.record:
                # As each run ends: they are slow and paid for, so none is lost to a later one.
                write(read() + [record])
                RENDERED.write_text(render(read()), encoding="utf-8")
    print(f"\n{sum(r['finished'] for r in records)}/{len(records)} finished; transcripts in {out}")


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


def money(usd):
    return "—" if usd is None else f"{usd:.2f}"


def render(records):
    lines = [
        "# The agent eval over time",
        "",
        "Written by `python3 tools/agent_eval.py render` from `history.jsonl`; do not edit it by",
        "hand. [`README.md`](README.md) says what is run and measured. Rows are compared only",
        "within one table: another model, or a compiler installed by hand, is another eval. One",
        "run of a request is one sample of something that varies a lot, so read several.",
    ]
    if not records:
        return "\n".join(lines + ["", "Nothing is recorded yet.", ""])
    groups = {}
    for r in records:
        groups.setdefault((r["mode"], r["model"]), []).append(r)
    for (mode, model), rows in sorted(groups.items()):
        source = "from the repository's URL" if mode == "url" else "with `dz` installed"
        lines += [
            "",
            f"## {model}, {source}",
            "",
            "| Date | Commit | Request | Finished | Built | Tests | Behaves | Turns (setup) | Errors met | C++ errors, crashes | `dz` commands | Cost, USD (setup) |",
            "|---|---|---|---|---|---|---|---:|---|---|---|---:|",
        ]
        for r in rows:
            done = yes(r["finished"]) + ("" if r["ended"] == "done" else f" ({r['ended']})")
            turns = str(r["turns"]) + (f" ({r['setup_turns']})" if r.get("setup_turns") else "")
            broken = ", ".join(
                f"{r[key]} {what}" for key, what in (("cpp_errors", "C++"), ("crashes", "crashes")) if r.get(key)
            )
            cost = money(r.get("cost_usd"))
            if r.get("setup_cost_usd") is not None:
                cost += f" ({money(r['setup_cost_usd'])})"
            lines.append(
                f"| {r['date']} | {r.get('commit') or r.get('dz_version') or '—'} | {r['request']} | {done} | "
                f"{yes(r['builds'])} | {yes(r['tests'])} | {yes(r['behaves'])} | {turns} | "
                f"{tally(r['errors'])} | {broken} | {tally(r['commands'])} | {cost} |"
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
    argv = sys.argv[1:] if argv is None else argv
    if argv[:1] == ["relay"]:
        return relay(argv[1], argv[argv.index("--") + 1 :])
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    sub = parser.add_subparsers(dest="command", required=True)
    run = sub.add_parser("run", help="run requests, each in a sandbox of its own")
    run.add_argument("--request", action="append", help="only this one; may be given again")
    run.add_argument("--repeat", type=int, default=1, help="each request this many times")
    run.add_argument("--dz", help="test this `dz`, installed already, instead of the URL's")
    run.add_argument("--url", default=URL, help=f"the repository the agent is given ({URL})")
    run.add_argument("--model", default="sonnet", help="the agent's model (sonnet)")
    run.add_argument("--budget", type=float, default=5.0, help="most a turn may cost, USD (5)")
    run.add_argument("--timeout", type=int, default=30, help="most a turn may take, minutes (30)")
    run.add_argument("--claude", help="the Claude Code executable, if not the one on PATH")
    run.add_argument("--out", help="where transcripts go (target/agent_eval/<time>)")
    run.add_argument("--keep", action="store_true", help="keep what each sandbox installed")
    run.add_argument("--record", action="store_true", help="add each run to the history")
    again = sub.add_parser("measure", help="the numbers in a transcript")
    again.add_argument("transcript", nargs="+")
    sub.add_parser("render", help="write HISTORY.md from history.jsonl")
    options = parser.parse_args(argv)
    if options.command == "run":
        cmd_run(options)
    elif options.command == "measure":
        for path in options.transcript:
            print(path, json.dumps(measure(Path(path).read_text(encoding="utf-8")), indent=2))
    else:
        RENDERED.write_text(render(read()), encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
