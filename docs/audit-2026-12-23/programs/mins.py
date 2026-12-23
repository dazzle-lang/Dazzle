"""The smallest program of each fault, in min/<name>/, run on TCC (the default debug build) and clang."""
import h, os, sys
M = os.path.join(h.B, "min")
def mk(name, main, hdr=None):
    d = os.path.join(M, name); os.makedirs(d + "/src", exist_ok=True)
    t = '[module]\nname = "app"\nsources = ["src/**/*.dz"]\n[dependencies]\nstd = { open = true }\n'
    if hdr is not None:
        t += 'c = { cpp = "x" }\n'
    t += '[build]\noutput = "executable"\n'
    if hdr is not None:
        t += '[cpp.libs.x]\nroot = "vendor"\ninclude_dirs = ["."]\nimport = ["x.%s"]\nkeeps = []\nthread_safe = true\n' % ("hpp" if "class" in hdr else "h")
        os.makedirs(d + "/vendor", exist_ok=True); open(d + "/vendor/x." + ("hpp" if "class" in hdr else "h"), "w", newline="\n").write("#pragma once\n" + hdr)
    open(d + "/dazzle.toml", "w", newline="\n").write(t); open(d + "/src/main.dz", "w", newline="\n").write(main)
    for cc in ("default", "clang"):
        rc, o = h.dz(["run", d] + h.cc_args(cc), timeout=100)
        print("==", name, cc, "rc", rc, "\n   ", o.strip()[:700].replace("\n", "\n    "), flush=True)
only = sys.argv[1:]
def case(name, main, hdr=None):
    if not only or name in only: mk(name, main, hdr)
case("formatter", 'fn main() {\n    let mut f: Formatter\n    f.write_str("x")\n}\n')
case("macros", 'fn main() {\n    let a: i64 = c::MASK\n    let b = c::BIG as i64\n    let d: i64 = c::TOP\n    println!("{} {} {}", a, b, d)\n}\n', "#define MASK 0xFFFFFFFF\n#define BIG 5000000000\nenum E { TOP = 0xFFFFFFFFu };\n")
case("iflet", 'fn main() {\n    let mut m = HashMap<i32, String>()\n    let mut r = List<String>()\n    for i in 0..3 {\n        if let old = m.remove(&i) {\n            r.push(old)\n        }\n    }\n    println!("{}", r.len())\n}\n')
case("grid", 'fn main() {\n    let mut m: [4][4]f32\n    c::ident(&mut m)\n    println!("{}", m[2][2])\n}\n', "static inline void ident(float m[4][4]) { for (int i = 0; i < 16; ++i) m[i / 4][i % 4] = i / 4 == i % 4; }\n")
case("noname", 'fn main() {\n    println!("{}", c::ANON_A as i32)\n}\n', "enum { ANON_A = 1, ANON_B = 7 };\n")
case("inner", 'fn main() {\n    let mut o: c::Out\n    o.in_.k = 3\n    println!("{}", o.in_.k)\n}\n', "typedef struct Out { struct In { int k; } in_; } Out;\n")
case("align", 'fn main() {\n    let a: c::Al\n    println!("{}", c::ok(&a))\n}\n', "#include <stdint.h>\ntypedef struct __attribute__((aligned(32))) Al { float v[8]; } Al;\nstatic inline int ok(const Al* a) { return (uintptr_t)a % 32 == 0; }\n")
case("charref", 'fn main() {\n    let p: c::P\n    println!("{}", p.a)\n}\n', "typedef struct P { char a; } P;\n")
case("stem", 'fn main() {\n    let p = Path("..")\n    println!("{} {}", p.stem(), p.with_extension("txt").as_str())\n}\n')
CPP = "struct S { int rate = 2; }; class A { public: A() {} const int& cref() const { return v; } S stats() const { return S(); } int num() const { return 4; } private: int v = 3; };\n"
case('cconst', 'fn main() {\n    let a = c::A()\n    println!("{} {}", a.cref(), a.stats().rate)\n}\n', CPP)
case('cconst2', 'fn main() {\n    let a = c::A()\n    println!("{} {}", a.cref(), a.num())\n}\n', CPP)
case('cconst3', 'fn main() {\n    let a = c::A()\n    let r = a.cref()\n    let s = a.stats()\n    println!("{} {}", r, s.rate)\n}\n', CPP)
