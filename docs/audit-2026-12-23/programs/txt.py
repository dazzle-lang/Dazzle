import h, os, sys, random
random.seed(int(sys.argv[2]) if len(sys.argv) > 2 else 3)
ALPH = ["a", "a", "b", "A", "B", "z", "Z", " ", "\n", "\r", "é", "ß", "日", "😀", "\u0301", ",", "ab", "\x0b", "\x0c", "\u00a0", "\x85", "I", "İ", "@", "[", "`", "{"]
def s(n=10): return "".join(random.choice(ALPH) for _ in range(random.randrange(n + 1)))
def b(x): return x.encode("utf8")
WS = b" \t\n\r\x0b\x0c"
def d(x): return x.decode("utf8")
def tf(x): return "true" if x else "false"
def opt(o): return "none" if o is None else "<%s>" % o
def alow(x): return "".join(chr(ord(c) + 32) if "A" <= c <= "Z" else c for c in x)
def aup(x): return "".join(chr(ord(c) - 32) if "a" <= c <= "z" else c for c in x)
def case():
    op = random.choice("find ends trim split words lines repl case once len cut chr cmp edit edit".split())
    a, x, c = s(), s(2), s(3)
    if op in ("ends",) and random.random() < .5: x = random.choice([a[:random.randrange(len(a) + 1)], a[random.randrange(len(a) + 1):]])
    if op in ("find", "split", "repl", "once") and random.random() < .5 and a:
        i = random.randrange(len(a)); x = a[i:i + random.randrange(1, 3)]
    A, X = b(a), b(x)
    f = lambda v: "none" if v < 0 else str(v)
    if op == "find": w = "%s %s %s" % (f(A.find(X)), f(A.rfind(X)), tf(X in A))
    elif op == "ends": w = "%s %s %s %s" % (tf(A.startswith(X)), tf(A.endswith(X)), opt(d(A[len(X):])) if A.startswith(X) else "none", opt(d(A[:len(A) - len(X)])) if A.endswith(X) else "none")
    elif op == "trim": w = "<%s><%s><%s>" % (d(A.strip(WS)), d(A.lstrip(WS)), d(A.rstrip(WS)))
    elif op == "split": w = "".join("<%s>" % p for p in (a.split(x) if x else [a]))
    elif op == "words": w = "".join("<%s>" % d(p) for p in A.split())
    elif op == "lines":
        L = a.split("\n"); last = L.pop()
        L = [l[:-1] if l.endswith("\r") else l for l in L]
        if last: L.append(last)
        w = "".join("<%s>" % l for l in L)
    elif op == "repl": w = a.replace(x, c) if x else a
    elif op == "case":
        if random.random() < .5: x = "".join(random.choice([aup, alow])(q) for q in a)
        w = "%s %s %s" % (alow(a), aup(a), tf(alow(a) == alow(x)))
    elif op == "once": w = "<%s><%s>" % tuple(a.split(x, 1)) if x and x in a else ("<><%s>" % a if not x else "none")
    elif op == "len": w = "%d %d %d" % (len(a), len(A), 3 * len(a))
    elif op == "cut":
        i, j = random.randrange(12), random.randrange(14); x, c = str(i), str(j)
        r1 = opt(a[i:j]) if i <= j <= len(a) else "none"
        r2 = "none"
        if i <= j <= len(A):
            try: d(A[:i]); d(A[:j]); r2 = opt(d(A[i:j]))
            except UnicodeDecodeError: pass
        w = r1 + " " + r2
    elif op == "chr":
        i = random.randrange(12); x = str(i)
        w = ("%s %x" % (a[i], ord(a[i])) if i < len(a) else "none") + (" %x" % A[i] if i < len(A) else " none")
    elif op == "cmp":
        if random.random() < .2: x = a
        X = b(x); w = "%s %s %s %s" % (tf(A < X), tf(A == X), tf(A < X), tf(A == X))
    elif op == "edit":
        x = s(6) * random.choice([1, 1, 3]); ks = [random.randrange(1000) for _ in range(random.randrange(1, 12))]; c = " ".join(map(str, ks))
        st = 7; S = A; r = ""; X = b(x)
        def bound(at):
            while at < len(S) and (S[at] & 0xC0) == 0x80: at -= 1
            return at
        for k in ks:
            st = (st * 31 + k) % 2**64; m = st % 7
            if m == 0: S += X
            elif m == 1: at = bound(k % (len(S) + 1)); S = S[:at] + X + S[at:]
            elif m == 2:
                if S:
                    at = bound(k % len(S)); ch = d(S[at:])[0]; r += ch; S = S[:at] + S[at + len(b(ch)):]
            elif m == 3:
                if S: t = d(S); r += t[-1]; S = b(t[:-1])
            elif m == 4: S = S[:bound(k % (len(S) + 1))]
            elif m == 5: S += b("é")
            else: S = b("😀") + S
            r += "|" + d(S)
        w = r
    return op, a, x, c, w
esc = lambda t: t.replace("\n", "\u2028").replace("\r", "\u2029").replace("\t", "\u2400")
cases = [case() for _ in range(12000)]
inp = os.path.join(h.B, "t", "txt_in.txt")
open(inp, "w", encoding="utf8", newline="\n").write("".join("\t".join([c[0]] + [esc(q) for q in c[1:4]]) + "\n" for c in cases))
src = open(os.path.join(h.B, "src", "txt.dz"), encoding="utf8").read()
for cc in sys.argv[1].split(","):
    rel = []; c = cc; env = {}
    if cc.endswith("-rel"): c = cc[:-4]; rel = ["--release"]
    if cc.endswith("-asan"): c = cc[:-5]; env = h.ASAN
    dd = h.project("txt-" + cc, src)
    outp = os.path.join(h.B, "t", "txt_out_%s.txt" % cc)
    if os.path.exists(outp): os.remove(outp)
    rc, o = h.dz(["run", dd] + h.cc_args(c) + rel + ["--", inp, outp], env=env)
    print("==", cc, rc, o[-3000:])
    if not os.path.exists(outp): continue
    got = open(outp, "rb").read().decode("utf8").split("\n")
    bad = [(c0, g) for c0, g in zip(cases, got) if esc(c0[4]).replace("\u2400", "\t") != g]
    print(len(cases), "cases", len(bad), "differ")
    seen = {}
    for c0, g in bad:
        k = c0[0]; seen[k] = seen.get(k, 0) + 1
        if seen[k] <= 3: print("  ", c0, "\n  GOT ", repr(g))
