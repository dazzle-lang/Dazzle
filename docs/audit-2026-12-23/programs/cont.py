import h, os, sys, random, heapq
random.seed(int(sys.argv[2]) if len(sys.argv) > 2 else 3)
def s():
    k = random.random()
    if k < .5: return random.choice("abcdefg") * random.randrange(0, 4)
    return "".join(random.choice("abcxyz") for _ in range(random.choice([14, 15, 16, 17, 23, 24, 40])))
OPS = "l.push l.push l.push l.push l.pop l.ins l.ins l.rem l.srem l.range l.retain l.append l.rev l.fit l.trunc l.resize l.sort l.sortby l.swap l.ext l.ext l.idx l.fill r.push r.push r.push r.retain r.ins r.set m.add m.add m.add m.add m.add m.set m.set m.rem m.rem m.rems m.retain m.clear m.res s.set s.set s.set s.rem s.rem h.add h.add h.rem h.has d.pb d.pb d.pb d.pf d.pf d.pf d.ob d.of d.of d.res d.clone d.set b.add b.add b.add b.rem b.add2 b.or b.and b.not t.add t.add t.add t.rem t.rem t.retain t.clear q.push q.push q.pop n.push n.push n.pop".split()
RARE = {"l.trunc", "l.resize", "l.range", "l.retain", "r.retain", "m.clear", "m.retain", "t.clear", "t.retain", "b.and", "b.not"}
xs = []; recs = []; m = {}; same = {}; hs = set(); d = []; bs = set(); bs2 = set(); vals = {}; nk = 0; bh = []; mn = []
tf = lambda x: "true" if x else "false"
sh = lambda v: "none" if v is None else "<%s>" % v
lines = []; want = []
keyset = [s() for _ in range(60)]
for _ in range(9000):
    op = random.choice(OPS)
    if op in RARE and random.random() < .8: continue
    t = s(); i = random.randrange(1000); j = random.randrange(1000); r = ""
    if op[0] == "m": t = random.choice(keyset)
    if op == "l.idx" and xs: t = random.choice(xs)
    if op == "l.push": xs.append(t)
    elif op == "l.pop": r = sh(xs.pop() if xs else None)
    elif op == "l.ins": xs.insert(i % (len(xs) + 1), t)
    elif op == "l.rem":
        if xs: r = xs.pop(i % len(xs))
    elif op == "l.srem":
        if xs:
            k = i % len(xs); r = xs[k]; e = xs.pop()
            if k < len(xs): xs[k] = e
    elif op == "l.range": a = i % (len(xs) + 1); b = a + j % (len(xs) - a + 1); del xs[a:b]
    elif op == "l.retain": xs = [x for x in xs if len(x) % 2 == 0]
    elif op == "l.append": xs = [t] + xs
    elif op == "l.rev": xs.reverse()
    elif op == "l.trunc": xs = xs[:i % 40]
    elif op == "l.resize": n = i % 40; xs = xs[:n] + [""] * (n - len(xs))
    elif op == "l.sort": xs.sort()
    elif op == "l.sortby": xs.sort(reverse=True)
    elif op == "l.swap":
        if xs: a, b = i % len(xs), j % len(xs); xs[a], xs[b] = xs[b], xs[a]
    elif op == "l.ext":
        a = i % (len(xs) + 1); b = a + j % 6
        if b <= len(xs): p = xs[a:b]; k = j % (len(xs) + 1); xs[k:k] = p
    elif op == "l.idx": r = str(xs.index(t)) if t in xs else "none"
    elif op == "l.fill":
        if len(xs) < 6: xs = [t] * len(xs)
    elif op == "r.push": recs.append([t, i % 256])
    elif op == "r.retain": recs = [x for x in recs if x[1] % 3]
    elif op == "r.ins": recs.insert(i % (len(recs) + 1), [t, j % 256])
    elif op == "r.set":
        if recs: q = recs[i % len(recs)]; q[0] = t; q[1] = (q[1] + 1) % 256
    elif op == "m.add": m.setdefault(t, []).append(i)
    elif op == "m.set":
        if t in m: r = str(len(m[t]))
        m[t] = [j]
    elif op == "m.rem": r = "".join("%d " % e for e in m.pop(t)) if t in m else "none"
    elif op == "m.rems": r = str(len(m.pop(t))) if t in m else ""
    elif op == "m.retain": m = {k: [v[0] + 1] + v[1:] for k, v in m.items() if len(k) % 3}
    elif op == "m.clear": m = {}
    elif op == "s.set": same[i % 40] = t
    elif op == "s.rem": r = same.pop(i % 40, "")
    elif op == "h.add": r = tf(i not in hs); hs.add(i)
    elif op == "h.rem": r = tf(i in hs); hs.discard(i)
    elif op == "h.has": r = tf(i in hs)
    elif op == "d.pb": d.append(t)
    elif op == "d.pf": d.insert(0, t)
    elif op == "d.ob": r = sh(d.pop() if d else None)
    elif op == "d.of": r = sh(d.pop(0) if d else None)
    elif op == "d.set":
        if d: d[i % len(d)] = t
    elif op == "b.add": r = tf(i % 700 not in bs); bs.add(i % 700)
    elif op == "b.rem": r = tf(i % 700 in bs); bs.discard(i % 700)
    elif op == "b.add2": r = tf(j % 900 not in bs2); bs2.add(j % 900)
    elif op == "b.or": bs |= bs2
    elif op == "b.and": bs &= bs2
    elif op == "b.not": bs -= bs2
    elif op == "t.add": vals[nk] = t; nk += 1
    elif op == "t.rem":
        if nk: r = sh(vals.pop(i % nk, None))
    elif op == "t.retain": vals = {k: v for k, v in vals.items() if len(v) % 3}
    elif op == "t.clear": vals = {}
    elif op == "q.push": bh.append(i)
    elif op == "q.pop":
        if bh: r = str(max(bh)); bh.remove(max(bh))
        else: r = "-1"
    elif op == "n.push": mn.append(t)
    elif op == "n.pop":
        if mn: r = min(mn); mn.remove(r)
    k = op[0]
    if k == "l": r += " %d:" % len(xs) + "".join(x + ";" for x in xs)
    elif k == "r": r += "".join("%s%d;" % (a, b) for a, b in recs)
    elif k == "m": r += " %d:%s %s" % (len(m), ";".join(sorted(" ".join([k2] + [str(e) for e in v]) for k2, v in m.items())), tf(t in m))
    elif k == "s": r += "".join("%d%s;" % (q, same[q]) for q in range(40) if q in same)
    elif k == "h": r += " %d" % len(hs)
    elif k == "d": r += " %d:" % len(d) + "".join(x + ";" for x in d) + "".join(d) + (d[0] + d[-1] if d else "")
    elif k == "b": r += " %d:" % len(bs) + "".join("%d " % x for x in sorted(bs)) + tf(bs == bs2)
    elif k == "t": r += " %d:" % len(vals) + "".join(vals.get(q, "") + ";" for q in range(nk)) + str(len(vals))
    elif k == "q": r += " %d %d" % (len(bh), max(bh) if bh else -1)
    lines.append("%s,%s,%d,%d" % (op, t, i, j)); want.append(r)
inp = os.path.join(h.B, "t", "cont_in.txt")
open(inp, "w", encoding="utf8", newline="\n").write("\n".join(lines) + "\n")
src = open(os.path.join(h.B, "src", "cont.dz"), encoding="utf8").read()
for cc in sys.argv[1].split(","):
    rel = []; c = cc; env = {}
    if cc.endswith("-rel"): c = cc[:-4]; rel = ["--release"]
    if cc.endswith("-asan"): c = cc[:-5]; env = h.ASAN
    if cc.endswith("-track"): c = cc[:-6]; rel = ["--track-memory"]
    dd = h.project("cont-" + cc, src)
    outp = os.path.join(h.B, "t", "cont_out_%s.txt" % cc)
    if os.path.exists(outp): os.remove(outp)
    rc, o = h.dz(["run", dd] + h.cc_args(c) + rel + ["--", inp, outp], env=env)
    print("==", cc, rc, o[-3000:])
    if not os.path.exists(outp): continue
    got = open(outp, "rb").read().decode("utf8").split("\n")
    bad = [(n, l, w, g) for n, (l, w, g) in enumerate(zip(lines, want, got)) if w != g]
    print(len(lines), "ops", len(bad), "differ")
    seen = {}
    for n, l, w, g in bad:
        k = l[0]; seen[k] = seen.get(k, 0) + 1
        if seen[k] <= 1: print("  ", n, l, "\n  WANT", w[:600], "\n  GOT ", g[:600])
