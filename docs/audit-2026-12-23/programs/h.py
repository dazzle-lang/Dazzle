"""usage: h.py [-c cc[,cc]] [--rel] [--check] [--test] name[.dz] ...   (sources in src/<name>.dz)"""
import os, sys, subprocess, concurrent.futures as cf
B = os.path.dirname(os.path.abspath(__file__))
DZ = os.path.join(B, "bin", "dz.exe")
TCC = os.path.join(B, "bin", "lib", "tcc", "tcc.exe")
os.environ["DZ_CACHE_DIR"] = os.path.join(B, "cache")
for k in ("DZ_CC", "DZ_CXX", "DZ_CFLAGS"):
    if k not in ("DZ_CFLAGS",):
        os.environ.pop(k, None)
ASAN = {"DZ_CFLAGS": "-fsanitize=address -g", "PATH": "C:\\Program Files\\LLVM\\lib\\clang\\21\\lib\\windows;" + os.environ["PATH"]}
MAN = '[module]\nname = "%s"\nsources = ["src/**/*.dz"]\n[dependencies]\nstd = { open = true }\n[build]\noutput = "executable"\n'

def project(name, text, extra="", where="t"):
    d = os.path.join(B, where, name)
    os.makedirs(os.path.join(d, "src"), exist_ok=True)
    m = MAN % name.replace("-", "_") + extra
    mp = os.path.join(d, "dazzle.toml")
    if not os.path.exists(mp) or open(mp, encoding="utf8").read() != m:
        open(mp, "w", encoding="utf8", newline="\n").write(m)
    open(os.path.join(d, "src", "main.dz"), "w", encoding="utf8", newline="\n").write(text)
    return d

def dz(args, timeout=170, env=None, cwd=None, inp=None):
    e = dict(os.environ)
    if env: e.update(env)
    try:
        p = subprocess.run([DZ] + args, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=timeout, env=e, cwd=cwd, input=inp)
        return p.returncode, p.stdout.decode("utf8", "replace")
    except subprocess.TimeoutExpired as t:
        return "TIMEOUT", (t.stdout or b"").decode("utf8", "replace")

def cc_args(cc):
    if cc == "default": return []
    return ["--cc", TCC if cc == "tcc" else cc]

if __name__ == "__main__":
    a = sys.argv[1:]
    ccs = ["tcc"]; mode = "run"; rel = []
    names = []
    while a:
        x = a.pop(0)
        if x == "-c": ccs = a.pop(0).split(",")
        elif x == "--rel": rel = ["--release"]
        elif x == "--track": rel = rel + ["--track-memory"]
        elif x == "--check": mode = "check"
        elif x == "--test": mode = "test"
        else: names.append(x[:-3] if x.endswith(".dz") else x)
    def one(job):
        n, cc = job
        text = open(os.path.join(B, "src", n + ".dz"), encoding="utf8").read()
        d = project(n + ("" if cc == ccs[0] else "-" + cc), text)
        if mode == "check": return n, "check", dz(["check", d])
        return n, cc, dz([mode, d] + cc_args(cc) + rel, cwd=d)
    jobs = [(n, c) for n in names for c in ccs]
    with cf.ThreadPoolExecutor(4) as ex:
        for n, cc, (rc, out) in ex.map(one, jobs):
            print("=== %s [%s] rc=%s" % (n, cc, rc)); print(out[-6000:])
