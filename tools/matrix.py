#!/usr/bin/env python3
"""Every container and generic operation with every kind of element type, against a model.

python3 tools/matrix.py [--mode=asan|ubsan|gcc|cl] [--types=a,b] [--ops=x,y] [--jobs=N] [--split=1] [--regions=0]
One program per type holds every operation; one that fails to build is split by operation. A warning of
the C compiler is an error. Exits 1 if any is wrong (T-0874).
"""
import os, re, shutil, signal, subprocess, sys

EXE = ".exe" if os.name == "nt" else ""
ROOT = os.getcwd()          # run it from the repository's root
DZ = next((p for p in (os.environ.get("DZ", ""), ROOT + "/target/release/dz" + EXE, ROOT + "/target/debug/dz" + EXE) if p and os.path.exists(p)), "dz")
HERE = ROOT + "/target/matrix"
TOML = '''[module]
name = "app"
version = "0.1.0"
sources = ["src/**/*.dz"]

[dependencies]
std = { open = true }
'''
# What the project of a type from C says beside it, and the folder its header is in.
WIDE = '''wide = { cpp = "wide" }

[cpp.libs.wide]
root = "vendor/wide"
include_dirs = ["."]
import = ["wide.h"]
keeps = []
thread_safe = ["at_32", "at_64"]
'''
LIBS = {"wide": (WIDE, ROOT + "/tests/run/stack_over_aligned/vendor")}


def sh(cmd, env, t):
    p = subprocess.Popen(cmd, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                         stderr=subprocess.STDOUT, start_new_session=True)
    try:
        raw, _ = p.communicate(timeout=t)
        return p.returncode, raw.decode("utf-8", "replace")
    except subprocess.TimeoutExpired:
        if os.name == "nt":
            subprocess.run(["taskkill", "/F", "/T", "/PID", str(p.pid)], capture_output=True)
        else:
            os.killpg(p.pid, signal.SIGKILL)
        p.communicate()
        return "timeout", ""


from concurrent.futures import ThreadPoolExecutor

from options import options

LONG = " and then some more text so it is long"

# name: (type, extra declarations, expression for i, show body for &v, text of i, default text or None, can clone)
T = {
    "i32": ("i32", "", "i", 'println!("{}", v)', lambda i: "%d" % i, "0", 1),
    "u8": ("u8", "", "i as u8", 'println!("{}", v)', lambda i: "%d" % i, "0", 1),
    "i64": ("i64", "", "(i as i64) * 5000000000", 'println!("{}", v)', lambda i: "%d" % (i * 5000000000), "0", 1),
    "i8": ("i8", "", "(i as i8) - 3", 'println!("{}", v)', lambda i: "%d" % (i - 3), "0", 1),
    "u16": ("u16", "", "(i as u16) * 2900", 'println!("{}", v)', lambda i: "%d" % (i * 2900), "0", 1),
    "u64": ("u64", "", "(i as u64) * 100000000000000000", 'println!("{}", v)', lambda i: "%d" % (i * 10**17), "0", 1),
    "f64": ("f64", "", "(i as f64) + 0.25", 'println!("{}", v)', lambda i: "%d.25" % i, "0", 1),
    "f32": ("f32", "", "(i as f32) + 0.5f", 'println!("{}", v)', lambda i: "%d.5" % i, "0", 1),
    "bool": ("bool", "", "i % 2 == 0", 'println!("{}", v)', lambda i: "true" if i % 2 == 0 else "false", "false", 1),
    "char": ("char", "", "if i % 2 == 0 { 'a' } else { 'é' }", 'println!("{}", v)', lambda i: "a" if i % 2 == 0 else "é", None, 1),
    "String": ("String", "", 'format!("t{}%s", i)'.replace('%s', LONG), 'println!("[{}]", v)', lambda i: "[t%d%s]" % (i, LONG), "[]", 1),
    "short": ("String", "", 'format!("t{}", i)', 'println!("[{}]", v)', lambda i: "[t%d]" % i, "[]", 1),
    "list": ("List<i32>", "", "nums(i)", 'println!("{} {}", v.len(), if v.len() > 0 { v[0] } else { -1 })', lambda i: "3 %d" % i, "0 -1", 1),
    "arr": ("[2]i32", "", "[i, i + 1]", 'println!("{} {}", v[0], v[1])', lambda i: "%d %d" % (i, i + 1), "0 0", 1),
    "arrs": ("[2]String", "", '[format!("a{}%s", i), String("b")]'.replace('%s', LONG), 'println!("{}|{}", v[0], v[1])', lambda i: "a%d%s|b" % (i, LONG), "|", 1),
    "tuple": ("(i32, String)", "", '(i, format!("p{}%s", i))'.replace('%s', LONG), 'println!("{} {}", v.0, v.1)', lambda i: "%d p%d%s" % (i, i, LONG), None, 0),
    "enum": ("Col", "enum Col { Red\n    Green\n    Blue }\n", "if i % 2 == 0 { Col::Green } else { Col::Blue }", 'println!("{}", v.name())', lambda i: "Green" if i % 2 == 0 else "Blue", "Red", 1),
    "union": ("U", "union U { A { x: i32 }\n    B { s: String }\n    C {} }\n",
              'if i % 3 == 0 { U::A{ x: i } } else if i % 3 == 1 { U::B{ s: format!("u{}%s", i) } } else { U::C{} }'.replace('%s', LONG),
              'switch v { case A(&a) { println!("A{}", a.x) } case B(&b) { println!("B{}", b.s) } case C { println!("C") } }',
              lambda i: "A%d" % i if i % 3 == 0 else ("Bu%d%s" % (i, LONG) if i % 3 == 1 else "C"), "A0", 0),
    "struct": ("S", "struct S { pub a: i32\n    pub b: String }\nimpl Clone for S { fn clone(&mut self, other: &Self) { a = other.a\n    b = other.b.clone() } }\n", 'S{ a: i, b: format!("s{}%s", i) }'.replace('%s', LONG), 'println!("{} {}", v.a, v.b)', lambda i: "%d s%d%s" % (i, i, LONG), "0 ", 1),
    "defs": ("Df", 'struct Df { pub a: i32 = 7\n    pub b: String = String("dflt") }\nimpl Clone for Df { fn clone(&mut self, other: &Self) { a = other.a\n    b = other.b.clone() } }\n', 'Df{ a: i, b: format!("s{}%s", i) }'.replace('%s', LONG), 'println!("{} {}", v.a, v.b)', lambda i: "%d s%d%s" % (i, i, LONG), "7 dflt", 1),
    "nil": ("Nil", "struct Nil {}\nimpl Clone for Nil { fn clone(&mut self, other: &Self) { let _ = other } }\n", "nil(i)", 'let _ = v\n    println!("nil")', lambda i: "nil", "nil", 1),
    "box": ("Box<Bs>", "struct Bs { pub a: i32\n    pub b: String }\n", 'Box<Bs>(Bs{ a: i, b: format!("x{}%s", i) })'.replace('%s', LONG), 'if let &p = v { println!("{} {}", p.a, p.b) } else { println!("null") }', lambda i: "%d x%d%s" % (i, i, LONG), "null", 0),
    "rc": ("Rc<Rs>", "struct Rs { pub a: i32\n    pub b: String }\n", 'Rc<Rs>(Rs{ a: i, b: format!("x{}%s", i) })'.replace('%s', LONG), 'if let &p = v { println!("{} {}", p.a, p.b) } else { println!("null") }', lambda i: "%d x%d%s" % (i, i, LONG), "null", 1),
    "fnp": ("fn(i32) -> i32", "fn add1(x: i32) -> i32 { return x + 1 }\nfn add2(x: i32) -> i32 { return x + 2 }\nfn callit(f: &fn(i32) -> i32) -> i32 { return (f)(10) }\n", "if i % 2 == 0 { add1 } else { add2 }", 'println!("{}", callit(v))', lambda i: "11" if i % 2 == 0 else "12", None, 1),
    "str": ("const &str", "", 'if i % 2 == 0 { "even" } else { "odd" }', 'println!("{}", v)', lambda i: "even" if i % 2 == 0 else "odd", None, 1),
    "vec3": ("Vec3", "", "Vec3{ x: i as f32, y: 1, z: 2 }", 'println!("{} {} {}", v.x, v.y, v.z)', lambda i: "%d 1 2" % i, "0 0 0", 1),
    "pair": ("Pr<String, [2]i32>", "struct Pr<A, B> { pub a: A\n    pub b: B }\n", 'Pr<String, [2]i32>{ a: format!("g{}%s", i), b: [i, 9] }'.replace('%s', LONG), 'println!("{} {} {}", v.a, v.b[0], v.b[1])', lambda i: "g%d%s %d 9" % (i, LONG, i), " 0 0", 0),
    "map": ("HashMap<i32, String>", 'fn mkm(i: i32) -> HashMap<i32, String> { let mut m = HashMap<i32, String>()\n    m.insert(i, format!("m{}%s", i))\n    return m }\n'.replace('%s', LONG), "mkm(i)", 'let mut n = 0\n    for k, &s in v { n += 1\n        println!("{} {}", k, s) }\n    if n == 0 { println!("empty") }', lambda i: "%d m%d%s" % (i, i, LONG), "empty", 1),
    "deque": ("Deque<String>", 'fn mkd(i: i32) -> Deque<String> { let mut m = Deque<String>()\n    m.push_back(format!("d{}%s", i))\n    return m }\n'.replace('%s', LONG), "mkd(i)", 'if let &s = v.front() { println!("{}", s) } else { println!("empty") }', lambda i: "d%d%s" % (i, LONG), "empty", 1),
    "poly": ("Sq", "struct Shape { pub n: i32\n    pub virtual fn area(&self) -> i32 { return n } }\nstruct Sq : Shape { pub w: String\n    pub override fn area(&self) -> i32 { return n * n } }\n", 'Sq{ n: i, w: format!("w{}%s", i) }'.replace('%s', LONG), 'let b: &Shape = v\n    println!("{} {}", b.area(), v.w)', lambda i: "%d w%d%s" % (i * i, i, LONG), "0 ", 0),
    "path": ("Path", "", 'Path(format!("dir/f{}%s", i))'.replace("%s", LONG.replace(" ", "_")), 'println!("{}", v.as_str())', lambda i: "dir/f%d%s" % (i, LONG.replace(" ", "_")), None, 1),
    "dur": ("Duration", "", "Duration::from_millis(i as u64)", 'println!("{}", v.as_millis())', lambda i: "%d" % i, "0", 1),
    "opti": ("i32?", "", "opti(i)", 'if let x = v { println!("some {}", x) } else { println!("none") }', lambda i: "some %d" % i if i % 2 == 0 else "none", "none", 1),
    "opts": ("Os", "struct Os { pub o: String? }\n", 'if i % 2 == 0 { Os{ o: format!("o{}%s", i) } } else { Os{} }'.replace('%s', LONG), 'if let &x = v.o { println!("some {}", x) } else { println!("none") }', lambda i: "some o%d%s" % (i, LONG) if i % 2 == 0 else "none", "none", 0),
    "arr64": ("[64]u8", "fn mkb(i: i32) -> [64]u8 {\n    let mut b: [64]u8\n    b[0] = i as u8\n    b[63] = (i + 1) as u8\n    return b\n}\n", "mkb(i)", 'println!("{} {} {}", v[0], v[1], v[63])', lambda i: "%d 0 %d" % (i, i + 1), "0 0 0", 1),
    "optstr": ("String?", "", "opts(i)", 'if let &x = v { println!("some {}", x) } else { println!("none") }', lambda i: "some q%d%s" % (i, LONG) if i % 2 == 0 else "none", "none", 1),
    "parts": ("(i32?, [2]String, u8)", "", '(opti(i), [String("x"), format!("y{}%s", i)], i as u8)'.replace('%s', LONG), 'println!("{} {} {} {}", v.0 or -1, v.1[0], v.1[1], v.2)', lambda i: "%d x y%d%s %d" % (i if i % 2 == 0 else -1, i, LONG, i), None, 0),
    # Aligned past what an allocator gives by itself, as an AVX vector is.
    "wide": ("wide::Wide32", "", "mkwide(i)", 'println!("{} {}", v.x[0], wide::at_32(v))', lambda i: "%d true" % i, "0 true", 1),
    "zero": ("[0]i32", "", "[]", 'println!("z{}", v.len)', lambda i: "z0", None, 1),
    "big": ("Big", "struct Big { pub a: [40]i64\n    pub s: String }\n", "mkbig(i)", 'println!("{} {} {}", v.a[0], v.a[39], v.s)', lambda i: "0 %d b%d%s" % (i, i, LONG), "0 0 ", 0),
}
HELP = {
    "list": "fn nums(i: i32) -> List<i32> {\n    let mut xs = List<i32>()\n    xs.push(i)\n    xs.push(i + 1)\n    xs.push(i + 2)\n    return xs\n}\n",
    "nil": "fn nil(i: i32) -> Nil {\n    let _ = i\n    return Nil{}\n}\n",
    "opti": "fn opti(i: i32) -> i32? {\n    if i % 2 == 0 {\n        return i\n    }\n    return none\n}\n",
    "parts": "fn opti(i: i32) -> i32? {\n    if i % 2 == 0 {\n        return i\n    }\n    return none\n}\n",
    "optstr": 'fn opts(i: i32) -> String? {\n    if i % 2 == 0 {\n        return format!("q{}%s", i)\n    }\n    return none\n}\n'.replace('%s', LONG),
    "wide": "fn mkwide(i: i32) -> wide::Wide32 {\n    let mut w: wide::Wide32\n    w.x[0] = i as f32\n    return w\n}\n",
    "big": 'fn mkbig(i: i32) -> Big {\n    let mut b: Big\n    b.a[39] = i as i64\n    b.s = format!("b{}%s", i)\n    return b\n}\n'.replace('%s', LONG),
}

# What is no program: a handle may be null itself, so `or` and `if let` on an optional one reach what it holds, and an
# `Rc` is not `Send`. A `const &str` is a `&str` once it went through an `if` (T-1492).
SKIP = {("box", "optional"), ("box", "result"), ("rc", "optional"), ("rc", "result"), ("rc", "channel"),
        ("str", "result")}


def fits(t, o):
    """Whether operation `o` is one for type `t`."""
    needs = OPS[o][0]
    return (t, o) not in SKIP and not ("d" in needs and T[t][5] is None) and not ("c" in needs and not T[t][6])


# operations: (needs, Dazzle body, model giving a list of items: ints are values, "D" a default, strings are printed as they are)
OPS = {}


def op(name, needs=""):
    def d(f):
        OPS[name] = (needs, f)
        return f
    return d


@op("list")
def _():
    src = '''    let mut xs = List<$T>()
    for i in 0..5 { xs.push(mk(i)) }
    xs.insert_at(2, mk(9))
    let a = xs.remove_at(0)
    show(&a)
    let b = xs.swap_remove_at(1)
    show(&b)
    xs.reverse()
    for &x in xs { show(x) }
    if let &c = xs.first() { show(c) }
    let p = xs.pop() or mk(7)
    show(&p)
    xs[0] = mk(8)
    show(&xs[0])
    xs.truncate(1)
    println!("{}", xs.len())
    xs.clear()
    println!("{}", xs.len())
'''
    m, out = [0, 1, 2, 3, 4], []
    m.insert(2, 9)
    out.append(m.pop(0))
    out.append(m[1])
    m[1] = m[-1]
    m.pop()
    m.reverse()
    out += m
    out.append(m[0])
    out.append(m.pop())
    m[0] = 8
    out += [8, "1", "0"]
    return src, out


@op("list_more")
def _():
    src = '''    let mut xs = List<$T>()
    let mut ys = List<$T>()
    for i in 0..20 { xs.push(mk(i)) }
    for i in 20..23 { ys.push(mk(i)) }
    xs.append(&mut ys)
    println!("{} {}", xs.len(), ys.len())
    xs.remove_range(1, 21)
    for &x in xs { show(x) }
    xs.shrink_to_fit()
    for &mut x in xs { x = mk(5) }
    for i, &x in xs.indexed() { print!("{} ", i)
        show(x) }
'''
    return src, ["23 0", 0, 21, 22, ("0 ", 5), ("1 ", 5), ("2 ", 5)]


@op("list_clone", "c")
def _():
    src = '''    let mut xs = List<$T>()
    for i in 0..3 { xs.push(mk(i)) }
    let mut ys = xs.clone()
    ys.push(mk(6))
    xs.clear()
    for &y in ys { show(y) }
'''
    return src, [0, 1, 2, 6]


@op("list_resize", "d")
def _():
    src = '''    let mut xs = List<$T>()
    xs.push(mk(1))
    xs.resize(3)
    for &x in xs { show(x) }
'''
    return src, [1, "D", "D"]


@op("default", "d")
def _():
    src = '''    let a: $T
    show(&a)
    let mut b = mk(3)
    let c = take(&mut b)
    show(&b)
    show(&c)
    b = mk(4)
    show(&b)
'''
    return src, ["D", "D", 3, 4]


@op("replace")
def _():
    src = '''    let mut b = mk(3)
    let c = replace(&mut b, mk(5))
    show(&b)
    show(&c)
'''
    return src, [5, 3]


@op("deque")
def _():
    src = '''    let mut q = Deque<$T>()
    for i in 0..6 { q.push_back(mk(i)) }
    q.push_front(mk(8))
    let a = q.pop_front() or mk(7)
    show(&a)
    let b = q.pop_back() or mk(7)
    show(&b)
    for i in 10..20 { q.push_back(mk(i)) }
    for &x in q { show(x) }
    if let &mut f = q.front_mut() { f = mk(2) }
    if let &f = q.front() { show(f) }
    q.clear()
    println!("{}", q.len())
'''
    return src, [8, 5, 0, 1, 2, 3, 4] + list(range(10, 20)) + [2, "0"]


@op("map")
def _():
    src = '''    let mut m = HashMap<i32, $T>()
    for i in 0..12 { m.insert(i, mk(i)) }
    let old = m.replace(3, mk(9)) or mk(7)
    show(&old)
    let gone = m.remove(&4) or mk(7)
    show(&gone)
    if let &x = m.get(&3) { show(x) }
    if let &mut x = m.get_mut(&5) { x = mk(1) }
    if let &x = m.get(&5) { show(x) }
    if let &x = m.get(&4) { show(x) } else { println!("none") }
    println!("{}", m.len())
    m.clear()
    println!("{}", m.len())
'''
    return src, [3, 4, 9, 1, "none", "11", "0"]


@op("map_clone", "c")
def _():
    src = '''    let mut m = HashMap<i32, $T>()
    for i in 0..3 { m.insert(i, mk(i)) }
    let c = m.clone()
    m.clear()
    for i in 0..3 { if let &x = c.get(&i) { show(x) } }
'''
    return src, [0, 1, 2]


@op("slot")
def _():
    src = '''    let mut m = SlotMap<$T>()
    let a = m.insert(mk(1))
    let b = m.insert(mk(2))
    let c = m.insert(mk(3))
    let gone = m.remove(b) or mk(7)
    show(&gone)
    let d = m.insert(mk(4))
    if let &x = m.get(b) { show(x) } else { println!("none") }
    if let &x = m.get(a) { show(x) }
    if let &x = m.get(c) { show(x) }
    if let &mut x = m.get_mut(d) { x = mk(5) }
    if let &x = m.get(d) { show(x) }
    println!("{}", m.len())
'''
    return src, [2, "none", 1, 3, 5, "3"]


@op("boxed")
def _():
    src = '''    let mut b = Box<$T>(mk(1))
    if let &x = b { show(x) }
    if let &mut x = b { x = mk(2) }
    if let &x = b { show(x) }
    let mut c = b
    if let &mut x = c { let old = replace(x, mk(3))
        show(&old) }
    if let &x = c { show(x) }
    c = null
    println!("{}", c == null)
'''
    return src, [1, 2, 2, 3, "true"]


@op("rced")
def _():
    src = '''    let mut b = Rc<$T>(mk(1))
    let c = b.clone()
    if let &mut x = b { x = mk(2) }
    if let &x = c { show(x) }
    let w = Weak<$T>(&c)
    println!("{} {}", b.count(), w == null)
    if let &x = w { show(x) }
'''
    return src, [2, "2 false", 2]


@op("optional")
def _():
    src = '''    let mut o: ($T)? = none
    println!("{}", empty(&o))
    o = mk(1)
    if let &x = o { show(x) }
    if let &mut x = o { x = mk(2) }
    let t = o or mk(7)
    show(&t)
    let mut p: ($T)? = mk(3)
    let q = take(&mut p) or mk(7)
    show(&q)
    println!("{}", empty(&p))
    let r = p or mk(8)
    show(&r)
'''
    return src, ["true", 1, 2, 3, "true", 8]


@op("tupled")
def _():
    src = '''    let mut t: ($T, i32) = (mk(1), 5)
    show(&t.0)
    t.0 = mk(2)
    let (a, n) = t
    show(&a)
    println!("{}", n)
    let mut xs = List<(i32, $T)>()
    xs.push((1, mk(3)))
    show(&xs[0].1)
'''
    return src, [1, 2, "5", 3]


@op("arrayed")
def _():
    src = '''    let mut t: [3]$T = [mk(1), mk(2), mk(3)]
    show(&t[2])
    t[0] = mk(4)
    for &x in t { show(x) }
    let u = t
    show(&u[0])
    show(&u[1])
'''
    return src, [3, 4, 2, 3, 4, 2]


@op("generic")
def _():
    src = '''    let mut c = Cell<$T>{ v: mk(1), n: 2 }
    let old = c.swap(mk(2))
    show(&old)
    show(&c.v)
    let d = c
    show(&d.v)
    let e = same<$T>(mk(3))
    show(&e)
    let f = pick<$T>(true, mk(4), mk(5))
    show(&f)
    let g = pick<$T>(false, mk(4), mk(5))
    show(&g)
    let mut xs = List<Cell<$T>>()
    xs.push(Cell<$T>{ v: mk(6), n: 1 })
    show(&xs[0].v)
'''
    return src, [1, 2, 2, 3, 4, 5, 6]


@op("channel")
def _():
    src = '''    let (tx, rx) = channel<$T>()
    for i in 0..3 { tx.send(mk(i)) }
    for _i in 0..3 { let v = rx.recv() or mk(7)
        show(&v) }
    let none_left = rx.try_recv() or mk(8)
    show(&none_left)
'''
    return src, [0, 1, 2, 8]


@op("mutex")
def _():
    src = '''    let m = Mutex<$T>(mk(1))
    {
        let mut h = m.lock()
        let v = h.get_mut()
        show(v)
        v = mk(2)
    }
    let h = m.lock()
    show(h.get())
'''
    return src, [1, 2]


@op("result")
def _():
    src = '''    let a = maybe(1) or mk(7)
    show(&a)
    let b = maybe(-1) or mk(7)
    show(&b)
    let c = fails(2) or mk(7)
    show(&c)
    let d = fails(-1) or { e -> println!("{}", e.message)
        mk(6) }
    show(&d)
    let e = if maybe(3) == none { mk(1) } else { mk(2) }
    show(&e)
'''
    return src, [1, 7, 2, "failed", 6, 2]


PRE = '''fn empty<A>(o: &A?) -> bool {
    return o == none
}

struct Cell<A> {
    pub v: A
    pub n: i32
    pub fn swap(&mut self, x: A) -> A in self@home kills self sends x to self {
        return replace(&mut v, x)
    }
}

fn same<A>(x: A) -> A in x@home {
    return x
}

fn pick<A>(first: bool, x: A, y: A) -> A in (x@home, y@home) {
    if first {
        return x
    }
    return y
}

'''


def program(t, ops):
    ty, decl, val, show, text, dflt, clone = T[t]
    src = [HELP.get(t, ""), decl, PRE,
           "fn mk(i: i32) -> %s {\n    return %s\n}\n\n" % (ty, val),
           "fn show(v: &%s) {\n    %s\n}\n\n" % (ty, show),
           "fn maybe(i: i32) -> (%s)? {\n    if i < 0 {\n        return none\n    }\n    return mk(i)\n}\n\n" % ty,
           'fn fails(i: i32) !-> %s {\n    if i < 0 {\n        return error("failed")\n    }\n    return mk(i)\n}\n\n' % ty]
    want, mains = [], []
    for o in ops:
        f = OPS[o][1]
        if not fits(t, o):
            continue
        body, out = f()
        src.append("fn op_%s() {\n%s}\n\n" % (o, body.replace("$T", ty)))
        mains.append('    println!("== %s")\n    op_%s()\n' % (o, o))
        want.append("== " + o)
        for x in out:
            pre = ""
            if isinstance(x, tuple):
                pre, x = x
            if x == "D":
                want.append(pre + dflt)
            elif isinstance(x, int):
                want.append(pre + text(x))
            else:
                want.append(pre + x)
    src.append("on start() {\n%s}\n" % "".join(mains))
    text_ = "".join(src)
    if t in ("box", "rc"):
        text_ = text_.replace("(%s)?" % ty, ty).replace("return none", "return null").replace("= none", "= null")
        text_ = text_.replace("fn empty<A>(o: &A?) -> bool {\n    return o == null", "fn empty(o: &%s) -> bool {\n    return o == null" % ty).replace("if maybe(3) == none", "if maybe(3) == null")
        text_ = text_.replace("    return o == none", "    if let &_x = o { return false }\n    return true").replace("    return o == null", "    if let &_x = o { return false }\n    return true")
        text_ = re.sub(r"fn empty<A>\(o: &A\?\)", "fn empty(o: &%s)" % ty, text_)
    return text_, want


WARN = "-Wall -Wextra -Werror"


def asan(env):
    """Set `env` to build and run under AddressSanitizer."""
    env["DZ_CFLAGS"] = WARN + " -fsanitize=address,undefined -fno-omit-frame-pointer -g"
    env["ASAN_OPTIONS"] = "detect_leaks=1"
    if os.name == "nt":
        # Leaks are not looked for on Windows, and the runtime is a DLL beside clang's libraries.
        env["ASAN_OPTIONS"] = "detect_leaks=0"
        r = subprocess.run(["clang", "--print-resource-dir"], capture_output=True, text=True)
        env["PATH"] = r.stdout.strip() + "/lib/windows" + os.pathsep + env["PATH"]


def one(t, ops, mode, work):
    d = "%s/%s_%s_%s" % (work, t, "all" if len(ops) > 3 else "_".join(ops), mode)
    os.makedirs(d + "/src", exist_ok=True)
    src, want = program(t, ops)
    open(d + "/dazzle.toml", "w", encoding="utf-8", newline="\n").write(TOML + LIBS.get(t, ("",))[0])
    if t in LIBS:
        shutil.copytree(LIBS[t][1], d + "/vendor", dirs_exist_ok=True)
    open(d + "/src/main.dz", "w", encoding="utf-8", newline="\n").write(src)
    env = dict(os.environ, DZ_CACHE_DIR=HERE + "/cache")
    code, out = sh([DZ, "check", d], env, 100)
    if code != 0:
        return "refused", out
    args = [DZ, "run", d, "--cc", mode if mode in ("gcc", "cl") else "clang"]
    if mode == "asan":
        asan(env)
    elif mode in ("ubsan", "gcc"):
        env["DZ_CFLAGS"] = WARN + " -fsanitize=undefined -fno-sanitize-recover=all -g"
        if mode == "gcc" and os.name == "nt":
            env["DZ_CFLAGS"] = WARN  # MinGW has no such run-time.
        args.append("--release")
    elif mode == "cl":
        env["DZ_CFLAGS"] = "/WX"
        args.append("--release")
    code, out = sh(args, env, 100)
    got = [l.rstrip() for l in out.splitlines()]
    want = [w.rstrip() for w in want]
    if code != 0:
        return "failed %s" % code, out
    if want and want[0] in got:
        got = got[got.index(want[0]):]
    if got != want:
        for i, (a, b) in enumerate(zip(got + ["<end>"], want + ["<end>"])):
            if a != b:
                return "differs", "line %d after %s\n got  %s\n want %s" % (i, [w for w in want[:i + 1] if w.startswith("==")][-1:], a[:200], b[:200])
        return "differs", "longer"
    return "ok", ""


def main():
    opt = options("mode types ops work regions print lines jobs")
    mode = opt.get("mode", "asan")
    types = opt["types"].split(",") if "types" in opt else list(T)
    ops = opt["ops"].split(",") if "ops" in opt else list(OPS)
    work = opt.get("work", HERE + "/m")
    if "regions" in opt:
        os.environ["DZ_REGIONS"] = opt["regions"]
    if "print" in opt:
        print(program(types[0], ops)[0])
        return
    n = int(opt.get("lines", 9))
    wrong = 0

    def run(t):
        what, out = one(t, ops, mode, work)
        res = [(t, "all", what, out)]
        if what != "ok" and len(ops) > 1:
            for o in ops:
                if not fits(t, o):
                    continue
                w, x = one(t, [o], mode, work)
                if w != "ok":
                    res.append((t, o, w, x))
        return res
    with ThreadPoolExecutor(int(opt.get("jobs", 4))) as pool:
        for res in pool.map(run, types):
            t, _, what, _ = res[0]
            wrong += what != "ok"
            print("%-8s %s" % (t, "ok" if what == "ok" else "%d operations wrong" % (len(res) - 1)))
            told = set()
            for t, o, w, x in res[1:]:
                key = (w, tuple(l for l in x.splitlines() if l.startswith('error'))[:2])
                if key in told and w == 'refused':
                    print('   -- %s %s: %s, as above' % (t, o, w))
                    continue
                told.add(key)
                keep = [l for l in x.splitlines() if l.strip() and not l.startswith("warning")]
                hot = [i for i, l in enumerate(keep) if "error" in l or "ERROR" in l or "panic" in l or l.startswith("line")]
                at = max(hot[0] - 0, 0) if hot else 0
                print("   -- %s %s: %s" % (t, o, w))
                for l in keep[at:at + n]:
                    print("      " + l[:190])
            sys.stdout.flush()
    sys.exit(1 if wrong else 0)


if __name__ == "__main__":
    main()
