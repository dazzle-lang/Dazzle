"""Widen every `kills` clause in a folder of `.dz` files, in place, to the parameters it starts at.

    python3 tools/clause_widen.py <dir> [min_paths]

`kills self.log@lines, self.actors[*], hero.pack@items` becomes `kills self, hero`. Only
clauses of at least `min_paths` paths are rewritten (default 1). Prints each one it rewrote.

Run it on a copy, then `dz check` the copy: an error is a caller that relies on a clause
being narrower than its parameter, a reference it keeps across the call, or a function
type the function is stored in. D-0142 measured this way that no caller in the examples
does (T-0328).

A signature runs from `fn name(` to its opening brace, or to the end of the line for a
trait method with no body; its `kills` clause is on one line, as `dz fmt` writes it, and
ends at `sends`, `lends` or the brace. A function type's clause inside the parameters is
left alone.
"""
import glob
import os
import re
import sys

root = sys.argv[1]
min_paths = int(sys.argv[2]) if len(sys.argv) > 2 else 1


def after_params(text, i):
    """Index just past the `)` matching the `(` at text[i]."""
    depth = 0
    while True:
        c = text[i]
        if c == "(":
            depth += 1
        elif c == ")":
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1


for path in sorted(glob.glob(os.path.join(root, "**", "*.dz"), recursive=True)):
    text = open(path, encoding="utf-8").read()
    edits = []
    for m in re.finditer(r"^[ \t]*(?:pub(?:\(module\))? )?fn (\w+)\(", text, re.M):
        close = after_params(text, m.end() - 1)
        eol = text.find("\n", close)
        brace = text.find("{", close)
        stop = min(x for x in (brace, eol, len(text)) if x >= 0)
        k = re.search(r"\bkills\s+", text[close:stop])
        if not k:
            continue
        start = close + k.end()
        s = re.search(r"\s+(sends|lends)\s", text[start:stop])
        end = start + s.start() if s else start + len(text[start:stop].rstrip())
        paths = [p.strip() for p in text[start:end].split(",") if p.strip()]
        if len(paths) < min_paths:
            continue
        roots = []
        for p in paths:
            r = re.match(r"[\w:]+", p).group(0)
            if r not in roots:
                roots.append(r)
        new = ", ".join(roots)
        print(f"{os.path.relpath(path, root)}:{m.group(1)}\t{len(paths)} -> kills {new}")
        edits.append((start, end, new))
    for start, end, new in reversed(edits):
        text = text[:start] + new + text[end:]
    if edits:
        open(path, "w", encoding="utf-8", newline="").write(text)
