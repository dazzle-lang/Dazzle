#!/usr/bin/env python3
"""Every way the program's own code runs with no call written, while a view of what it writes is in use (T-0875).

`eq`, `hash`, `cmp`, `clone`, `format`, `drop`, an operator, an iterator or a closure of the program's may hold a `Weak` to a value and write it.
Whatever runs one, a container among them, ends every view of that value (spec §6.7). This writes one function for each such thing beside
each kind of view, asks `dz check` which it accepts, and runs those under AddressSanitizer with everything on the heap: one
that reads freed memory is a hole. One that runs clean is shown too, since the operation may not have run what it was meant to.

    cargo build --release -p dz
    python3 tools/fuzz_handles.py target/release/dz              # all of them, some seconds
    python3 tools/fuzz_handles.py target/release/dz --only sort  # the operations with that in their name

Exits 1 when one that is accepted reads freed memory, or when a case is refused for something else.
"""
import argparse, collections, json, os, re, shutil, subprocess, sys
from concurrent.futures import ThreadPoolExecutor

LONG = "a text too long to be kept in place"
PRELUDE = """
struct Node {
    pub name: String
}

struct World {
    pub xs: List<String>
    pub text: String
    pub m: HashMap<i32, String>
    pub b: Box<Node>
    pub o: String?
    pub d: Deque<String>
}

fn filled() -> World {
    let mut w = World{ text: String("LONG"), b: Box<Node>(Node{ name: String("LONG") }), o: String("LONG") }
    for i in 0..3 {
        w.xs.push(String("LONG"))
        w.m.insert(i, String("LONG"))
        w.d.push_back(String("LONG"))
    }
    return w
}

fn poke(n: &Weak<World>) {
    let mut h = n.clone()
    if let &mut v = h {
        v.xs = List<String>()
        v.text = String("LONG and another")
        v.m = HashMap<i32, String>()
        v.b = Box<Node>(Node{ name: String("LONG") })
        v.o = none
        v.d = Deque<String>()
    }
}

struct Key {
    pub n: Weak<World>
    pub k: i32
}

impl Eq for Key {
    fn eq(&self, o: &Key) -> bool {
        poke(&n)
        return k == o.k
    }
}

impl Ord for Key {
    fn cmp(&self, o: &Key) -> Ordering {
        poke(&n)
        return k.cmp(&o.k)
    }
}

impl Hash for Key {
    fn hash(&self) -> u64 {
        poke(&n)
        return k as u64
    }
}

impl Format for Key {
    fn format(&self, f: &mut Formatter) {
        poke(&n)
        f.write_str("key")
    }
}

// What copies itself.
struct Twin {
    pub n: Weak<World>
    pub k: i32
}

impl Clone for Twin {
    fn clone(&mut self, other: &Twin) {
        poke(&other.n)
        n = other.n.clone()
        k = other.k
    }
}

struct Sum {
    pub n: Weak<World>
    pub k: i32
}

impl Add for Sum {
    type Output = i32

    fn add(&self, o: Sum) -> i32 {
        poke(&self.n)
        return self.k + o.k
    }
}

impl Neg for Sum {
    type Output = i32
    fn neg(&self) -> i32 {
        poke(&n)
        return -k
    }
}

impl Index<i32> for Sum {
    type Output = i32
    fn index(&self, i: i32, loc: SourceLocation = #location) -> &i32 in self@* {
        poke(&n)
        return &k
    }
}

struct Dies {
    pub n: Weak<World>
    pub k: i32
}

impl Drop for Dies {
    fn drop(&mut self) {
        poke(&n)
    }
}

struct Steps {
    pub n: Weak<World>
    pub k: i32
}

impl Iterate for Steps {
    type Item = i32

    fn valid(&self) -> bool {
        return k < 3
    }

    fn get(&mut self) -> i32 {
        return k
    }

    fn advance(&mut self) {
        k += 1
        poke(&n)
    }
}

trait Speaks {
    fn speak(&self) -> i32
}

impl Speaks for Key {
    fn speak(&self) -> i32 {
        poke(&n)
        return k
    }
}

fn key(n: &Weak<World>, k: i32) -> Key {
    return Key{ n: n.clone(), k: k }
}

fn twin(n: &Weak<World>, k: i32) -> Twin {
    return Twin{ n: n.clone(), k: k }
}

fn sum(n: &Weak<World>, k: i32) -> Sum {
    return Sum{ n: n.clone(), k: k }
}

fn dies(n: &Weak<World>, k: i32) -> Dies {
    return Dies{ n: n.clone(), k: k }
}

union Held {
    One { d: Dies }
    Nothing {}
}

struct Pair {
    pub a: Key
    pub b: i32
}

impl Eq for Pair {
    fn eq(&self, o: &Pair) -> bool {
        return a == o.a && b == o.b
    }
}

fn same<T: Eq>(a: &T, b: &T) -> bool {
    return a == b
}

fn told<T: Format>(a: &T) -> usize {
    return format!("{}", a).byte_len()
}

fn speaks(s: &Speaks) -> i32 {
    return s.speak()
}

fn given(f: view fn(i32) -> i32) -> i32 {
    return f(1)
}
""".replace("LONG", LONG)

# name: (what is made before the view, what runs the program's code while it is in use)
KEYS = "let mut ks = List<Key>()\nfor i in 0..3 { ks.push(key(n, 2 - i)) }"
MAP = "let mut hm = HashMap<Key, i32>()\nhm.insert(key(n, 1), 1)\nhm.insert(key(n, 2), 1)\nlet k = key(n, 1)"
SET = "let mut hs = HashSet<Key>()\nhs.insert(key(n, 1))\nlet k = key(n, 1)"
DEAD = "let mut ds = List<Dies>()\nfor i in 0..3 { ds.push(dies(n, i)) }"
DMAP = "let mut dm = HashMap<i32, Dies>()\ndm.insert(1, dies(n, 1))\ndm.insert(2, dies(n, 1))"
DEQ = "let mut dq = Deque<Dies>()\nfor i in 0..3 { dq.push_back(dies(n, i)) }"
HEAP = "let mut bh = BinaryHeap<Key>()\nfor i in 0..3 { bh.push(key(n, i)) }"
SLOT = "let mut sm = SlotMap<Dies>()\nlet s1 = sm.insert(dies(n, 1))\nlet _ = sm.insert(dies(n, 2))"
TWINS = "let mut ts = List<Twin>()\nfor i in 0..3 { ts.push(twin(n, i)) }"
OPS = {
    "eq": (KEYS, "println!(\"{}\", ks[0] == ks[1])"),
    "ne": (KEYS, "println!(\"{}\", ks[0] != ks[1])"),
    "lt": (KEYS, "println!(\"{}\", ks[0] < ks[1])"),
    "eq_generic": (KEYS, "println!(\"{}\", same(&ks[0], &ks[1]))"),
    "eq_lists": (KEYS + "\nlet js = List<Key>()\nlet mut us = List<Key>()\nfor i in 0..3 { us.push(key(n, i)) }", "println!(\"{}\", ks == us)"),
    "eq_arrays": ("let a = [key(n, 1), key(n, 2)]\nlet b = [key(n, 1), key(n, 2)]", "println!(\"{}\", a == b)"),
    "eq_fields": ("let a = Pair{ a: key(n, 1), b: 1 }\nlet b = Pair{ a: key(n, 1), b: 1 }", "println!(\"{}\", a == b)"),
    "eq_deques": ("let mut a = Deque<Key>()\na.push_back(key(n, 1))\nlet mut b = Deque<Key>()\nb.push_back(key(n, 1))", "println!(\"{}\", a == b)"),
    "eq_maps": ("let mut a = HashMap<i32, Key>()\na.insert(1, key(n, 1))\nlet mut b = HashMap<i32, Key>()\nb.insert(1, key(n, 1))", "println!(\"{}\", a == b)"),
    "eq_sets": (SET + "\nlet mut ht = HashSet<Key>()\nht.insert(key(n, 1))", "println!(\"{}\", hs == ht)"),
    "cmp": (KEYS, "println!(\"{}\", ks[0].cmp(&ks[1]) == Ordering::Less)"),
    "contains": (KEYS, "println!(\"{}\", ks.contains(&ks[2]))"),
    "index_of": (KEYS, "println!(\"{}\", ks.index_of(&ks[2]) == none)"),
    "deque_contains": ("let mut a = Deque<Key>()\na.push_back(key(n, 1))\nlet k = key(n, 1)", "println!(\"{}\", a.contains(&k))"),
    "sort": (KEYS, "ks.sort()"),
    "sort_by": (KEYS, "ks.sort_by(fn(a, b) { return a < b })"),
    "sort_by_captured": ("let mut ns = List<i32>()\nfor i in 0..3 { ns.push(3 - i) }", "ns.sort_by(fn(a, b) { poke(n); return a < b })"),
    "map_get": (MAP, "println!(\"{}\", hm.get(&k) or &0)"),
    "map_contains": (MAP, "println!(\"{}\", hm.contains(&k))"),
    "map_insert": (MAP, "hm.insert(key(n, 7), 1)"),
    "map_replace": (MAP, "let _ = hm.replace(key(n, 1), 1)"),
    "map_get_or_insert": (MAP, "let _ = hm.get_or_insert(key(n, 1), 1)"),
    "map_remove": (MAP, "let _ = hm.remove(&k)"),
    "map_reserve": (MAP, "hm.reserve(100)"),
    "map_retain": (MAP, "hm.retain(fn(_k, _v) { return false })"),
    "map_clone": (MAP.replace("Key", "i32").replace("key(n, 1)", "1").replace("key(n, 2)", "2").replace("<i32, i32>", "<i32, Twin>").replace(", 1)", ", twin(n, 1))"), "let c = hm.clone()\nprintln!(\"{} {}\", c.len(), k)"),
    "set_insert": (SET, "hs.insert(key(n, 4))"),
    "set_contains": (SET, "println!(\"{}\", hs.contains(&k))"),
    "set_remove": (SET, "hs.remove(&k)"),
    "set_union": (SET + "\nlet mut hu = HashSet<Key>()\nhu.insert(key(n, 1))", "hs.intersect_with(&hu)"),
    "set_difference": (SET + "\nlet mut hu = HashSet<Key>()\nhu.insert(key(n, 1))", "hs.difference_with(&hu)"),
    "set_subset": (SET + "\nlet mut hu = HashSet<Key>()\nhu.insert(key(n, 1))", "println!(\"{}\", hs.is_subset_of(&hu))"),
    "heap_push": (HEAP, "bh.push(key(n, 9))"),
    "heap_pop": (HEAP, "let _ = bh.pop()"),
    "hash": (KEYS, "println!(\"{}\", ks[0].hash() == 77)"),
    "hash_list": (KEYS, "println!(\"{}\", ks.hash() == 77)"),
    "format": (KEYS, "println!(\"{}\", ks[0])"),
    "format_text": (KEYS, "let t = format!(\"{}\", ks[0])\nprintln!(\"{}\", t)"),
    "format_generic": (KEYS, "println!(\"{}\", told(&ks[0]))"),
    "format_print": (KEYS, "print!(\"{} \", ks[0])"),
    "format_error": (KEYS, "eprint!(\"{}\", ks[0])"),
    "clone": (TWINS, "let c = ts[0].clone()\nprintln!(\"{}\", c.k)"),
    "clone_list": (TWINS, "let c = ts.clone()\nprintln!(\"{}\", c.len())"),
    "clone_tuple": ("let a = (twin(n, 1), 1)", "let c = a.clone()\nprintln!(\"{}\", c.1)"),
    "clone_optional": ("let a: Twin? = twin(n, 1)", "let c = a.clone()\nprintln!(\"{}\", c == none)"),
    "clone_box": ("let a = Box<Twin>(twin(n, 1))", "let c = a.clone()\nprintln!(\"{}\", c == null)"),
    "clone_array": ("let a = [twin(n, 1), twin(n, 2)]", "let c = a.clone()\nprintln!(\"{}\", c.len)"),
    "add": ("let a = sum(n, 1)", "println!(\"{}\", a + sum(n, 2))"),
    "neg": ("let a = sum(n, 1)", "println!(\"{}\", -a)"),
    "index": ("let a = sum(n, 1)", "println!(\"{}\", a[0])"),
    "for": ("", "for i in (Steps{ n: n.clone() }) { print!(\"{}\", i) }"),
    "for_filter": (KEYS, "for &e in ks.filter(fn(e) { return e.speak() > 0 }) { print!(\"{}\", e.k) }"),
    "closure_captured": ("", "println!(\"{}\", given(fn(x) { poke(n); return x }))"),
    "closure_kept": ("let f = fn(x: i32) -> i32 { poke(n); return x }", "println!(\"{}\", f(1))"),
    "retain_captured": ("let mut ns = List<i32>()\nfor i in 0..3 { ns.push(3 - i) }", "ns.retain(fn(a) { poke(n); return a > 1 })"),
    "trait": (KEYS, "println!(\"{}\", speaks(&ks[0]))"),
    "trait_kept": (KEYS + "\nlet s: &Speaks = &ks[0]", "println!(\"{}\", s.speak())"),
    "drop_clear": (DEAD, "ds.clear()"),
    "drop_pop": (DEAD, "let _ = ds.pop()"),
    "drop_truncate": (DEAD, "ds.truncate(1)"),
    "drop_remove": (DEAD, "let _ = ds.remove_at(0)"),
    "drop_remove_unused": (DEAD, "ds.remove_at(0)"),
    "drop_remove_range": (DEAD, "ds.remove_range(0, 2)"),
    "drop_swap_remove": (DEAD, "let _ = ds.swap_remove_at(0)"),
    "drop_retain": (DEAD, "ds.retain(fn(d) { return d.k > 1 })"),
    "drop_element": (DEAD, "ds[0] = Dies{ n: null, k: 1 }"),
    "drop_list": (DEAD, "ds = List<Dies>()"),
    "drop_resize": ("let mut os = List<Dies?>()\nos.push(dies(n, 1))", "os.resize(0)"),
    "drop_deque_pop": (DEQ, "let _ = dq.pop_front()"),
    "drop_deque_clear": (DEQ, "dq.clear()"),
    "drop_deque_truncate": (DEQ, "dq.truncate(1)"),
    "drop_deque_retain": (DEQ, "dq.retain(fn(d) { return d.k > 1 })"),
    "drop_map_insert": (DMAP, "dm.insert(1, Dies{ n: null, k: 1 })"),
    "drop_map_replace": (DMAP, "let _ = dm.replace(1, Dies{ n: null, k: 1 })"),
    "drop_map_remove": (DMAP, "let _ = dm.remove(&1)"),
    "drop_map_clear": (DMAP, "dm.clear()"),
    "drop_map_retain": (DMAP, "dm.retain(fn(_k, _v) { return false })"),
    "drop_map_get_or_insert": (DMAP, "dm.get_or_insert(1, dies(n, 3)).k += 1"),
    "drop_slot_remove": (SLOT, "let _ = sm.remove(s1)"),
    "drop_slot_clear": (SLOT, "sm.clear()"),
    "drop_slot_retain": (SLOT, "sm.retain(fn(_k, _v) { return false })"),
    "drop_optional": ("let mut a: Dies? = dies(n, 1)", "a = none"),
    "drop_take": ("let mut a: Dies? = dies(n, 1)", "let _ = take(&mut a)"),
    "drop_replace": ("let mut a = dies(n, 1)", "let _ = replace(&mut a, Dies{ n: null, k: 1 })"),
    "drop_box": ("let mut a = Box<Dies>(dies(n, 1))", "a = null"),
    "drop_rc": ("let mut a = Rc<Dies>(dies(n, 1))", "a = null"),
    "drop_scope": ("", "{\nlet d = dies(n, 1)\nprintln!(\"{}\", d.k)\n}"),
    "drop_if": ("", "if dies(n, 1).k == 1 { print!(\"x\") }"),
    "drop_while": ("let mut i = 0", "while dies(n, i).k < 2 { i += 1 }"),
    "drop_switch": ("", "switch dies(n, 1).k {\ncase 1 { print!(\"x\") }\n}"),
    "drop_switch_union": ("let mut u = Held::One{ d: dies(n, 1) }", "switch &u {\ncase One(&o) { print!(\"{}\", o.d.k) }\ncase Nothing {}\n}\nu = Held::Nothing{}"),
    "drop_argument": ("", "{\nprintln!(\"{}\", told(&dies(n, 1).k))\n}"),
    "drop_and": ("let yes = n != null", "println!(\"{}\", yes && dies(n, 1).k == 1)"),
    "drop_or": ("let a: i32? = none", "println!(\"{}\", a or dies(n, 1).k)"),
    "drop_in_a_loop": ("", "for i in 0..2 {\nlet d = dies(n, i)\nif d.k == 0 { continue }\nprint!(\"{}\", d.k)\n}"),
    "drop_defer": ("", "for i in 0..2 {\ndefer { let _ = dies(n, i) }\nprint!(\"{}\", i)\n}"),
    "drop_vars": ("let mut a = (dies(n, 1), 1)", "a = (Dies{ n: null, k: 1 }, 2)"),
}
# name: (takes the view and opens what it needs, reads it, closes); `w` is the value the handle is of.
VIEWS = {
    "element": ("let v = &w.xs[0]", "println!(\"{}\", v)", ""),
    "text": ("let v = w.text.as_str()", "println!(\"{}\", v)", ""),
    "slice": ("let v = w.xs[0..2]", "println!(\"{}\", v[1])", ""),
    "found": ("let v = w.m.get(&1) or return", "println!(\"{}\", v)", ""),
    "iterator": ("let mut v = w.xs.iter()", "println!(\"{}\", v.get())", ""),
    "boxed": ("let v = (w.b or return).name.as_str()", "println!(\"{}\", v)", ""),
    "walk": ("for &v in w.xs {", "println!(\"{}\", v)", "}"),
    "walk_map": ("for v in w.m {", "println!(\"{}\", v.1)", "}"),
    "some": ("if let &v = w.o {", "println!(\"{}\", v)", "}"),
    "deque": ("let v = w.d.front() or return", "println!(\"{}\", v)", ""),
    "in_a_list": ("let mut v = List<&str>()\nv.push(w.text.as_str())", "println!(\"{}\", v[0])", ""),
}
MANIFEST = "[module]\nname = \"handles\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n\n[build]\noutput = \"executable\"\n"
ENDED = {"DZ0407", "DZ0413", "DZ0414", "DZ0420", "DZ0432", "DZ0434"}


def case(op, view, without=False):
    before, run = OPS[op]
    run = "" if without else run
    open_, use, close = VIEWS[view]
    return "fn %s__%s(rc: &Rc<World>, n: &Weak<World>) {\n%s\nif let &w = rc {\n%s\n%s\n%s\n%s\n}\n}\n" % (
        op, view, before, open_, run, use, close)


def check(dz, at, names, without=False):
    """What `dz check` says inside each of `names`, or of it `without` the operation."""
    src = PRELUDE
    lines = {}
    for name in names:
        op, view = name.split("__")
        first = src.count("\n")
        src += case(op, view, without)
        lines[name] = (first, src.count("\n"))
    src += "\non start() {\nlet which = Process::args()\nlet a = Rc<World>(filled())\nlet n = Weak<World>(&a)\nlet name = if which.len() > 1 { which[1].as_str() } else { \"\" }\n"
    src += "".join("if name == \"%s\" { %s(&a, &n) }\n" % (n, n) for n in names) + "}\n"
    shutil.rmtree(at, ignore_errors=True)
    os.makedirs(os.path.join(at, "src"))
    open(os.path.join(at, "dazzle.toml"), "w").write(MANIFEST)
    open(os.path.join(at, "src", "main.dz"), "w", encoding="utf-8", newline="").write(src)
    r = subprocess.run([dz, "check", "--format=json", at], capture_output=True, text=True, encoding="utf-8")
    said = collections.defaultdict(set)
    for d in json.loads(r.stdout)["diagnostics"]:
        if d["severity"] != "error":
            continue
        of = [n for n, (a, b) in lines.items() if a < d["line"] <= b]
        said[of[0] if of else "elsewhere"].add((d["code"], "%s:%s: %s" % (d["line"], d["column"], d["message"])))
    return said


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("dz")
    p.add_argument("--only", default="")
    p.add_argument("--work", type=os.path.abspath, default="target/fuzz_handles")
    p.add_argument("--cc", default="clang")
    p.add_argument("--jobs", type=int, default=8)
    a = p.parse_args()
    a.dz = os.path.abspath(a.dz)
    names = ["%s__%s" % (o, v) for o in OPS if a.only in o for v in VIEWS]
    # Nothing but the operation may be what ends the view.
    alone = check(a.dz, a.work, names, without=True)
    for n, s in sorted(alone.items()):
        print("NOT A TEST, refused without the operation:", n, sorted(s)[0])
    said = check(a.dz, a.work, names)
    wrong = {n: {c for c in s if c[0] not in ENDED} for n, s in said.items()}
    wrong = {n: s for n, s in wrong.items() if s}
    for n, s in sorted(wrong.items())[:40]:
        print("NOT A TEST", n, sorted(s)[0])
    live = [n for n in names if not said.get(n)]
    said = check(a.dz, a.work, live)
    holes = clean = 0
    if live and not said:
        env = dict(os.environ, DZ_CC=a.cc, DZ_REGIONS="0", DZ_CFLAGS="-g -O1 -fsanitize=address")
        r = subprocess.run([a.dz, "build", a.work], capture_output=True, text=True, encoding="utf-8", env=env)
        exe = os.path.join(a.work, "build", "c", "bin", "handles" + (".exe" if os.name == "nt" else ""))
        if r.returncode or not os.path.exists(exe):
            sys.exit("does not build:\n" + (r.stdout + r.stderr)[-3000:])
        def run(n):
            r = subprocess.run([exe, n], capture_output=True, text=True, encoding="utf-8", errors="replace", env=env)
            return n, r.returncode, r.stdout + r.stderr
        with ThreadPoolExecutor(a.jobs) as pool:
            for n, code, out in pool.map(run, live):
                bad = "AddressSanitizer" in out
                holes += bad
                clean += not bad
                print("HOLE" if bad else "ran clean", n, "" if bad or not code else "exit %s" % code)
    print("%d cases: %d refused as they should be, %d accepted that read freed memory, %d accepted that ran clean, %d no test"
          % (len(names), len(names) - len(live) - len(wrong), holes, clean, len(wrong)))
    sys.exit(1 if holes or wrong or alone else 0)


if __name__ == "__main__":
    main()
