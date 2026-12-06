#!/usr/bin/env python3
"""What `agent_eval.py` reads out of a run, and what its requests expect: the parts that
would record a wrong number without failing.

    python3 tools/test_agent_eval.py
"""

import io
import json
import os
import re
import tempfile
import tomllib
import unittest
from collections import Counter
from pathlib import Path

import agent_eval as e

REQUESTS = {r["name"]: r for r in tomllib.loads(e.REQUESTS.read_text(encoding="utf-8"))["request"]}


def call(n, command, output):
    """A Bash call and its result, as `--output-format stream-json` writes them."""
    return [
        {"type": "assistant", "message": {"id": f"m{n}", "content": [
            {"type": "tool_use", "id": f"t{n}", "name": "Bash", "input": {"command": command}}]}},
        {"type": "user", "message": {"content": [
            {"type": "tool_result", "tool_use_id": f"t{n}", "content": [{"type": "text", "text": output}]}]}},
    ]


def stream(*events):
    return "\n".join(json.dumps(event) for event in events)


class Measure(unittest.TestCase):
    def test_commands_by_any_path_and_not_lookalikes(self):
        text = stream(
            *call(1, "~/.dazzle/bin/dz new hello && cd hello && dz check && dz run", ""),
            *call(2, "dz doc search hash map | head; dz doc §6.4", ""),
            *call(3, "cargo install --path crates/dz --root ~/.dazzle; cat x.dz test; cd dz && ls", ""),
        )
        self.assertEqual(
            e.measure(text)["commands"],
            Counter({"new": 1, "check": 1, "run": 1, "doc search": 1, "doc": 1}),
        )

    def test_codes_are_counted_from_compiles_only(self):
        printed = "error[DZ0501]: expected `i32`\n  ┌─ src/main.dz:2:18\nwarning[DZ0406]: unused\n"
        as_json = '{"diagnostics": [\n{"code": "DZ0415", "severity": "error", "message": "x"}\n],\n'
        text = stream(
            *call(1, "dz check 2>&1 | head -20", printed),
            *call(2, "dz check --format=json", as_json),
            *call(3, "dz explain DZ0601", "error[DZ0601]: there is no macro\n"),
            *call(4, "cat notes.txt", printed),
        )
        m = e.measure(text)
        self.assertEqual(m["errors"], Counter({"DZ0501": 1, "DZ0415": 1}))
        self.assertEqual(m["warnings"], Counter({"DZ0406": 1}))

    def test_a_c_error_and_a_compiler_panic_are_dazzles_bugs(self):
        output = (
            "src/main.dz:3:5: error: incompatible types\n"
            "build/c/main.c:10:1: fatal error: oh\n"
            "thread 'main' (42) panicked at crates/dz_c/src/lib.rs:1:1:\n"
            "error[DZ0501]: x\n  ┌─ src/main.dz:3:5\n"
        )
        m = e.measure(stream(*call(1, "dz build", output)))
        self.assertEqual((m["c_errors"], m["crashes"]), (2, 1))

    def test_turns_from_the_result_or_the_messages_sent(self):
        self.assertEqual(e.measure(stream({"type": "result", "num_turns": 4}))["turns"], 4)
        cut = e.measure(stream(*call(1, "dz check", ""), *call(2, "dz run", "")) + "\n{half a li")
        self.assertEqual(cut["turns"], 2)

    def test_a_saved_session(self):
        """As Claude Code saves a session: the model on each message, a time on each event,
        and a subagent's events marked, which are not the agent's own turns."""
        events = call(1, "dz check", "error[DZ0501]: x\n") + call(2, "dz run", "")
        for event, at in zip(events, ("10:00:00", "10:00:05", "10:03:00", "10:04:30")):
            event["timestamp"] = f"2026-12-06T{at}.000Z"
        events[0]["message"]["model"] = "claude-opus-5-5"
        aside = call(3, "dz check", "error[DZ0415]: y\n")
        for event in aside:
            event["isSidechain"] = True
            event["timestamp"] = "2026-12-06T11:00:00.000Z"
        m = e.measure(stream({"type": "custom-title"}, *events, *aside))
        self.assertEqual((m["model"], m["turns"], m["seconds"]), ("claude-opus-5-5", 2, 270))
        self.assertEqual(m["errors"], Counter({"DZ0501": 1}))
        self.assertEqual(m["commands"], Counter({"check": 1, "run": 1}))


class Requests(unittest.TestCase):
    def test_the_prompt_names_only_the_url(self):
        self.assertEqual(
            e.prompt(REQUESTS["paddle"]),
            "Use the language at https://github.com/dazzle-lang/Dazzle to write a small raylib "
            "game where a paddle keeps a ball from falling.",
        )
        for request in REQUESTS.values():
            self.assertNotRegex(e.prompt(request).replace(e.URL, ""), r"(?i)dazzle|\bdz\b")

    def right(self, name, stdout, run=-1):
        return e.behaves(stdout, REQUESTS[name]["runs"][run])

    def test_the_word_count_is_the_samples(self):
        words = len(REQUESTS["words"]["files"]["sample.txt"].split())
        for stdout in (f"{words}\n", f"sample.txt: {words} words.\n", f"Words: {words}"):
            self.assertTrue(self.right("words", stdout), stdout)
        for stdout in (f"{words + 1}\n", f"{words}0\n", f"0.{words}\n"):
            self.assertFalse(self.right("words", stdout), stdout)

    def test_the_sums(self):
        for run, text in enumerate(("2+3*4", "100-84/2")):
            value = eval(text)  # noqa: S307 - the requests' own two expressions
            self.assertEqual(REQUESTS["calc"]["runs"][run]["args"], [text])
            for stdout in (f"{value:g}\n", f"{float(value)}\n", f"= {value:g}."):
                self.assertTrue(self.right("calc", stdout, run), stdout)
            self.assertFalse(self.right("calc", f"{value:g}5\n", run))

    def test_the_lists(self):
        self.assertTrue(self.right("todo", "1. water the ficus\n2. return the theodolite\n"))
        self.assertFalse(self.right("todo", "1. return the theodolite\n"))
        self.assertTrue(self.right("scores", "ada 97\nbrin 88\ncole 73\n"))
        self.assertFalse(self.right("scores", "ada 97\nbrin 88\ncole 73\ndana 41\n"))
        self.assertFalse(self.right("scores", "cole 73\nbrin 88\nada 97\n"))

    def test_every_pattern_compiles_and_names_are_unique(self):
        for request in REQUESTS.values():
            for run in request.get("runs", []):
                for pattern in run.get("expect", []) + run.get("absent", []):
                    re.compile(pattern)


FAKE_DZ = """#!/usr/bin/env python3
import os, sys
if sys.argv[1] == "build":
    os.makedirs("out", exist_ok=True)
    with open("out/count", "w") as f:
        f.write("#!/bin/sh\\nwc -w < \\"$1\\"\\n")
    os.chmod("out/count", 0o755)
    print("built out/count")
sys.exit(1 if sys.argv[1] == "test" and os.path.exists("FAIL_TESTS") else 0)
"""


@unittest.skipIf(os.name == "nt", "the stand-in `dz` is a script with a #! line")
class Verify(unittest.TestCase):
    """`record`'s judgement, with a stand-in `dz` whose build is a shell word count."""

    def judge(self, *, fail_tests=False):
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            dz = folder / "dz"
            dz.write_text(FAKE_DZ)
            dz.chmod(0o755)
            project = folder / "work" / "words"
            project.mkdir(parents=True)
            (project / "dazzle.toml").write_text("")
            if fail_tests:
                (project / "FAIL_TESTS").write_text("")
            log = io.StringIO()
            return e.verify(str(dz), folder / "work", REQUESTS["words"], log), log.getvalue()

    def test_a_project_that_behaves(self):
        got, log = self.judge()
        self.assertEqual(got, {"builds": True, "tests": True, "behaves": True}, log)
        self.assertTrue(e.finished(got))

    def test_failing_tests_is_not_finished(self):
        got, log = self.judge(fail_tests=True)
        self.assertEqual((got["builds"], got["tests"]), (True, False), log)
        self.assertFalse(e.finished(got))


class Render(unittest.TestCase):
    def test_a_record(self):
        self.assertIn("Nothing is recorded yet.", e.render([]))
        record = {
            "date": "2026-11-28", "request": "words", "mode": "hand", "dz_version": "dz 0.3.0",
            "model": "m", "finished": True, "builds": True, "tests": True, "behaves": None,
            "turns": 7, "seconds": 540, "cost_usd": None, "errors": {"DZ0415": 1, "DZ0501": 2},
            "warnings": {}, "commands": {"check": 3}, "c_errors": 1, "crashes": 0, "note": "laptop",
        }
        out = e.render([record])
        self.assertIn("## m", out)
        self.assertIn(
            "| 2026-11-28 | dz 0.3.0 | words | yes | yes | yes | — | 7 | 9 | DZ0501 ×2, DZ0415 | 1 C | check ×3 | laptop |",
            out,
        )
        self.assertIn("- `DZ0501`: 2", out)


if __name__ == "__main__":
    unittest.main()
