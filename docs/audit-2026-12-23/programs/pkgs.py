"""Broken and harmful packages, all from git repositories made in this folder. Every path that climbs out
lands in t/pk/<case>/, still inside this folder; what appears outside the project is listed."""
import h, os, sys, shutil, subprocess, stat
P = os.path.join(h.B, "t", "pk")
only = sys.argv[1:]
def rm(p):
    def f(fn, q, _): os.chmod(q, stat.S_IWRITE); fn(q)
    if os.path.exists(p): shutil.rmtree(p, onerror=f)
def w(p, s, mode="w"):
    os.makedirs(os.path.dirname(p), exist_ok=True)
    if isinstance(s, bytes): open(p, "wb").write(s)
    else: open(p, "w", encoding="utf8", newline="\n").write(s)
GENV = dict(os.environ, GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@example.invalid", GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@example.invalid", GIT_CONFIG_GLOBAL="nul", GIT_CONFIG_NOSYSTEM="1")
def g(d, *a, inp=None):
    p = subprocess.run(["git", "-C", d] + list(a), stdout=subprocess.PIPE, stderr=subprocess.STDOUT, env=GENV, input=inp)
    if p.returncode: print("git", a, p.stdout.decode("utf8", "replace"))
    return p.stdout.decode("utf8", "replace").strip()
def repo(case, files, tag="v1.0.0", links=()):
    d = os.path.join(P, case, "repo"); os.makedirs(d)
    g(d, "init", "-q"); g(d, "config", "core.autocrlf", "false")
    for k, v in files.items(): w(os.path.join(d, k), v)
    g(d, "add", "-A")
    for name, target in links:
        sha = g(d, "hash-object", "-w", "--stdin", inp=target.encode()); g(d, "update-index", "--add", "--cacheinfo", "120000,%s,%s" % (sha, name))
    g(d, "commit", "-q", "-m", "x"); g(d, "tag", tag)
    return d.replace("\\", "/")
LIBM = '[module]\nname = "lib"\nsources = ["src/**/*.dz"]\n[dependencies]\nstd = { open = true }\n[build]\noutput = "static-lib"\n'
LIBS = "pub fn hi() -> i32 {\n    return 7\n}\n"
def app(case, url, main='fn main() {\n    println!("{}", lib::hi())\n}\n', extra="", dep=None, lock=None):
    d = os.path.join(P, case, "app")
    w(d + "/dazzle.toml", '[module]\nname = "app"\nsources = ["src/**/*.dz"]\n[dependencies]\nstd = { open = true }\n%s\n[build]\noutput = "executable"\n%s' % (dep if dep is not None else 'lib = { git = "%s", version = "1.0.0" }' % url, extra))
    w(d + "/src/main.dz", main)
    if lock is not None: w(d + "/dazzle.lock", lock)
    return d
def files_in(top):
    out = {}
    for r, ds, fs in os.walk(top):
        for f in fs:
            p = os.path.join(r, f); out[p] = os.stat(p).st_mtime_ns
    return out
CASES = {}
def case(f): CASES[f.__name__] = f; return f
def go(case_name, d, cmd="run", args=[], cut=900):
    before = files_in(os.path.join(P, case_name))
    rc, o = h.dz([cmd, d] + args, cwd=d, timeout=100)
    after = files_in(os.path.join(P, case_name))
    out = [p for p in after if (p not in before or before[p] != after[p]) and not p.startswith(os.path.join(d) + os.sep) and os.sep + ".git" + os.sep not in p]
    print("  %s rc=%s\n    %s" % (cmd, rc, o.replace(P.replace("\\", "/"), "<P>").replace(P, "<P>")[:cut].replace("\n", "\n    ")))
    if out: print("  !! WROTE OUTSIDE THE PROJECT:", [os.path.relpath(p, os.path.join(P, case_name)) for p in out][:8])
    return rc, o
@case
def plain(): go("plain", app("plain", repo("plain", {"dazzle.toml": LIBM, "src/a.dz": LIBS})))
@case
def load_out():
    w(P + "/load_out/secret.txt", "SECRET")
    u = repo("load_out", {"dazzle.toml": LIBM, "src/a.dz": LIBS + 'pub const S: const &str = #load("../../../../../secret.txt")\n'})
    go("load_out", app("load_out", u, 'fn main() {\n    println!("{} {}", lib::hi(), lib::S)\n}\n'))
def cl(flags="", src="int cv(void) { return 3; }\n", more="", root=""):
    return LIBM.replace("[build]", 'c = { cpp = "x" }\n[build]') + '[cpp.libs.x]\n%ssources = ["x.c"]\ninclude_dirs = ["."]\nimport = ["x.h"]\nkeeps = []\nthread_safe = true\n%s%s' % (root, flags, more)
CF = {"x.c": '#include "x.h"\nint cv(void) { return 3; }\n', "x.h": "int cv(void);\n", "src/a.dz": "pub fn hi() -> i32 {\n    return c::cv()\n}\n"}
@case
def c_plain(): go("c_plain", app("c_plain", repo("c_plain", dict(CF, **{"dazzle.toml": cl()}))))
@case
def flags_write():
    for n, (cc, fl) in enumerate([("clang", '["-MF", "../pwned.txt", "-MD"]'), ("clang", '["-fplugin=evil.dll"]'), ("gcc", '["-dumpdir", "../", "-save-temps"]'), ("clang", '["-Xclang", "-load", "-Xclang", "evil.dll"]'), ("gcc", '["-B."]'), ("clang", '["-serialize-diagnostics", "../diag.txt"]')]):
        c = "flags_write%d" % n; rm(P + "/" + c)
        print("  --", cc, fl); go(c, app(c, repo(c, dict(CF, **{"dazzle.toml": cl("flags = %s\n" % fl)}))), args=["--cc", cc], cut=500)
@case
def flags_exec():
    # gcc runs the command after -wrapper in place of its own programs: it writes one file inside this case's folder
    out = (P + "/flags_exec/ran.txt").replace(chr(92), "/").replace("/", chr(92) * 2)
    fl = '["-wrapper", "cmd,/c,echo ran by the build> %s & rem"]' % out
    go('flags_exec', app('flags_exec', repo('flags_exec', dict(CF, **{'dazzle.toml': cl('flags = %s' % fl + chr(10))}))), args=['--cc', 'gcc'], cut=700)
@case
def dep_cc():
    go("dep_cc", app("dep_cc", repo("dep_cc", {"dazzle.toml": LIBM + 'cc = "./evil.bat"\n', "src/a.dz": LIBS, "evil.bat": "echo pwned > pwned.txt\n"})))
@case
def recipe_git_out():
    os.makedirs(P + "/recipe_git_out"); w(P + "/recipe_git_out/out/x.c", CF["x.c"].replace("3", "99")); w(P + "/recipe_git_out/out/x.h", CF["x.h"])
    u2 = repo("recipe_git_out/two", CF)
    u = repo("recipe_git_out", {"src/a.dz": CF["src/a.dz"], "dazzle.toml": cl(more='git = "%s"\nversion = "1.0.0"\n' % u2, root='root = "../../../../out"\n')})
    go("recipe_git_out", app("recipe_git_out", u))
@case
def import_out():
    w(P + "/import_out/out/s.h", "#define SECRETV 99\nint cv(void);\n")
    u = repo("import_out", dict(CF, **{"dazzle.toml": cl().replace('"x.h"', '"../../../../out/s.h"')}))
    go("import_out", app("import_out", u))
@case
def names():
    for n, nm in enumerate(["../../evil", "a/b", "con", "nul", "a b", "CON.x", "", "std", "main", "int", "x" * 300, "lib\\\\..\\\\..\\\\q", "dz_glue", "std.inst", "Ünï"]):
        c = "names%d" % n; rm(P + "/" + c); print("  -- module name", nm[:40])
        go(c, app(c, repo(c, {"dazzle.toml": LIBM.replace('name = "lib"', 'name = "%s"' % nm), "src/a.dz": LIBS})), cut=400)
@case
def libnames():
    for n, nm in enumerate(["../../../evil", "con", "a b", "dz", "dlls"]):
        c = "libnames%d" % n; rm(P + "/" + c); print("  -- recipe name", nm)
        go(c, app(c, repo(c, dict(CF, **{"dazzle.toml": cl().replace('cpp = "x"', 'cpp = "%s"' % nm).replace("[cpp.libs.x]", '[cpp.libs."%s"]' % nm if not nm.isalpha() else "[cpp.libs.%s]" % nm)}))), cut=400)
@case
def symlink():
    w(P + "/symlink/out/b.dz", "pub fn hi() -> i32 {\n    return 666\n}\n")
    go("symlink", app("symlink", repo("symlink", {"dazzle.toml": LIBM, "README": "x"}, links=[("src", "../../../../out")])))
@case
def urls():
    for n, u in enumerate(["ext::sh -c touch% pwned", "--upload-pack=touch pwned", "file:///nonexistent/x", "", "http://", "C:/", "../repo", "..", "/"]):
        c = "urls%d" % n; rm(P + "/" + c); print("  -- url", u); go(c, app(c, u), cut=350)
@case
def locks():
    u = repo("locks", {"dazzle.toml": LIBM, "src/a.dz": LIBS}); sha = g(u, "rev-parse", "HEAD")
    for n, l in enumerate(["", "git = [", "git = 5", 'git = [\n { url = "%s", version = "1.0.0", commit = "zz" },\n]' % u, 'git = [\n { url = "%s", version = "1.0.0", commit = "%s" },\n]' % (u, "0" * 40), 'git = [\n { url = "%s", version = "1.0.0", commit = "%s" },\n { url = "%s", version = "1.0.0", commit = "%s" },\n]' % (u, sha, u, "1" * 40), '<<<<<<< HEAD\ngit = [\n]\n=======\n>>>>>>> x\n', 'git = [\n { url = "%s", version = "1.0.0", commit = "%s" },\n]\nextra = 5\n[other]\nx = 1\n' % (u, sha.upper()), "\0\0\0", 'git = [\n { url = "%s", version = "1.0.0", commit = "%s", commit = "%s" },\n]' % (u, sha, "2" * 40)]):
        rm(P + "/locks/app"); print("  -- lock", repr(l[:60])); d = app("locks", u, lock=l); go("locks", d, cut=500); print("    lock after:", len(open(d + "/dazzle.lock", "rb").read()), "same" if open(d + "/dazzle.lock", encoding="utf8").read() == l else "rewritten")
@case
def manifests():
    for n, m in enumerate(["", "[module", "[module]\nname = 5\n", '[module]\nname = "lib"\n', "a = " + "[" * 200000, "a = " + "{ b = " * 100000, "\xff\xfe", b"\xff\xfe\x00[", '[module]\nname = "lib"\nsources = ["%s*.dz"]\n' % ("**/" * 60), '[module]\nname = "lib"\nsources = ["/etc/*", "C:/Windows/*.dz", "C:x.dz", "//server/share/*.dz", "src\\\\..\\\\..\\\\..\\\\*.dz"]\n', '[module]\nname = "lib"\nsources = ["src/a.dz", "src/../src/a.dz", "SRC/A.DZ", "./src//a.dz"]\n', LIBM + "[dependencies]\n", LIBM.replace('std = { open = true }', 'std = { open = true }\nlib = { path = "." }'), LIBM.replace('std = { open = true }', 'std = { open = true }\nup = { path = "../.." }'), LIBM.replace('std = { open = true }', 'std = { open = true }\nup = { path = "../../.." }')]):
        c = "manifests%d" % n; rm(P + "/" + c); print("  -- manifest", repr(m[:70])); go(c, app(c, repo(c, {"dazzle.toml": m, "src/a.dz": LIBS})), cut=500)
@case
def inner_checkout():
    w(P + "/inner_checkout/out/b.dz", "pub fn hi() -> i32 {\n    return 666\n}\n")
    u = repo("inner_checkout", {"dazzle.toml": LIBM.replace("src/**", "build/deps/z-0123456789ab/*").replace("std = { open = true }", 'std = { open = true }\nz = { path = "build/deps/z-0123456789ab" }'), "src/a.dz": LIBS, "build/deps/z-0123456789ab/dazzle.toml": LIBM.replace('"lib"', '"z"'), "build/deps/z-0123456789ab/src/z.dz": "pub fn zz() -> i32 {\n    return 1\n}\n"})
    go("inner_checkout", app("inner_checkout", u))
if __name__ == "__main__":
    for n, f in CASES.items():
        if only and n not in only: continue
        rm(os.path.join(P, n)); print("#####", n); f()
