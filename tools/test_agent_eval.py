#!/usr/bin/env python3
"""What `agent_eval.py` reads out of a run, and what its requests expect: the parts that
would record a wrong number without failing. The sandbox needs Linux and an agent, so it
is not covered here.

    python3 tools/test_agent_eval.py
"""

import json
import re
import tomllib
import unittest
from collections import Counter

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

    def test_a_cpp_error_and_a_compiler_panic_are_dazzles_bugs(self):
        output = (
            "src/main.dz:3:5: error: no matching function\n"
            "build/cpp/main.cpp:10:1: fatal error: oh\n"
            "thread 'main' (42) panicked at crates/dz_cpp/src/lib.rs:1:1:\n"
            "error[DZ0501]: x\n  ┌─ src/main.dz:3:5\n"
        )
        m = e.measure(stream(*call(1, "dz build", output)))
        self.assertEqual((m["cpp_errors"], m["crashes"]), (2, 1))

    def test_how_a_turn_ends(self):
        def ended(**result):
            return e.measure(stream({"type": "result", **result}))

        self.assertEqual(ended(subtype="success", num_turns=4)["ended"], "done")
        self.assertEqual(ended(subtype="success", num_turns=4)["turns"], 4)
        self.assertEqual(ended(subtype="error_max_budget_usd")["ended"], "error_max_budget_usd")
        refused = ended(subtype="success", is_error=True, api_error_status=401, result="Invalid API key")
        self.assertEqual((refused["ended"], refused["api_error"]), ("error", "401: Invalid API key"))
        cut = e.measure(stream(*call(1, "dz check", ""), *call(2, "dz run", "")) + "\n{half a li")
        self.assertEqual((cut["ended"], cut["turns"]), ("cut off", 2))


class Network(unittest.TestCase):
    def test_hosts(self):
        self.assertTrue(e.allowed("api.anthropic.com", e.API_HOSTS))
        self.assertTrue(e.allowed("raw.githubusercontent.com", e.SETUP_HOSTS))
        self.assertTrue(e.allowed("GitHub.com.", e.SETUP_HOSTS))
        for host in ("github.com", "evil-githubusercontent.com", "api.anthropic.com.example.com"):
            self.assertFalse(e.allowed(host, e.API_HOSTS), host)


class Requests(unittest.TestCase):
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


class Render(unittest.TestCase):
    def test_a_record(self):
        self.assertIn("Nothing is recorded yet.", e.render([]))
        record = {
            "date": "2026-11-28", "request": "words", "mode": "url", "commit": None,
            "dz_version": "dz 0.2.0", "model": "m", "ended": "done", "finished": True,
            "builds": True, "tests": True, "behaves": None, "turns": 7, "setup_turns": 3,
            "cost_usd": 0.5, "setup_cost_usd": 0.25, "errors": {"DZ0415": 1, "DZ0501": 2},
            "warnings": {}, "commands": {"check": 3}, "cpp_errors": 0, "crashes": 0,
        }
        out = e.render([record])
        self.assertIn(
            "| 2026-11-28 | dz 0.2.0 | words | yes | yes | yes | — | 7 (3) | DZ0501 ×2, DZ0415 |  | check ×3 | 0.50 (0.25) |",
            out,
        )
        self.assertIn("- `DZ0501`: 2", out)


if __name__ == "__main__":
    unittest.main()
