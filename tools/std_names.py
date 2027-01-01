"""The names std has, as the list a module for an older Dazzle is read by (T-0938).

    python tools/std_names.py DZ crates/dz_project/src/std > crates/dz_project/src/std_names/0.7.txt

DZ is the release's own dz, and the folder is std as it was then. A line is a declaration, `List`; a member of one, `List.push`, a
trait's method among them; or a trait a slice or a tuple has, `&[].Search`.
"""

import json
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

WRITTEN = re.compile(r"^impl(?:<.*?>)? (\w+)(?:<.*>)? for (&\[\]|&mut \[\]|\()", re.M)
HOLDERS = {"&[]": "&[]", "&mut []": "&mut[]", "(": "()"}


def api(dz, name):
    with tempfile.TemporaryDirectory() as empty:
        out = subprocess.run([dz, "api", name, "--format=json"], cwd=empty, stdout=subprocess.PIPE, check=True)
    return json.loads(out.stdout.decode("utf-8"))


def main():
    dz = str(Path(sys.argv[1]).resolve())
    names = set()
    top = [d["path"] for d in api(dz, "std")]
    with ThreadPoolExecutor(8) as pool:
        for found in pool.map(lambda p: api(dz, p), top):
            for d in found:
                names.add(d["path"])
                names.update(m["path"] for m in d.get("members", []))
    lines = {n[len("std::"):].replace("::", ".") for n in names}
    if len(sys.argv) > 2:
        for f in Path(sys.argv[2]).rglob("*.dz"):
            for name, holder in WRITTEN.findall(f.read_text(encoding="utf-8")):
                lines.add("%s.%s" % (HOLDERS[holder], name))
    sys.stdout.reconfigure(encoding="utf-8", newline="\n")
    print("\n".join(sorted(lines)))


main()
