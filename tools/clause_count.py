"""Print `file:function<TAB>clauses` for every function in a folder of `.dz` files.

    python3 tools/clause_count.py examples/roguelike/game/src > before.tsv

Run before and after a change and `diff` the two: a line that changed is a signature a body
change rippled into, which is what T-0137 wants counted on T-0138's program.

A signature runs from `fn name(` to its opening brace (constructors are not counted), and
its clauses are whatever follows the result type: `in …`, `kills …`, `sends …`.
"""
import glob
import os
import re
import sys

root = sys.argv[1]
for path in sorted(glob.glob(os.path.join(root, "*.dz"))):
    text = open(path, encoding="utf-8").read()
    for m in re.finditer(r"^[ \t]*(?:pub(?:\(module\))? )?fn (\w+)\(", text, re.M):
        end = text.index("{", m.end())
        sig = " ".join(text[m.start():end].split())
        clause = ""
        k = re.search(r"\b(kills|sends) ", sig)
        i = re.search(r"\) (?:!?-> \S+ )?(in \S+)", sig)
        parts = []
        if i:
            parts.append(i.group(1))
        if k:
            parts.append(sig[k.start():])
        clause = " ".join(parts)
        print(f"{os.path.basename(path)}:{m.group(1)}\t{clause}")
