#!/usr/bin/env python3
"""How long a reload under `dz dev` takes, from the source file saved to the new code running (T-1596).

    python tools/bench_reload.py                            # 1, 10 and 50 modules, bundled TCC
    python tools/bench_reload.py --sizes 50 --reloads 20 --backend cranelift
    python tools/bench_reload.py --dz old/dz --dz new/dz    # in turn, so a busy moment is both's

The project is `bench_scale.py`'s, about 500 lines a module, whose `on start` is made an `on start` and an
`on tick`. Each reload is after one number changed in the middle module, and is checked: the program says it.
Two times are given for each, the middle one of all: what `dz dev` says a swap took, and the whole of `dz dev
reload`, a process of its own.
"""
import argparse, os, queue, re, shutil, statistics, subprocess, sys, threading, time
from pathlib import Path

import bench_scale

ROOT = Path(__file__).resolve().parent.parent


def project(n, root):
    """`bench_scale.py`'s project of `n` modules, as a program that ticks."""
    shutil.rmtree(root, ignore_errors=True)
    bench_scale.write_dazzle(n, root)
    main = root / "src" / "main.dz"
    text = main.read_text(encoding="utf-8")
    text = text.replace("on start() {", "struct App {\n    pub last: i64 = -1\n}\n\nfn all() -> i64 {")
    text = re.sub(r'    println!\("checksum \{\}", total\)\n\}', "    return total\n}", text)
    text += ("\non start() -> App {\n    return App{}\n}\n\non tick(app: &mut App) -> Flow {\n"
             "    let now = all()\n    if now != app.last {\n        println!(\"now {}\", now)\n        app.last = now\n"
             "    }\n    Time::sleep(Duration::from_millis(5))\n    return .Continue\n}\n")
    main.write_bytes(text.encode("utf-8"))


class Dev:
    def __init__(self, dz, root, flags):
        self.dz, self.root = dz, root
        self.p = subprocess.Popen([dz, "dev", str(root), *flags], stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                  stdin=subprocess.DEVNULL, text=True, encoding="utf-8", errors="replace")
        self.said = queue.Queue()
        self.all = []
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        for line in self.p.stdout:
            self.all.append(line.rstrip())
            if line.startswith("now "):
                self.said.put((time.perf_counter(), line.strip()))
            if line.startswith("the program was not started"):
                break
        self.said.put(None)

    def next(self, seconds=120):
        try:
            said = self.said.get(timeout=seconds)
        except queue.Empty:
            said = None
        if said is None:
            self.p.kill()
            sys.exit("the program said nothing new:\n" + "\n".join(self.all[-30:]))
        return said

    def ask(self, what):
        out = subprocess.run([self.dz, "dev", what, str(self.root)], stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                             text=True, encoding="utf-8", errors="replace")
        return out.stdout


def edited(root, n, number):
    file = root / ("m%03d" % (n // 2)) / "src" / ("m%03d.dz" % (n // 2))
    text = file.read_text(encoding="utf-8")
    new, count = re.subn(r"weight = \(id \* (\d+) \+ \d+\) % 1009", r"weight = (id * \1 + %d) %% 1009" % number, text, count=1)
    assert count == 1, "no `weight` in %s" % file
    file.write_bytes(new.encode("utf-8"))


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--dz", action="append", help="the compiler; more than one are timed in turn")
    p.add_argument("--sizes", default="1,10,50")
    p.add_argument("--reloads", type=int, default=12)
    p.add_argument("--backend")
    p.add_argument("--cc")
    p.add_argument("--work", type=Path, default=ROOT / "target" / "reload")
    p.add_argument("--timings", action="store_true", help="what the last build of each spent its time on")
    a = p.parse_args()
    dzs = a.dz or [str(ROOT / "target" / "release" / bench_scale.exe("dz"))]
    flags = (["--backend", a.backend] if a.backend else []) + (["--cc", a.cc] if a.cc else []) \
        + (["--timings"] if a.timings else [])
    for n in map(int, a.sizes.split(",")):
        devs = []
        for i, dz in enumerate(dzs):
            root = a.work / ("%d_%d" % (n, i))
            project(n, root)
            dev = Dev(os.path.abspath(dz), root, flags)
            dev.next()
            devs.append((dz, root, dev, [], [], []))
        for k in range(a.reloads):
            for dz, root, dev, swaps, asks, shown in devs:
                t = time.perf_counter()
                edited(root, n, 100 + k)
                said = dev.ask("reload")
                whole = time.perf_counter() - t
                took = re.search(r"swapped in ([\d.]+) s", said)
                if not took:
                    sys.exit("not swapped: " + said)
                at, _ = dev.next()
                swaps.append(float(took.group(1)))
                asks.append(whole)
                shown.append(at - t)
        for dz, root, dev, swaps, asks, shown in devs:
            # The first reload has what a process does once.
            ms = lambda v: "%4d ms (first %d)" % (1000 * statistics.median(v[1:] or v), 1000 * v[0])
            print("%3d modules  swapped %s  asked to answered %s  saved to running %s  %s"
                  % (n, ms(swaps), ms(asks), ms(shown), dz), flush=True)
            dev.ask("stop")
            dev.p.wait(20)
            if a.timings:
                last = max(i for i, l in enumerate(dev.all) if l.startswith("timings:"))
                print("\n".join(l for l in dev.all[last:] if not l.startswith("now ")))


if __name__ == "__main__":
    main()
