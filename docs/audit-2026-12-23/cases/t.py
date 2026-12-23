"""t.py FILE [filter] [--all] [--v]: each `//// name [ok|DZxxxx,..] ` section is a program.

`ok` cases get the ledger prelude when they define `fn t()` and no `fn main`.
Configs: asan (clang, regions off), tcc (debug, regions on), gcc -O2, cl -O2, clang -O2.
"""
import os, re, shutil, subprocess, sys, tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
# The `dz` to test: `DZ`, or this checkout's debug build.
EXE = ".exe" if os.name == "nt" else ""
DZ = Path(os.environ.get("DZ") or HERE.parents[2] / "target" / "debug" / f"dz{EXE}").resolve()
WORK = Path(os.environ.get("AUDIT_WORK") or Path(tempfile.gettempdir()) / "dz-audit-cases")
sys.stdout.reconfigure(encoding="utf-8")
ENV = dict(os.environ)
ENV["PATH"] = r"C:\Program Files\LLVM\lib\clang\21\lib\windows;" + ENV["PATH"]
ENV["DZ_CACHE_DIR"] = str(WORK / "cache")
ENV["ASAN_OPTIONS"] = "detect_leaks=0"
MANIFEST = (HERE / "dazzle.toml").read_text()
PRELUDE = (HERE / "prelude.dz").read_text()

CFG = {
    "asan": (["--cc", "clang"], {"DZ_REGIONS": "0", "DZ_CFLAGS": "-fsanitize=address,undefined -fno-sanitize-recover=undefined -g -Wall -Wextra"}),
    "tcc": ([], {"DZ_CFLAGS": "-Wall"}),
    "gcc": (["--cc", "gcc", "--release"], {"DZ_CFLAGS": "-Wall -Wextra"}),
    "cl": (["--cc", "cl", "--release"], {"DZ_CFLAGS": "/W4"}),
    "clang": (["--cc", "clang", "--release"], {"DZ_CFLAGS": "-Wall -Wextra"}),
    "track": (["--track-memory"], {"DZ_REGIONS": "0"}),
}


def run(args, env=None, timeout=120, split=False):
    e = dict(ENV)
    e.update(env or {})
    try:
        p = subprocess.run(args, env=e, stdout=subprocess.PIPE, stderr=subprocess.PIPE if split else subprocess.STDOUT, timeout=timeout)
        if split:
            return p.returncode, p.stdout.decode('utf8', 'replace').replace('\r\n', '\n'), p.stderr.decode('utf8', 'replace').replace('\r\n', '\n')
        return p.returncode, p.stdout.decode("utf8", "replace").replace("\r\n", "\n")
    except subprocess.TimeoutExpired as x:
        subprocess.run(["taskkill", "/F", "/IM", "app_none.exe"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        return (-999, "", "TIMEOUT") if split else -999, "TIMEOUT " + ((x.stdout or b"").decode("utf8", "replace")[-300:])


def project(root, src):
    shutil.rmtree(root, ignore_errors=True)
    (root / "src").mkdir(parents=True)
    (root / "dazzle.toml").write_text(MANIFEST)
    (root / "src" / "main.dz").write_bytes(src.encode("utf8"))


def case(stem, name, want, src, cfgs):
    root = WORK / stem / name
    if "fn main(" not in src:
        src = src + "\n" + PRELUDE
    project(root, src)
    code, out = run([str(DZ), "check", str(root)])
    codes = re.findall(r"^error\[?(DZ\d+)?\]?", out, re.M)
    codes = [c for c in codes if c is not None]
    res = {"check": (code, out)}
    if code == 0 and cfgs:
        for c in cfgs:
            args, env = CFG[c]
            d = root if len(cfgs) == 1 else WORK / stem / (name + "__" + c)
            if d != root:
                project(d, src)
            res[c] = run([str(DZ), "run", str(d)] + args, env)
            shutil.rmtree(d / "build", ignore_errors=True)
            if d != root:
                shutil.rmtree(d, ignore_errors=True)
    return name, want, codes, res


SEEN = set()


def main():
    a = [x for x in sys.argv[1:] if not x.startswith("-")]
    file = Path(a[0])
    filt = a[1] if len(a) > 1 else ""
    cfgs = ["asan", "tcc"]
    if "--all" in sys.argv:
        cfgs = ["asan", "tcc", "gcc", "cl", "clang"]
    for x in sys.argv:
        if x.startswith("--cfg="):
            cfgs = [c for c in x[6:].split(",") if c]
    verbose = "--v" in sys.argv
    text = file.read_text(encoding="utf8")
    parts = re.split(r"^//// *(.*)$", text, flags=re.M)
    head = parts[0]
    cases = []
    for h, body in zip(parts[1::2], parts[2::2]):
        w = h.split()
        name, want = w[0], (w[1] if len(w) > 1 else "ok")
        if filt and not re.search(filt, name):
            continue
        cases.append((name, want, head + body))
    with ThreadPoolExecutor(5) as ex:
        futs = [ex.submit(case, file.stem, n, w, s, cfgs) for n, w, s in cases]
        for f in futs:
            name, want, codes, res = f.result()
            c0, o0 = res["check"]
            got = "ok" if c0 == 0 else ",".join(sorted(set(codes))) or "??"
            if want == "BAD":
                want = got if set(got.split(",")) & {"DZ0407","DZ0413","DZ0420","DZ0421","DZ0424","DZ0425","DZ0430","DZ0436","DZ0441","DZ0415","DZ0431"} else "BAD"
            elif "," in want and got in want.split(","):
                want = got
            flag = "" if got == want else "   <<<<<< want " + want
            print(f"== {name}: {got}{flag}")
            if (got != want or verbose) and o0.strip():
                if verbose:
                    print("   | " + "\n   | ".join(o0.strip().splitlines()[:40]))
                else:
                    ls = o0.splitlines(); k = 0
                    for i, l in enumerate(ls):
                        if l.startswith("error") and "emitted" not in l and k < 3 and l not in SEEN:
                            SEEN.add(l)
                            k += 1
                            print("   | " + l[:190])
                            for m in ls[i + 1:i + 9]:
                                if re.match(r"\s*\d+ .", m):
                                    print("   |     " + re.sub(r"^\s*\d+ .\s*", "", m)[:150])
                                    break
            elif c0 == 0 and "warning" in o0:
                print("   (warn) " + " / ".join(l for l in o0.splitlines() if l.startswith("warning"))[:300])
            outs = {}
            for k, v in res.items():
                if k == "check":
                    continue
                strip = re.sub(r"^warning(\[DZ|: unused).*?(?=^\S|\Z)", "", v[1], flags=re.M | re.S)
                o = v[1]
                o = re.sub(r"^warning\[DZ.*?(?=^(?!warning|\s|$)\S)", "", o, flags=re.M | re.S)
                m = re.search(r"ERROR: AddressSanitizer: (\S+)|runtime error: (.*)", o)
                if m:
                    fr = re.findall(r"#\d+ \S+ in (\S+) \S*main\.dz:(\d+)", o)
                    o = o[: m.start()].split("=====")[0] + "ASAN " + (m.group(1) or m.group(2)) + " " + str(fr[:4])
                outs.setdefault((v[0], o), []).append(k)
            for (c, o), ks in outs.items():
                tail = o.strip().splitlines()
                n = 80 if verbose else 40
                print(f"   [{','.join(ks)}] exit {c}: " + ("" if len(tail) > 1 else "") + "\n      ".join(tail[:n]))
            if len(outs) > 1:
                print("   !!!! outputs differ")
            sys.stdout.flush()


main()
