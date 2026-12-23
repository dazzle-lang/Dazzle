"""SessionStart hook: bring the checkout up to date before anything in it is read (CLAUDE.md).

On a branch that follows one, `git pull --ff-only`. A cloud session's branch follows none, and there
the pull failed in every session, which CLAUDE.md says to stop for (T-0855): such a branch is
compared with `origin/master`, moved on to it when it only lacks what is there, and its state said.

It never fails the session, but says FAILED where the user has to be told.
"""
import os
import subprocess
import sys

TELL = "tell the user before reading or changing anything (CLAUDE.md)."


def git(root, *args):
    """The command's success, and what it said."""
    try:
        out = subprocess.run(["git", "-C", root, *args], capture_output=True, text=True,
                             encoding="utf-8", errors="replace", timeout=50, check=False)
    except (OSError, subprocess.SubprocessError) as e:
        return False, str(e)
    return out.returncode == 0, (out.stdout + out.stderr).strip()


def main():
    root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    follows, _ = git(root, "rev-parse", "--abbrev-ref", "@{upstream}")
    if follows:
        ok, said = git(root, "pull", "--ff-only")
        print(said)
        if not ok:
            print(f"git pull --ff-only FAILED: {TELL}")
        return 0

    ok, said = git(root, "fetch", "origin", "master")
    if not ok:
        print(f"{said}\ngit fetch FAILED: {TELL}")
        return 0
    ok, counts = git(root, "rev-list", "--left-right", "--count", "HEAD...FETCH_HEAD")
    if not ok:
        print(f"{counts}\nComparing with origin/master FAILED: {TELL}")
        return 0
    own, new = (int(n) for n in counts.split())
    if new == 0:
        held = f", with {own} commits of its own" if own else ""
        print(f"This branch follows none; it is up to date with origin/master{held}.")
    elif own == 0:
        ok, said = git(root, "merge", "--ff-only", "FETCH_HEAD")
        print(said)
        if ok:
            print(f"This branch follows none; it was {new} commits behind origin/master and is up to date.")
        else:
            print(f"Moving on to origin/master FAILED: {TELL}")
    else:
        print(f"This branch and origin/master have DIVERGED: {own} commits here and {new} there; {TELL}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
