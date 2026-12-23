import h, os, sys, random, struct, subprocess, math
from decimal import Decimal, getcontext
from fractions import Fraction
getcontext().prec = 1200
random.seed(int(sys.argv[2]) if len(sys.argv) > 2 else 5)
ccs = sys.argv[1].split(",")
N = 6000
def fix(v): return struct.unpack("<d", struct.pack("<Q", v))[0]
def f32(v): return struct.unpack("<f", struct.pack("<I", v))[0]
def nearest32(fr, neg):
    # nearest f32 of a non-negative Fraction, ties to even; None for overflow
    if fr == 0: return 0x80000000 if neg else 0
    lo, hi = 0, 0x7f800000
    def val(b): return Fraction(2) ** 128 if b == 0x7f800000 else Fraction(f32(b))
    while hi - lo > 1:
        m = (lo + hi) // 2
        if val(m) <= fr: lo = m
        else: hi = m
    a, b = fr - val(lo), val(hi) - fr
    r = lo if a < b else hi if b < a else (lo if lo % 2 == 0 else hi)
    if fr >= Fraction(2) ** 128: r = 0x7f800000
    if r == 0x7f800000: return None
    return r | (0x80000000 if neg else 0)
def shortest(v, single):
    if v != v: return "NaN"
    if math.isinf(v): return "inf" if v > 0 else "-inf"
    if single:
        for p in range(1, 12):
            s = "%.*e" % (p - 1, v)
            if struct.pack("<f", float(s)) == struct.pack("<f", v): break
        # the closest among p digit ones: %.e gives it
    else: s = repr(v)
    d = Decimal(s)
    t = format(d, "f")
    if "." in t: t = t.rstrip("0").rstrip(".")
    if math.copysign(1, v) < 0 and not t.startswith("-"): t = "-" + t
    return t
def fixed(v, n):
    if v != v: return "NaN"
    if math.isinf(v): return "inf" if v > 0 else "-inf"
    return "%.*f" % (n, v)
def padn(s, w, zero):
    if len(s) >= w: return s
    if zero and s.lstrip("-") not in ("inf", "NaN"):
        sg = "-" if s.startswith("-") else ""
        return sg + "0" * (w - len(s)) + s[len(sg):]
    return " " * (w - len(s)) + s
cases = []
def add(line, want): cases.append((line, want))
def numtext():
    k = random.randrange(8)
    s = random.choice(["", "", "-", "+"])
    if k == 0: return s + str(random.getrandbits(random.randrange(1, 80)))
    if k == 1: return s + "%d.%d" % (random.getrandbits(random.randrange(1, 60)), random.getrandbits(random.randrange(1, 60)))
    if k == 2: return s + "%d.%de%d" % (random.randrange(10), random.getrandbits(60), random.randrange(-330, 312))
    if k == 3: return s + "." + "0" * random.randrange(0, 20) + str(random.getrandbits(90))
    if k == 4:  # exact halfway of doubles
        b = random.getrandbits(63) % 0x7fe0000000000000
        a = Fraction(fix(b)); c = Fraction(fix(b + 1)); m = (a + c) / 2
        if random.random() < .5: m += Fraction(random.choice([-1, 1]), 10 ** 900)
        e = 1100
        t = str((m * 10 ** e).numerator // (m * 10 ** e).denominator)
        t = t.rjust(e + 1, "0")
        return s + (t[:-e] + "." + t[-e:]).rstrip("0").rstrip(".") if random.random() < .5 else s + t.rstrip("0") + "e-%d" % (e - (len(t) - len(t.rstrip("0"))))
    if k == 5:  # halfway of floats
        b = random.getrandbits(31) % 0x7f7fffff
        a = Fraction(f32(b)); c = Fraction(f32(b + 1)); m = (a + c) / 2
        if random.random() < .5: m += Fraction(random.choice([-1, 1]), 10 ** random.choice([60, 90, 200, 300]))
        e = 320
        t = str((m * 10 ** e).numerator // (m * 10 ** e).denominator).rjust(e + 1, "0")
        return s + (t[:-e] + "." + t[-e:]).rstrip("0").rstrip(".")
    if k == 6: return s + repr(fix(random.getrandbits(64) & 0x7fefffffffffffff))
    return random.choice(["", "+", "-", ".", "e5", "1e", "1e+", "1.e5", ".5e-3", "0x10", "inf", "nan", " 1", "1 ", "1_0", "1..2", "--1", "00012", "0e999999999999", "1e-999999999", "0.0000000000e400", "1" + "0" * 400 + "e-400", "0." + "0" * 400 + "1e401", "4.9e-324", "2.4703282292062327e-324", "2.4703282292062328e-324", "1.7976931348623157e308", "1.7976931348623158e308", "1.7976931348623159e308", "3.4028235677973366e38", "3.4028235677973365e38","3.4028234e38","1.401298464324817e-45","7.006492321624085e-46", "7.006492321624086e-46", "9007199254740993", "9007199254740992.5", "1e23", "8.5e22"])
import re
NUM = re.compile(r"^[+-]?(\d+\.?\d*|\.\d+)([eE][+-]?\d+)?$")
for _ in range(N):
    t = numtext()
    if t == "": continue
    if NUM.match(t):
        v = float(t)
        w = "none" if math.isinf(v) else "%x" % struct.unpack("<Q", struct.pack("<d", v))[0]
        mm = re.match(r"^([+-]?)([\d.]+)(?:[eE]([+-]?\d+))?$", t)
        e = int(mm.group(3) or 0)
        if abs(e) > 5000:
            mant = Fraction(mm.group(2))
            if mant == 0: r = nearest32(Fraction(0), mm.group(1) == "-")
            else: r = None if e > 0 else nearest32(Fraction(0), mm.group(1) == "-")
        else:
            r = nearest32(Fraction(mm.group(2)) * Fraction(10) ** e, mm.group(1) == "-")
        w32 = "none" if r is None else "%x" % r
    else: w = w32 = "none"
    add("p64 " + t, w); add("p32 " + t, w32)
for _ in range(1500):
    n = random.choice([random.getrandbits(random.randrange(1, 70)), 2**63, 2**63-1, 2**64, 2**64-1, 2**63+1])
    t = random.choice(["", "-", "+"]) + "0" * random.choice([0, 0, 0, 5, 30]) + str(n) + random.choice(["", "", "", "", " ", "a", ".", "\u0663"])
    ok = re.match(r"^[+-]?[0-9]+$", t); v = int(t) if ok else None
    add("pi " + t, str(v) if ok and -2**63 <= v < 2**63 else "none")
    ok = re.match(r"^[0-9]+$", t); v = int(t) if ok else None
    add("pu " + t, str(v) if ok and v < 2**64 else "none")
for i in range(4000):
    b = random.getrandbits(64) if i % 3 else struct.unpack("<Q", struct.pack("<d", random.choice([random.randrange(-10**6, 10**6) / random.choice([1, 2, 4, 8, 10, 100, 1000]), random.random(), random.getrandbits(60) * 1.0, 2.0 ** random.randrange(-1074, 1023)])))[0]
    if i < 12: b = [0, 1 << 63, 1, 0x7ff0000000000000, 0xfff0000000000000, 0x7ff8000000000000, 0xfff8000000000001, 0x7fefffffffffffff, 0x000fffffffffffff, 0x0010000000000000, 0xffefffffffffffff, 0x4340000000000000][i]
    v = fix(b); s = shortest(v, False)
    add("f64 %d" % b, "|".join([s, fixed(v, 0), fixed(v, 1), fixed(v, 3), fixed(v, 17), padn(fixed(v, 5), 30, False), padn(fixed(v, 5), 30, True), padn(s, 12, False), padn(s, 12, True)]))
    b = random.getrandbits(32) if i % 3 else struct.unpack("<I", struct.pack("<f", random.choice([random.randrange(-10**6, 10**6) / random.choice([1, 2, 4, 8, 10, 100, 1000]), random.random(), 2.0 ** random.randrange(-149, 127)])))[0]
    v = f32(b)
    add("f32 %d" % b, "|".join([shortest(v, True), fixed(v, 0), fixed(v, 1), fixed(v, 3), fixed(v, 9)]))
def sg(v, n): v &= (1 << n) - 1; return v - (1 << n) if v >> (n - 1) else v
for i in range(1500):
    v = random.choice([1, -1]) * random.getrandbits(random.randrange(1, 64)) if i > 8 else [0, -1, 2**63-1, -2**63, 255, -128, 65535, 2**31, -2**31][i]
    u = lambda n: v & ((1 << n) - 1)
    add("i %d" % v, "|".join([str(v), "%x" % u(64), "%X" % u(64), padn(str(v), 5, 0), padn(str(v), 5, 1), padn("%x" % u(64), 20, 0), padn("%X" % u(64), 20, 1), str(sg(v, 32)), "%x" % u(32), str(sg(v, 16)), "%x" % u(16), str(sg(v, 8)), "%x" % u(8), str(u(8)), "%x" % u(16), str(u(32))]))
inp = os.path.join(h.B, "t", "num_in.txt")
open(inp, "w", encoding="utf8", newline="\n").write("\n".join(c[0] for c in cases) + "\n")
src = open(os.path.join(h.B, "src", "num.dz"), encoding="utf8").read()
for cc in ccs:
    rel = []
    c = cc
    if cc.endswith("-rel"): c = cc[:-4]; rel = ["--release"]
    d = h.project("num-" + cc, src)
    outp = os.path.join(h.B, "t", "num_out_%s.txt" % cc)
    if os.path.exists(outp): os.remove(outp)
    rc, o = h.dz(["run", d] + h.cc_args(c) + rel + ["--", inp, outp])
    print("==", cc, rc, o[-1500:])
    if not os.path.exists(outp): continue
    got = open(outp, encoding="utf8").read().split("\n")
    bad = [(c0, w, g) for (c0, w), g in zip(cases, got) if w != g]
    print(len(cases), "cases", len(bad), "differ")
    seen = {}
    for c0, w, g in bad:
        k = c0.split()[0]; seen[k] = seen.get(k, 0) + 1
        if seen[k] <= 4: print("  IN  ", c0[:200], "\n  WANT", w[:300], "\n  GOT ", g[:300])
    print(seen)
