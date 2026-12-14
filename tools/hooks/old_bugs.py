"""SessionStart hook: name every open bug filed more than three days ago, so it is fixed first.

Most bugs are fixed the day they are found. The ones found while doing something else are
filed to keep that work going, and on 2026-12-14 seven of them had sat four to nine days,
0.4.1 released over them, because "what is next" is answered from the release's plan and
five of the seven were in no plan (the user's call: bugs this old come before the plan,
CLAUDE.md). A bug's age is when its task file was first committed; one not yet committed is
new. A task is a bug by its header, `kind: bug`.

It never fails the session: outside a checkout, or without git, it says nothing.
"""
import datetime
import os
import re
import subprocess
import sys

DAYS = 3


def main():
    root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    tasks = os.path.join(root, "docs", "tasks")
    try:
        log = subprocess.run(
            ["git", "-C", root, "log", "--diff-filter=A", "--format=@%as", "--name-only",
             "--", "docs/tasks/"],
            capture_output=True, text=True, timeout=20, check=True,
        ).stdout
    except (OSError, subprocess.SubprocessError):
        return 0
    added = {}
    date = None
    # Newest first, so the last date seen for a file is when it was first added.
    for line in log.splitlines():
        if line.startswith("@"):
            date = line[1:]
        elif line.strip():
            added[os.path.basename(line.strip())] = date
    today = datetime.date.today()
    old = []
    for name in sorted(os.listdir(tasks)):
        if not re.match(r"T-\d+.*\.md$", name):
            continue
        with open(os.path.join(tasks, name), encoding="utf-8") as f:
            text = f.read()
        parts = text.split("---")
        if len(parts) < 3:
            continue
        head = dict(re.findall(r"^(\w+): *(.*?) *$", parts[1], re.M))
        if head.get("status") != "open" or head.get("kind") != "bug" or name not in added:
            continue
        age = (today - datetime.date.fromisoformat(added[name])).days
        if age > DAYS:
            old.append((age, head.get("id", name), head.get("title", "").strip('"')))
    if old:
        old.sort(reverse=True)
        print(f"Open bugs filed more than {DAYS} days ago: fix these before the plan (CLAUDE.md).")
        for age, tid, title in old:
            print(f"  {tid} ({age} days): {title}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
