//! What the C says: what is left out of it, what it calls and what it costs.

use super::*;

/// A command running `cl`, `DZ_CC`'s spelling of it: CI's msvc row sets `DZ_CC=cl` with no
/// Developer Prompt, so `cl.exe` is not on `PATH`, and `dz` finds it and the environment it
/// needs (`INCLUDE`, `LIB`) with `find-msvc-tools`; this does the same.
fn msvc_command(cl: &str) -> Command {
    #[cfg(windows)]
    if let Some(tool) = find_msvc_tools::find_tool(std::env::consts::ARCH, "cl.exe") {
        return tool.to_command();
    }
    Command::new(cl)
}

/// A release build by `cl` reads the control bytes of a map just made after the call that makes
/// them (T-1307). Toolsets 14.50 and 14.51 read them from before it, a null pointer, without what
/// `toolchain::msvc_cure` passes; a newer one that dies here needs it too.
#[cfg(windows)]
#[test]
fn a_map_just_made_is_read_right_by_cl_in_a_release_build() {
    if find_msvc_tools::find_tool(std::env::consts::ARCH, "cl.exe").is_none() {
        eprintln!("skipping: no Visual Studio");
        return;
    }
    let manifest = "[module]\nname = \"lost\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n";
    let dir = scratch("dz_cl_lost_pointer", manifest, LOST_POINTER);
    let out = Command::new(dz())
        .args(["run", "--backend", "c", dir.to_str().unwrap(), "--release", "--cc", "cl"])
        .env("DZ_CFLAGS", "/WX")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "1,1 end", "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(windows)]
const LOST_POINTER: &str = r#"struct Loud {
    pub id:   i32 = 777
    pub text: String
}

impl Drop for Loud {
    fn drop(&mut self) {}
}

fn made(n: i32) -> Loud {
    return Loud{ id: n, text: format!("the text of number {}, long enough for the heap", n) }
}

fn counts() -> HashMap<i32, i32> {
    let mut m: HashMap<i32, i32> = HashMap()
    return m
}

fn louds() -> HashMap<i32, Loud> {
    let mut m = HashMap<i32, Loud>()
    return m
}

fn one_if(b: bool) -> i32 {
    return if b { 1 } else { 0 }
}

fn go(_p: Loud) {
    let mut m = louds()
    m = HashMap()
    m.insert(3, made(2))
    print!("{},{} ", one_if([1, (counts().get(&0) or 2)] != [1, 1]), 1)
}

on start() {
    go(made(1))
    println!("end")
}
"#;

/// `for i in a..` counts up to its type's largest value and panics at the step past it,
/// where there is no next number: it does not wrap to `MIN` or `0` (spec §10.4, T-0051).
/// Signed and unsigned, debug and release.
#[test]
fn an_open_range_panics_past_its_largest_value() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let manifest = "[module]\nname = \"past_max\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n";
    for ty in ["i8", "u8"] {
        let source = format!(
            "on start() {{\n    for b in 125 as {ty}.. {{\n        println!(\"{{}}\", b)\n    }}\n}}\n"
        );
        let dir = scratch(&format!("dz_open_range_{ty}"), manifest, &source);
        for mode in [None, Some("--release")] {
            let mut cmd = Command::new(dz());
            cmd.args(["run", "--backend", "c", dir.to_str().unwrap()]);
            cmd.args(mode);
            let out = cmd.output().expect("failed to run dz");
            let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
            let stderr = String::from_utf8_lossy(&out.stderr);
            let max = if ty == "i8" { 127 } else { 255 };
            let counted: Vec<String> = (125..=max).map(|n: i32| n.to_string()).collect();
            assert!(!out.status.success(), "{ty} {mode:?}: expected a panic\n{stdout}{stderr}");
            assert_eq!(stdout.lines().collect::<Vec<_>>(), counted, "{ty} {mode:?}");
            assert!(
                stderr.contains("a range with no end counted past its type's largest value")
                    && stderr.contains("main.dz:2"),
                "{ty} {mode:?}: {stderr}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A formatting macro writes each argument with a direct `Format::format` call, through no
/// vtable — a pointer's through what it points at — and an argument that looks into a
/// temporary is written before the temporary is dropped (spec §12.9, D-0080). The first
/// is checked in the generated C++, where only the program's own file is looked at: `std`
/// still declares the trait object type.
#[test]
fn formatting_dispatches_statically_and_keeps_temporaries() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_static_format",
        "[module]\nname = \"statics\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "struct Loud {\n    pub label: String\n\n    pub fn text(&self) -> &str in self.label@text {\n        return self.label.as_str()\n    }\n}\n\nimpl Drop for Loud {\n    fn drop(&mut self) {\n        println!(\"drop {}\", self.label)\n    }\n}\n\nfn make(s: &str) -> Loud {\n    return Loud{ label: String(s) }\n}\n\non start() {\n    let n = 7\n    let p: ^i32 = &n\n    println!(\"{} {} {}\", make(\"a\").text(), make(\"b\").text(), p)\n}\n",
    );
    let out = Command::new(dz())
        .args(["run", "--backend", "c", dir.to_str().unwrap()])
        .output()
        .expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
    // Which temporary C++ drops first is its business; that both outlive the line is not.
    // `make`'s moved-from `Loud`s are dropped too, reset to an empty label (§6.4).
    let mut lines: Vec<&str> = stdout.lines().filter(|l| l.trim_end() != "drop").collect();
    assert_eq!(lines.first(), Some(&"a b 7"), "{stdout}");
    lines.sort_unstable();
    assert_eq!(lines, ["a b 7", "drop a", "drop b"], "{stdout}");
    let cpp = std::fs::read_to_string(dir.join("build/c/statics.c")).unwrap();
    assert!(!cpp.contains("Format__dyn"), "a formatting call went through a vtable:\n{cpp}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `if let` and `or` on an `Rc` take a guard, a strong `Rc` of their own, only where something
/// in the guard's block could replace the handle; elsewhere the handle's own count keeps the
/// value alive and no count changes (spec §14.5, T-0002). `tests/run/rc_guards` pins what the
/// program does either way; this pins which of its functions keep a guard, on the C, so the
/// guard cannot silently come back where nothing needs it, or go where something does.
#[test]
fn a_guard_is_left_out_only_where_nothing_replaces_the_handle() {
    let dir = copy_fixture("rc_guards", "dz_rc_guards_cpp");
    let out =
        Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let c = std::fs::read_to_string(dir.join("build/c/rc_guards.c")).unwrap();
    // A function's definition, from its signature's line to the brace that closes it.
    let body = |name: &str| -> &str {
        let open = c
            .lines()
            .find(|l| l.contains(&format!("rc_guards__{name}(")) && l.trim_end().ends_with('{'))
            .unwrap_or_else(|| panic!("no definition of `{name}` in\n{c}"));
        let start = c.find(open).unwrap();
        let end = c[start..].find("\n}\n").map_or(c.len(), |e| start + e);
        &c[start..end]
    };
    // A guard is a strong `Rc` of its own; without one, `_guard` points at the handle.
    let guarded = |name: &str| body(name).contains("__Nullable__guard(");
    for name in ["total", "widen", "width_of"] {
        assert!(!guarded(name), "`{name}` replaces no handle, yet takes a guard:\n{}", body(name));
        assert!(body(name).contains("* _guard = "), "`{name}`:\n{}", body(name));
    }
    for name in ["replaced", "sprite_replaced", "reset_by_a_call", "moved_out", "local_replaced"] {
        assert!(
            guarded(name),
            "`{name}` may replace its handle, yet takes no guard:\n{}",
            body(name)
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `#[inline]` puts a copy of a body in each file that calls it, `static`, where the call
/// can be inlined (spec §12.8, T-0153); a body without it is defined once. Pinned on the C,
/// since the program prints the same either way. (An associated constant, which the C++
/// output put in its header, is defined once: link-time optimisation inlines it.)
#[test]
fn an_inline_body_is_copied_into_each_file_that_calls_it() {
    let dir = scratch(
        "dz_inline_header",
        "[module]\nname = \"inl\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "#[inline]\nfn twice(x: i32) -> i32 {\n    return x * 2\n}\n\nfn thrice(x: i32) -> i32 {\n    return x * 3\n}\n\nstruct Box2 {\n    pub const SIDE: i32 = 2\n\n    #[inline]\n    pub fn area(&self) -> i32 {\n        return 4\n    }\n}\n\non start() {\n    println!(\"{} {} {}\", twice(1), thrice(1), Box2{}.area())\n}\n",
    );
    let out =
        Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let source = std::fs::read_to_string(dir.join("build/c/inl.c")).unwrap();
    assert!(source.contains("\nstatic DZ_INLINE int32_t inl__twice(int32_t x) {"), "{source}");
    assert!(source.contains("\nstatic DZ_INLINE int32_t inl_Box2__area("), "{source}");
    // Without the attribute, the body is defined once, for every file.
    assert!(source.contains("\nint32_t inl__thrice(int32_t x) {"), "{source}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// An instance of another module's generic keeps that module's `#[inline]`: `List<i32>` is
/// emitted by the program, `List::index` is written `#[inline]` in `std`, and its body is
/// copied into the program's file with the loop that calls it. Apart from the loop, clang
/// left a sum over a `List` unvectorized, eight times slower than the same sum over a slice
/// (T-0214). In an optimised build a constructor that only stores its parameters is copied
/// too, which `SliceIter`'s, started by every `for &x in list`, needs; and so is any small
/// function or method but `std`'s non-generic ones (T-0523), while a larger one stays out of
/// line.
#[test]
fn another_modules_inline_reaches_its_instances() {
    let dir = scratch(
        "dz_inline_instances",
        "[module]\nname = \"inst\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "struct Stored {\n    m_a: i32 = 0\n\n    pub Stored(a: i32) {\n        m_a = a\n    }\n\n    pub fn a(&self) -> i32 {\n        return m_a\n    }\n}\n\nstruct Doubled {\n    m_a: i32 = 0\n\n    pub Doubled(a: i32) {\n        m_a = a * 2\n    }\n\n    pub fn a(&self) -> i32 {\n        return m_a\n    }\n}\n\nfn sum(xs: &List<i32>) -> i32 {\n    let mut t = 0\n    for i in 0..xs.len() {\n        t += xs[i]\n    }\n    for &x in xs {\n        t += x\n    }\n    return t\n}\n\non start() {\n    let mut xs = List<i32>()\n    xs.push(3)\n    println!(\"{} {} {}\", sum(&xs), Stored(1).a(), Doubled(1).a())\n}\n",
    );
    let emit = |mode: &str| {
        let out = Command::new(dz())
            .args(["c", mode, dir.to_str().unwrap()])
            .output()
            .expect("failed to run dz");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let read = |name: &str| std::fs::read_to_string(dir.join("build/c").join(name)).unwrap();
        (read("inst.c"), read("inst.inst.c"))
    };

    let (source, instances) = emit("--debug");
    assert!(source.contains("\nstatic DZ_INLINE size_t std_List_1_i32__len("), "{source}");
    // A constructor that only stores its parameters is copied in an optimised build only.
    assert!(instances.contains("\nstd_SliceIter_1_i32 std_SliceIter_1_i32__new0("), "{instances}");
    assert!(source.contains("\ninst_Stored inst_Stored__new0(int32_t a) {"), "{source}");

    let (source, instances) = emit("--release");
    // Written `#[inline]`, so every call is inlined (D-0107): `DZ_INLINE`, always-inline.
    // A constructor that only stores its parameters is copied without the attribute, and
    // left to the C compiler.
    for body in [
        "\nstatic DZ_INLINE int32_t* std_List_1_i32__Index_usize__index(",
        "\nstatic DZ_INLINE size_t std_List_1_i32__len(",
        "\nstatic inline std_SliceIter_1_i32 std_SliceIter_1_i32__new0(",
        "\nstatic DZ_INLINE bool std_SliceIter_1_i32__Iterate__valid(",
        "\nstatic inline inst_Stored inst_Stored__new0(int32_t a) {",
    ] {
        assert!(source.contains(body), "not copied: {body}\n{source}");
    }
    assert!(!instances.contains("std_List_1_i32__Index_usize__index("), "{instances}");
    assert!(!instances.contains("std_SliceIter_1_i32__new0(sl_i32 slice) {"), "{instances}");
    // A small function or method, fewer than 40 expressions as written, is copied in an
    // optimised build and left to the C compiler (T-0523): a constructor that does more than
    // store, an instance's method, a function of the program's.
    for body in [
        "\nstatic inline inst_Doubled inst_Doubled__new0(int32_t a) {",
        "\nstatic inline void std_List_1_i32__grow_to(",
        "\nstatic inline int32_t inst__sum(",
    ] {
        assert!(source.contains(body), "not copied: {body}\n{source}");
    }
    // A method of the instance that is not small is still defined once, out of line; and so
    // is `std`'s own function that is not generic, small or not (`std::array_bytes`).
    assert!(instances.contains("\nvoid std_List_1_i32__move_to("), "{instances}");
    assert!(
        source.contains("\nsize_t std__array_bytes(size_t count, size_t size, dz_loc loc);"),
        "{source}"
    );
    assert!(
        !source.contains("std__array_bytes(size_t count, size_t size, dz_loc loc) {"),
        "{source}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// An iterator over a map asks once whether it is at an entry (T-1500), and nothing is read where it is
/// not: past the last, or where the map was cleared or grew since the iterator came there, which left
/// it reading memory given back (T-1510).
#[test]
fn a_map_iterator_reads_no_slot_without_an_entry() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let cases = [
        ("past", "    while it.valid() {\n        it.advance()\n    }\n"),
        ("cleared", "    map.clear()\n"),
        ("grown", "    map.clear()\n    map.reserve(4096)\n"),
        ("replaced", "    map = HashMap<i32, String>()\n"),
    ];
    for (name, change) in cases {
        for iter in ["iter", "iter_mut"] {
            let main = format!(
                "on start() {{\n    let mut map = HashMap<i32, String>()\n    \
                 map.insert(1, String(\"a text long enough to have memory of its own\"))\n    \
                 let mut it = map.{iter}()\n    println!(\"{{}}\", it.get().1)\n{change}    \
                 println!(\"unreached {{}}\", it.get().1)\n}}\n"
            );
            let dir = scratch(
                &format!("dz_map_{iter}_{name}"),
                "[module]\nname = \"walk\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
                &main,
            );
            for mode in ["--debug", "--release"] {
                let out = Command::new(dz())
                    .args(["run", "--backend", "c", dir.to_str().unwrap(), mode])
                    .output()
                    .expect("failed to run dz");
                let stderr = String::from_utf8_lossy(&out.stderr);
                let stdout = String::from_utf8_lossy(&out.stdout);
                assert!(!out.status.success(), "{iter} {name} {mode}: expected a panic\n{stderr}");
                assert!(stderr.contains("at no entry"), "{iter} {name} {mode}: {stderr}");
                assert!(stdout.starts_with("a text long"), "{iter} {name} {mode}: {stdout}");
                assert!(!stdout.contains("unreached"), "{iter} {name} {mode}: {stdout}");
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

/// Every index of a `List` in a loop is checked, whether or not the loop grows it: `dst` is
/// shorter than `src`, and the write past its end panics in every build, naming its line. (The C++ output
/// indexed such a loop's lists through slices taken before it, T-0215; the C output reaches
/// its speed without, and the check is `List`'s own.)
#[test]
fn a_viewed_list_is_still_bounds_checked() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_viewed_bounds",
        "[module]\nname = \"viewed\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "fn scale(dst: &mut List<i32>, src: &List<i32>) {\n    for i in 0..src.len() {\n        dst[i] = src[i] * 3\n    }\n}\n\nfn grow(xs: &mut List<i32>) kills xs@items {\n    let n = xs.len()\n    for i in 0..n {\n        xs.push(xs[i])\n    }\n}\n\non start() {\n    let mut src = List<i32>()\n    let mut dst = List<i32>()\n    for i in 0..3 {\n        src.push(i)\n        dst.push(0)\n    }\n    grow(&mut src)\n    scale(&mut dst, &src)\n    println!(\"unreached {}\", dst[0])\n}\n",
    );
    for mode in ["--debug", "--release"] {
        let out = Command::new(dz())
            .args(["run", "--backend", "c", dir.to_str().unwrap(), mode])
            .output()
            .expect("failed to run dz");
        let stderr = normalise(&String::from_utf8_lossy(&out.stderr));
        assert!(!out.status.success(), "{mode}: expected a panic\n{stderr}");
        assert!(
            stderr.contains("index 3 is out of bounds for a List of length 3"),
            "{mode}: {stderr}"
        );
        // At the caller's line, `dst[i] = …`, not at `List`'s check in `std` (invariant 5,
        // T-0576): the index operator takes the caller's `#location`.
        assert!(stderr.contains("at src/main.dz:3:9"), "{mode}: {stderr}");
        assert!(!String::from_utf8_lossy(&out.stdout).contains("unreached"), "{mode}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A field of a temporary is not a place (spec §12.9). When an earlier argument makes a
/// formatting call hoist its arguments into variables, `v.lerp(w, t).x` has to be hoisted
/// as its value: hoisted as an address it pointed into a `Vec3` that died with the
/// statement, which `tests/run/math` printed as garbage under g++ with optimisation on
/// Linux only. The emitted C is checked, since undefined behaviour need not show.
#[test]
fn a_field_of_a_temporary_is_hoisted_as_a_value() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_field_of_temporary",
        "[module]\nname = \"hoisted\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "on start() {\n    let x = Vec3{ x: 1, y: 0, z: 0 }\n    let y = Vec3{ x: 0, y: 1, z: 0 }\n    println!(\"{} {} {}\", x.distance(y) * x.distance(y), x.lerp(y, 0.5).x, x == y)\n}\n",
    );
    let out = Command::new(dz())
        .args(["run", "--backend", "c", "--release", dir.to_str().unwrap()])
        .output()
        .expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    // `sqrt(2)` squared in `f32` is 1.9999999, which `{}` writes in full (D-0101).
    assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "1.9999999 0.5 false");
    let c = std::fs::read_to_string(dir.join("build/c/hoisted.c")).unwrap();
    let hoisted = c.lines().find(|l| l.contains("= std_Vec3__lerp(")).expect("the lerp call");
    // Hoisted it is — the arguments before `x == y` are — into a local of the function,
    // which lives to the end of its block: the field's address is taken of that.
    assert!(hoisted.trim_start().starts_with("std_Vec3 t_"), "not held:\n{hoisted}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A module may be named after anything the runtime declares in `namespace dz` — `panic`,
/// `str`, `index` — since C++ refuses a namespace and a function of one name in one scope.
/// A module called `overflow` once failed to compile against the shim's `dz::overflow`.
#[test]
fn a_module_may_share_a_name_with_the_runtime() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_runtime_names",
        "[module]\nname = \"panic\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstr = { path = \"str\" }\n",
        "on start() {\n    println!(\"{}\", str::index(4))\n}\n",
    );
    std::fs::create_dir_all(dir.join("str/src")).unwrap();
    std::fs::write(
        dir.join("str/dazzle.toml"),
        "[module]\nname = \"str\"\nsources = [\"src/**/*.dz\"]\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("str/src/lib.dz"),
        "pub fn index(n: i32) -> i32 {\n    return n * 2\n}\n",
    )
    .unwrap();
    let out = Command::new(dz())
        .args(["run", "--backend", "c", dir.to_str().unwrap()])
        .output()
        .expect("run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "8");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A `switch` on a union with no `default` makes its last arm C's `default` (T-0222): the
/// checker proved the arms exhaustive, and testing the tag again gave the compiler a branch
/// that cannot be taken, 3% of `raytrace`'s time. An enum's switch keeps its last test,
/// since an enum from C can hold a value no variant names: that value reaches the default,
/// which panics (T-0379).
#[test]
fn a_union_switch_ends_in_else() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_switch_else",
        "[module]\nname = \"switching\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "union Shape {\n    Circle { r: f32 }\n    Square { side: f32 }\n    Tri { b: f32, h: f32 }\n}\n\nenum Dir {\n    Left\n    Right\n}\n\nfn area(s: &Shape) -> f32 {\n    switch s {\n        case Circle(&c) {\n            return c.r * c.r * 3\n        }\n        case Square(&q) {\n            return q.side * q.side\n        }\n        case Tri(&t) {\n            return t.b * t.h / 2\n        }\n    }\n}\n\nfn sign(d: Dir) -> i32 {\n    switch d {\n        case Left {\n            return -1\n        }\n        case Right {\n            return 1\n        }\n    }\n}\n\non start() {\n    println!(\"{} {} {}\", area(&Shape::Tri{ b: 2, h: 3 }), area(&Shape::Square{ side: 2 }), sign(Dir::Right))\n}\n",
    );
    let out =
        Command::new(dz()).args(["run", "--backend", "c", dir.to_str().unwrap()]).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(stdout.trim(), "3 4 1");
    let c = std::fs::read_to_string(dir.join("build/c/switching.c")).unwrap();
    let body = |name: &str| {
        let start = c
            .match_indices(&format!(" switching__{name}("))
            .map(|(i, _)| i)
            .find(|&i| c[i..].lines().next().is_some_and(|l| l.ends_with('{')))
            .expect(name);
        let end = c[start..].find("\n}\n").map_or(c.len(), |e| start + e);
        c[start..end].lines().filter(|l| !l.starts_with("#line")).collect::<Vec<_>>().join("\n")
    };
    let area = body("area");
    assert!(area.contains("    default:\n    case 2:"), "the last arm is the default:\n{area}");
    let sign = body("sign");
    let after = sign.split("default:").nth(1).unwrap_or("");
    let panics =
        after.trim_start().trim_start_matches('{').trim_start().starts_with("dz_panic_enum(");
    assert!(sign.contains("case 1:") && panics, "an enum's last arm is tested:\n{sign}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A location a function passes is a constant it declares once, at its top, and the
/// runtime's checks take it by reference, so a check stores nothing until it fails (T-0220).
/// The panic still names the line the check is on.
#[test]
fn a_checks_location_is_a_constant_of_its_function() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_location_constant",
        "[module]\nname = \"located\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "fn pick(xs: &[]i32, i: usize, d: i32) -> i32 {\n    return xs[i] / d + xs[i + 1] / d\n}\n\non start() {\n    let xs: [3]i32 = [10, 20, 30]\n    println!(\"{}\", pick(&xs, 0, 5))\n    println!(\"{}\", pick(&xs, 2, 5))\n}\n",
    );
    let out =
        Command::new(dz()).args(["run", "--backend", "c", dir.to_str().unwrap()]).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "the second pick reads past the end");
    assert_eq!(stdout.trim(), "6");
    assert!(stderr.contains("main.dz:2:"), "the panic names the line of the index:\n{stderr}");
    let c = std::fs::read_to_string(dir.join("build/c/located.c")).unwrap();
    let start = c.find("located__pick(sl_i32 xs, size_t i, int32_t d) {").unwrap();
    let pick = &c[start..start + c[start..].find("\n}\n").unwrap()];
    // Two indexes and two divisions, each division starting where its index does, the sum of them
    // all, which starts where the first does, and `i + 1`: three places, so three rows of the one
    // constant a debug build has for a function, each passed by its address (T-1640).
    let mut names: Vec<&str> = pick
        .match_indices("&dz_l_")
        .map(|(i, _)| &pick[i + 1..i + 1 + "dz_l_".len() + 16 + "[0]".len()])
        .collect();
    assert_eq!(names.len(), 6, "{pick}");
    names.sort();
    names.dedup();
    let table = names[0].strip_suffix("[0]").unwrap();
    assert_eq!(names, [0, 1, 2].map(|n| format!("{table}[{n}]")), "{pick}");
    assert!(c.contains(&format!("static const dz_SourceLocation {table}[] = {{ {{ ")), "{table}");
    // An optimised build has a constant for each.
    let out = Command::new(dz()).args(["c", "--release", dir.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let c = std::fs::read_to_string(dir.join("build/c/located.c")).unwrap();
    assert!(c.contains("static const dz_SourceLocation dz_l_"), "{c}");
    assert!(!c.contains("[] = { { dz_s_"), "{c}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A union whose payload owns memory is built in place, its tag and then each field, and a
/// moved-from one is left at its default, the first variant, so dropping it drops nothing
/// (T-0231, spec §6.4): `Held`'s default runs no code.
#[test]
fn a_moved_union_is_left_plain_and_a_variant_is_built_in_place() {
    let dir = scratch(
        "dz_union_moves",
        "[module]\nname = \"moves\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "union Tree {\n    Leaf { value: i32 }\n    Node { left: Box<Tree>, right: Box<Tree> }\n}\n\nstruct Noisy {\n    pub id: i32 = 0\n}\n\nimpl Drop for Noisy {\n    fn drop(&mut self) {\n        println!(\"drop {}\", id)\n    }\n}\n\nunion Held {\n    Empty {}\n    Full { n: Noisy }\n}\n\non start() {\n    let mut t = Tree::Leaf{ value: 1 }\n    t = Tree::Node{ left: Box<Tree>(t), right: Box<Tree>(Tree::Leaf{ value: 2 }) }\n    let h = Held::Full{ n: Noisy{ id: 3 } }\n    let g = h\n}\n",
    );
    let out = Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let c = std::fs::read_to_string(dir.join("build/c/moves.c")).unwrap();
    // Without the `#line` each statement of a line has (T-0739).
    let c: String =
        c.lines().filter(|l| !l.starts_with("#line ")).map(|l| format!("{l}\n")).collect();
    assert!(c.contains("    t_4.tag = 1;\n    t_4.u.v1.left = "), "built in place:\n{c}");
    assert!(c.contains("dz_reset__moves_Held(&h);"), "the moved-from union is reset:\n{c}");
    let reset = "void dz_reset__moves_Held(moves_Held* v) {\n    *v = dz_default__moves_Held();";
    assert!(c.contains(reset), "to its default:\n{c}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `#[inline]` inlines every call in an optimised build (spec §12.8, D-0107, r137): the body
/// is written `DZ_INLINE`, always-inline. Not in a debug build, which inlines nothing; and
/// not a function that can reach itself through calls to `#[inline]` ones, directly or
/// through another, which C cannot inline into itself and GCC refuses to force. Each
/// builds with both compilers, and runs.
#[test]
fn inline_forces_every_call_in_an_optimised_build() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_inline_always",
        "[module]\nname = \"inlined\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "#[inline]\npub fn twice(x: i64) -> i64 {\n    return x * 2\n}\n\n#[inline]\npub fn fact(n: i64) -> i64 {\n    if n <= 1 {\n        return 1\n    }\n    return n * fact(n - 1)\n}\n\n#[inline]\npub fn even(n: i64) -> bool {\n    if n == 0 {\n        return true\n    }\n    return odd(n - 1)\n}\n\n#[inline]\npub fn odd(n: i64) -> bool {\n    if n == 0 {\n        return false\n    }\n    return even(n - 1)\n}\n\non start() {\n    println!(\"{} {} {}\", twice(21), fact(5), even(10))\n}\n",
    );
    let compilers: Vec<&str> = ["clang", "gcc"]
        .into_iter()
        .filter(
            |c| matches!(Command::new(c).arg("--version").output(), Ok(o) if o.status.success()),
        )
        .collect();
    for cc in compilers {
        for mode in ["--release", "--debug"] {
            let out = Command::new(dz())
                .args(["run", "--backend", "c", mode, "--cc", cc, dir.to_str().unwrap()])
                .env_remove("DZ_CFLAGS")
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{cc} {mode}: {stderr}");
            assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "42 120 true");
            // `DZ_INLINE` is always-inline where the compiler optimises (`__OPTIMIZE__`), and
            // plain `inline` in a debug build, so the C is the same in both.
            // Where every function of the module is small, it is only in the files that name it.
            let read = |f: &str| std::fs::read_to_string(dir.join("build/c").join(f));
            let c = read("inlined.c").unwrap_or_default() + &read("dz_glue.c").unwrap();
            let forced = |f: &str| {
                c.contains(&format!("static DZ_INLINE int64_t inlined__{f}("))
                    || c.contains(&format!("static DZ_INLINE bool inlined__{f}("))
            };
            assert!(forced("twice"), "{cc} {mode}:\n{c}");
            for f in ["fact", "even", "odd"] {
                assert!(!forced(f), "{f} reaches itself ({cc} {mode}):\n{c}");
            }
        }
    }
    // `cl.exe` defines no `__OPTIMIZE__`, so an optimised build passes `/DDZ_OPTIMIZE`, which
    // makes `DZ_INLINE` `__forceinline` (T-0353). Where `DZ_CC` is `cl` (CI's msvc row): the
    // release build runs, warning-clean under `/WX`, and the C compiled as that build
    // compiles it leaves no call to `twice` in the listing, while `fact`, never forced, may.
    if let Some(cl) = c_compiler()
        .filter(|c| Path::new(c).file_stem().is_some_and(|s| s.eq_ignore_ascii_case("cl")))
    {
        let out = Command::new(dz())
            .args(["run", "--backend", "c", "--release", dir.to_str().unwrap()])
            .env("DZ_CFLAGS", "/WX")
            .output()
            .unwrap();
        assert!(out.status.success(), "cl --release: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "42 120 true");
        let listing = dir.join("listing");
        std::fs::create_dir_all(&listing).unwrap();
        // As above: a module of small functions has no file of its own.
        let has_own = dir.join("build/c/inlined.c").exists();
        let file = if has_own { "inlined" } else { "dz_glue" };
        let out = msvc_command(&cl)
            .args(["/nologo", "/c", "/std:c11", "/experimental:c11atomics", "/utf-8", "/O2"])
            .args(["/DDZ_OPTIMIZE", "/FAs"])
            .arg(format!("/Fa{}\\", listing.display()))
            .arg(format!("/Fo{}\\", listing.display()))
            .arg(dir.join(format!("build/c/{file}.c")))
            .output()
            .unwrap();
        assert!(out.status.success(), "cl /FAs: {}", String::from_utf8_lossy(&out.stdout));
        let asm = std::fs::read_to_string(listing.join(format!("{file}.asm"))).unwrap();
        assert!(asm.contains("inlined__fact"), "the listing is of the file with the program");
        let calls: Vec<&str> =
            asm.lines().filter(|l| l.contains("call") && l.contains("inlined__twice")).collect();
        assert!(calls.is_empty(), "`twice` is forced, yet called:\n{}", calls.join("\n"));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A function whose body can never return is `DZ_NORETURN` in C (T-0240): `List`'s failing
/// bounds check calls one, and without the attribute g++ assumed the call returned, having
/// changed any memory, after every check, 18% of `ecs`'s time. Not a function with a
/// `return` anywhere in it, or whose last statement can complete, where C would make the
/// attribute undefined behaviour. One with a result is too, but for msvc (T-0713).
#[test]
fn a_function_that_never_returns_is_noreturn() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_noreturn",
        "[module]\nname = \"failing\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "fn fail(i: usize) {\n    panic!(\"bad {}\", i)\n}\n\nfn spin() {\n    loop {\n        fail(1)\n    }\n}\n\nfn maybe(i: usize) {\n    if i > 5 {\n        return\n    }\n    panic!(\"small {}\", i)\n}\n\nfn checks(i: usize) -> usize {\n    if i > 3 {\n        fail(i)\n    }\n    return i\n}\n\nfn none_yet() -> i32 {\n    panic!(\"not yet\")\n}\n\non start() {\n    maybe(9)\n    println!(\"{}\", checks(2))\n    if checks(2) == 5 {\n        println!(\"{}\", none_yet())\n    }\n    if checks(3) == 4 {\n        spin()\n    }\n    fail(7)\n}\n",
    );
    let out =
        Command::new(dz()).args(["run", "--backend", "c", dir.to_str().unwrap()]).output().unwrap();
    let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "`fail(7)` panics");
    assert_eq!(stdout, "2");
    assert!(stderr.contains("bad 7"), "{stderr}");
    // A formatted panic is a function C does not know never returns, so each such body
    // ends saying it cannot be reached: without it, clang's `-Winvalid-noreturn`.
    for cc in warning_compilers() {
        assert_c_warning_clean(cc, &dir.join("build/c"));
    }
    let c = std::fs::read_to_string(dir.join("build/c/failing.c")).unwrap();
    for f in ["fail(size_t i)", "spin(void)"] {
        assert!(c.contains(&format!("DZ_NORETURN void failing__{f};")), "{f}:\n{c}");
        assert!(c.contains(&format!("DZ_NORETURN void failing__{f} {{")), "{f}:\n{c}");
    }
    for f in ["maybe(", "checks("] {
        assert!(!c.contains(&format!("DZ_NORETURN void failing__{f}")), "{f}:\n{c}");
        assert!(!c.contains(&format!("DZ_NORETURN size_t failing__{f}")), "{f}:\n{c}");
        assert!(!c.contains(&format!("DZ_NORETURN_VALUE size_t failing__{f}")), "{f}:\n{c}");
    }
    // One with a result says so in a spelling msvc leaves out, since it warns that a
    // `noreturn` function has a non-void type (C4646, T-0713).
    assert!(c.contains("DZ_NORETURN_VALUE int32_t failing__none_yet(void) {"), "{c}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a move leaves behind is never dropped (spec §6.4, §6.5; T-0231, T-0618): of `Noisy`,
/// whose `drop` prints, neither the local `n` moved into `push` nor `push`'s parameter moved
/// into the list; nor a `!->` result a value was taken out of, which no program names. A
/// failing call's result holds a default value, which the failing branch destroys: `Pre`'s
/// allocates, and nothing leaks; nor does a `continue` that leaves before the move.
#[test]
fn a_moved_out_value_leaves_no_husk_to_destroy() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_husks",
        "[module]\nname = \"husks\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        HUSKS_SRC,
    );
    let out = Command::new(dz())
        .args(["run", "--backend", "c", "--track-memory", dir.to_str().unwrap()])
        .output()
        .unwrap();
    let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(!stderr.contains("leak"), "{stderr}");
    assert_eq!(stdout, "3 2 a tag long enough to be on the heap\n1 0\nshelved 1\ndrop 5");
    let _ = std::fs::remove_dir_all(&dir);
}

const HUSKS_SRC: &str = "\
struct Rec {
    pub name: String
    pub tags: List<String>
}

struct Pre {
    pub text: String = String(\"a default long enough to be on the heap\")
}

struct Noisy {
    pub id: i32 = 0
}

impl Drop for Noisy {
    fn drop(&mut self) {
        println!(\"drop {}\", id)
    }
}

fn make(n: i32) !-> Rec {
    if n < 0 {
        return error(\"no record {}\", n)
    }
    let name = String(\"a name long enough to be on the heap\")
    let mut tags = List<String>()
    tags.push(String(\"a tag long enough to be on the heap\"))
    return Rec{ name: name, tags: tags }
}

fn make_pre(n: i32) !-> Pre {
    if n < 0 {
        return error(\"no pre {}\", n)
    }
    let s = String(\"a text long enough to be on the heap\")
    return Pre{ text: s }
}

fn make_noisy(id: i32) !-> Noisy {
    return Noisy{ id: id }
}

fn gather(n: i32) !-> List<Rec> {
    let mut out = List<Rec>()
    for i in 0..n {
        let r = make(i) or return
        out.push(r)
    }
    return out
}

fn collect_some(n: i32) !-> List<Rec> {
    let mut out = List<Rec>()
    for i in 0..n {
        let r = make(i) or return
        if i == 1 {
            continue
        }
        out.push(r)
    }
    return out
}

fn first_pre(n: i32) !-> usize {
    let p = make_pre(n) or return
    let mut kept = List<Pre>()
    kept.push(p)
    return kept.len()
}

fn shelve_noisy(shelf: &mut List<Noisy>) !-> void kills shelf@items {
    let n = make_noisy(5) or return
    shelf.push(n)
}

on start() {
    let all = gather(3) or unreachable
    let some = collect_some(3) or unreachable
    println!(\"{} {} {}\", all.len(), some.len(), all[2].tags[0])
    let a = first_pre(1) or 0
    let b = first_pre(-1) or 0
    println!(\"{} {}\", a, b)
    let mut shelf = List<Noisy>()
    shelve_noisy(&mut shelf) or unreachable
    println!(\"shelved {}\", shelf.len())
}
";

const SHARED_COUNTS_SRC: &str = r#"struct Texture {
    pub width: i32
}

struct Mesh {
    pub points: i32
}

/// Reached only through an `Rc<Scene>`'s value, whose handles a pass may clone.
struct Scene {
    pub mesh: Rc<Mesh>
}

/// Used on one thread only.
struct Icon {
    pub size: i32
}

struct Sprite {
    pub texture: Rc<Texture>
    pub x: i32
}

on start() {
    let tex = Rc<Texture>(Texture{ width: 4 })
    let mut sprites = List<Sprite>()
    for i in 0..4 {
        sprites.push(Sprite{ texture: tex.clone(), x: i })
    }
    let scene = Rc<Scene>(Scene{ mesh: Rc<Mesh>(Mesh{ points: 3 }) })
    let mut sums = List<i64>()
    for _ in 0..4 {
        sums.push(0)
    }
    parallel for k, &mut s in sums.indexed() {
        if let &t = sprites[k].texture {
            s = (t.width + sprites[k].x) as i64
        }
        if let &sc = scene {
            if let &m = sc.mesh {
                s += m.points as i64
            }
        }
    }
    let icon = Rc<Icon>(Icon{ size: 2 })
    let again = icon.clone()
    let size = if let &i = again { i.size } else { 0 }
    println!("{} {} {} {}", sums[0], sums[3], size, icon.count())
}
"#;

const SHARED_COUNTS_GENERIC_SRC: &str = r#"struct Icon {
    pub size: i32
}

/// What each pass is lent is a `T`, which may hold any `Rc`.
fn touch<T: Send>(xs: &mut List<T>) lends xs {
    parallel for &mut x in xs {
        blackbox(&mut x)
    }
}

on start() {
    let icon = Rc<Icon>(Icon{ size: 2 })
    let mut xs = List<i32>()
    xs.push(1)
    touch(&mut xs)
    let size = if let &i = icon { i.size } else { 0 }
    println!("{} {}", size, icon.count())
}
"#;

/// A condition made only of compile-time queries is decided per instance, and only the
/// branch it takes is in the C (spec §8.3, T-0630): `tests/run/folded_branches`' dead text is
/// nowhere in its build, and a comparison of `size`, the C compiler's to know, stays.
#[test]
fn a_branch_a_compile_time_query_rules_out_is_not_emitted() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let copy = copy_fixture("folded_branches", "dz_folded_branches");
    let out = Command::new(dz())
        .args(["build", "--backend", "c", copy.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let c: String = std::fs::read_dir(copy.join("build/c"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "c"))
        .map(|e| std::fs::read_to_string(e.path()).unwrap())
        .collect();
    assert!(!c.contains("never written"), "a dead branch was emitted");
    assert!(c.contains("written for a copyable type"));
    assert!(c.contains("sizeof(std_String) >"), "the size comparison is the C compiler's");
    let _ = std::fs::remove_dir_all(&copy);
}

/// An `Rc`'s counts are atomic only for a type whose values parallel code reaches (spec
/// §22.4, T-0278): through a pass's own reads, and through another `Rc`'s value, but not a
/// type used on one thread only. A generic body's pass reaching a type parameter makes every
/// count atomic, since what each instance holds is not worked out. Read from the C, where
/// each instance has only the branch its `counted_across_threads(T)` takes; ThreadSanitizer's run of
/// `tests/run/parallel_rc` is what shows the atomic ones are enough.
#[test]
fn rc_counts_are_atomic_only_for_what_parallel_code_reaches() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let manifest = |name: &str| {
        format!(
            "[module]\nname = \"{name}\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = {{ open = true }}\n"
        )
    };
    let atomic = |dir: &Path, module: &str, ty: &str| -> bool {
        let head = format!("bool std__rc_release__{module}_{ty}(size_t* count) {{");
        let c: String = std::fs::read_dir(dir.join("build/c"))
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "c"))
            .map(|e| std::fs::read_to_string(e.path()).unwrap())
            .collect();
        let at = c.find(&head).unwrap_or_else(|| panic!("no {head}"));
        // Only the branch the instance takes is emitted (spec §8.3, T-0630): the atomic
        // release, or the plain one.
        let body = &c[at..at + c[at..].find("\n}\n").unwrap_or_else(|| panic!("{ty}: no end"))];
        body.contains("rc_count_release")
    };
    let run = |name: &str, source: &str, expected: &str| -> PathBuf {
        let dir = scratch(&format!("dz_{name}"), &manifest(name), source);
        let out = Command::new(dz())
            .args(["run", "--backend", "c", dir.to_str().unwrap()])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{name}: {stderr}");
        assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), expected, "{name}");
        dir
    };

    let dir = run("shared_counts", SHARED_COUNTS_SRC, "7 10 2 2");
    for (ty, want) in [("Texture", true), ("Scene", true), ("Mesh", true), ("Icon", false)] {
        assert_eq!(atomic(&dir, "shared_counts", ty), want, "{ty}");
    }
    let _ = std::fs::remove_dir_all(&dir);

    let dir = run("shared_counts_generic", SHARED_COUNTS_GENERIC_SRC, "2 1");
    assert!(atomic(&dir, "shared_counts_generic", "Icon"), "a generic pass leaves Icon plain");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A by-value parameter the body moves on, on every path, is used where it is (T-0234):
/// the body's own binding, which fixes when a parameter drops under every ABI, cost a
/// second move of every element pushed to a `List`. Not one the body only reads or moves on
/// one path, which still drops at the body's end, nor one holding a `drop` of the program's
/// own, which would run on the emptied parameter at a time the ABI chooses
/// (`tests/run/discarded_move` holds that order).
#[test]
fn a_parameter_moved_on_is_used_in_place() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_param_in_place",
        "[module]\nname = \"shelving\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "struct Loud {\n    pub id:  i32\n    m_owned: own ^mut i32 = null\n\n    pub Loud(id: i32) {\n        self.id = id\n    }\n}\n\nimpl Drop for Loud {\n    fn drop(&mut self) {\n        println!(\"drop {}\", id)\n    }\n}\n\nfn shelve(name: String, shelf: &mut List<String>) kills shelf@items sends name to shelf {\n    shelf.push(name)\n}\n\nfn shelve_loud(l: Loud, shelf: &mut List<Loud>) kills shelf@items sends l to shelf {\n    shelf.push(l)\n}\n\nfn measure(name: String) -> usize {\n    return name.byte_len()\n}\n\nfn shelve_some(name: String, shelf: &mut List<String>, keep: bool) kills shelf@items sends name to shelf {\n    if keep {\n        shelf.push(name)\n    }\n}\n\non start() {\n    let mut shelf = List<String>()\n    shelve(String(\"a name long enough to be on the heap\"), &mut shelf)\n    shelve_some(String(\"another that is on the heap as well\"), &mut shelf, true)\n    shelve_some(String(\"and one dropped where it was passed\"), &mut shelf, false)\n    println!(\"{} {} {}\", shelf.len(), shelf[1], measure(String(\"four\")))\n    let mut loud = List<Loud>()\n    shelve_loud(Loud(7), &mut loud)\n    println!(\"shelved\")\n}\n",
    );
    let out = Command::new(dz())
        .args(["run", "--backend", "c", "--track-memory", dir.to_str().unwrap()])
        .output()
        .unwrap();
    let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(!stderr.contains("leak"), "{stderr}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.first(), Some(&"2 another that is on the heap as well 4"), "{stdout}");
    assert_eq!(lines.last(), Some(&"drop 7"), "{stdout}");
    let c = std::fs::read_to_string(dir.join("build/c/shelving.c")).unwrap();
    let body = |name: &str| {
        let start = c
            .match_indices(&format!(" shelving__{name}("))
            .map(|(i, _)| i)
            .find(|&i| c[i..].lines().next().is_some_and(|l| l.ends_with('{')))
            .expect(name);
        let end = c[start..].find("\n}\n").map_or(c.len(), |e| start + e);
        c[start..end].to_owned()
    };
    // Moved on in place: not reset, and not dropped at the end. Under `--track-memory` the
    // reset left out fills it with `0xDD` instead (T-0371), which is no use of it.
    let shelve = body("shelve");
    let used: Vec<&str> = shelve.lines().filter(|l| !l.contains("DZ_SCRUB")).collect();
    assert!(!used.iter().any(|l| l.contains("(&name")), "reset or dropped:\n{shelve}");
    for kept in ["measure", "shelve_some"] {
        let b = body(kept);
        assert!(b.contains("dz_drop__std_String(&name);"), "{kept} does not drop it:\n{b}");
    }
    let loud = body("shelve_loud");
    assert!(loud.contains("dz_drop__shelving_Loud(&l);"), "a drop that prints:\n{loud}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The program `tools/release.py smoke` builds with every packaged `dz` before a release is
/// published, held to the language as it is now. The smoke test runs only when a release
/// is cut, so a language change that breaks its program would otherwise be found by the
/// release itself, as v0.2.0's first run was: the program bound each `String` by value, a
/// copy since r135 (DZ0403).
#[test]
fn the_release_smoke_program_compiles() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let script = std::fs::read_to_string(repo_root().join("tools/release.py")).unwrap();
    // A Python triple-quoted string assigned to `name`, as the script writes it.
    let constant = |name: &str| -> String {
        let start = script.find(&format!("{name} = \"\"\"")).unwrap_or_else(|| panic!("no {name}"));
        let body = &script[start + name.len() + 6..];
        body[..body.find("\"\"\"").unwrap()].to_owned()
    };
    let dir = std::env::temp_dir().join(format!("dz_release_smoke_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("dazzle.toml"), constant("HELLO_TOML")).unwrap();
    std::fs::write(dir.join("src/main.dz"), constant("HELLO_DZ")).unwrap();
    let out =
        Command::new(dz()).args(["run", "--backend", "c", dir.to_str().unwrap()]).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout.contains("hello from Dazzle"),
        "the release smoke program failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A module whose name is one of `dz`'s own build directories still builds and benches
/// (spec §16.1).
///
/// The executable used to sit directly in `build/`, beside the `cpp/`, `obj/`, `test/` and
/// `bench/` directories — so a module named `bench` produced `build/bench`, a *file*, which
/// is exactly the directory `dz bench` then wanted. It failed with "Not a directory".
/// Windows never showed it, because there the file is `bench.exe`; every other platform did.
/// The executable now lives in `build/bin/`, leaving `build/` to directories alone.
#[test]
fn a_module_named_after_a_build_directory_does_not_collide() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let src = "#[bench]\nfn measured() {\n    blackbox(1)\n}\n\n\
               #[test]\nfn checked() {}\n\n\
               on start() {\n    println!(\"ok\")\n}\n";
    // And modules named after what the runtime shim declares, which once collided with it
    // in `namespace dz` (T-0034); the shim is in `dz::rt` now, and a module `rt` is renamed.
    for name in ["bench", "test", "cpp", "bin", "obj", "index", "len", "str", "panic", "rt"] {
        let dir = scratch(
            &format!("dz_collide_{name}"),
            &format!("[module]\nname = \"{name}\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = {{ open = true }}\n"),
            src,
        );
        // Build first, so the executable exists where a harness directory would go.
        for args in [
            vec!["build", dir.to_str().unwrap()],
            vec!["bench", dir.to_str().unwrap()],
            vec!["test", dir.to_str().unwrap()],
        ] {
            let out = Command::new(dz()).args(&args).output().expect("failed to run dz");
            assert!(
                out.status.success(),
                "module named `{name}`: `dz {}` failed\n{}{}",
                args[0],
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
}

/// A float literal beside an `f32`, in an array with no annotation or an `if` arm, is an
/// `f32` in the C, a call beside it putting it in a local or not (spec §5.3, T-0739): it was a
/// `double`, `double t_2 = -1.0;`, which MSVC's `/WX` refuses to narrow into the array. And
/// every C statement a line becomes is on that line to a C compiler: the array, the third
/// statement under one `#line`, was reported two lines down, on the `print!`.
#[test]
fn a_float_literal_beside_an_f32_is_an_f32_on_its_own_line() {
    let source = "on start() {\n    let x: f32 = 0.5\n    let a = [x.cos(), -1.0]\n    let b = [-1.0, x.cos()]\n    let c = [x.cos(), 1.0, 2.0 * 3.0]\n    let d = [x, -1.0, x]\n    let e = if x > 0.0 { x.cos() } else { -1.0 }\n    print!(\"{} {} {} {} {}\\n\", a[1], b[0], c[2], d[1], e)\n}\n";
    let dir = scratch(
        "dz_f32_literals",
        "[module]\nname = \"literals\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n\n[build]\noutput = \"executable\"\n",
        source,
    );
    let out =
        Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let c = std::fs::read_to_string(dir.join("build/c/literals.c")).expect("generated C");
    let lines: Vec<&str> = c.lines().collect();
    let start =
        lines.iter().position(|l| l.contains("literals__on_0estart(void) {")).expect("main");
    let end = start + lines[start..].iter().position(|l| *l == "}").expect("main's end");
    let main = &lines[start..=end];
    let text = main.join("\n");
    assert!(!text.contains("double") && !text.contains("1.0,") && !text.contains("1.0;"), "{text}");
    for want in ["float t_2 = -1.0f;", "-1.0f, x }", "= 2.0f * 3.0f;", "e = -1.0f;"] {
        assert!(text.contains(want), "no `{want}` in:\n{text}");
    }
    // Each statement is where a C compiler places it: the last `#line`'s line, but for
    // what sets the trace frame's line for the next statement, before that one's `#line`.
    let mut at: Option<(usize, usize)> = None;
    for (i, l) in main.iter().enumerate() {
        if let Some(rest) = l.strip_prefix("#line ") {
            let n = rest.split(' ').next().unwrap().parse().unwrap();
            at = Some((n, i));
            continue;
        }
        let t = l.trim();
        let statement = t.ends_with(';') && !t.starts_with("dz_tf.line = ");
        if let (true, Some((n, from))) = (statement, at) {
            let placed = n + (i - from - 1);
            let line = source.lines().nth(n - 1).unwrap();
            assert_eq!(
                placed,
                n,
                "`{t}`, from `{}`, is placed on line {placed}:\n{text}",
                line.trim()
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_build_takes_away_c_left_behind_by_a_module_that_is_gone() {
    // T-0087 — `build/c/` keeps the `.c` of a module that has since been renamed or
    // removed. Compiling it fails against a runtime it was not generated for, so a build
    // compiles only what it emitted, and takes the rest of the C away with its object, so
    // the folder holds this program's C; a file that is not C is left where it is.
    if c_compiler().is_none() {
        return;
    }
    let dir = copy_fixture("hello", "dz_stale_c");
    let c = dir.join("build/c");
    std::fs::create_dir_all(&c).unwrap();
    let stale = c.join("removed_module.c");
    std::fs::write(&stale, "#error this module no longer exists\n").unwrap();
    let notes = c.join("notes.txt");
    std::fs::write(&notes, "mine\n").unwrap();
    let out = Command::new(dz())
        .args(["run", "--backend", "c", dir.to_str().unwrap()])
        .output()
        .expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "Hello, world!");
    assert!(!stale.exists(), "the C of a module that is gone was left");
    assert!(notes.exists(), "a file that is not C was deleted");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_instance_has_only_the_methods_the_program_calls() {
    // T-0199 — an instance's file defines only the methods something calls: called
    // directly, or from a method that is. (A `virtual` method is defined where a table of
    // them is built, and nothing here builds `Cell<i32>`'s.)
    const CELL: &str = "\
pub struct Cell<T: Clone> {
    pub value: T

    pub fn get(&self) -> T {
        return self.inner()
    }

    fn inner(&self) -> T {
        return self.value.clone()
    }

    pub fn unused(&self) -> T {
        return self.value.clone()
    }

    pub virtual fn describe(&self) -> i32 {
        return 7
    }
}
";
    const MAIN: &str = "\
on start() {
    let c = Cell<i32>{ value: 5 }
    println!(\"{}\", c.get())
}
";
    let manifest = "[module]\nname = \"t\"\nsources = [\"src/**/*.dz\"]\n\n\
                    [dependencies]\nstd = { open = true }\n";
    let dir = scratch("dz_called_methods", manifest, MAIN);
    std::fs::write(dir.join("src/cell.dz"), CELL).unwrap();
    let out = Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let read = |name: &str| std::fs::read_to_string(dir.join("build/c").join(name)).unwrap();
    let (own, instances) = (read("t.c"), read("t.inst.c"));
    for called in ["get", "inner"] {
        let def = format!("\nint32_t t_Cell_1_i32__{called}(t_Cell_1_i32* self) {{");
        assert!(instances.contains(&def), "`{called}` is defined\n{instances}");
    }
    assert!(!own.contains("unused("), "a method nothing calls is not declared\n{own}");
    assert!(!instances.contains("unused("), "nor defined\n{instances}");

    if c_compiler().is_some() {
        let out = Command::new(dz())
            .args(["run", "--backend", "c", dir.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "5");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_body_edit_leaves_the_instance_file_unchanged() {
    // T-0191 — the bodies of the generic instances a module is the first to need are a file
    // of their own, `<module>.inst.c`, so an edit to one of the module's own bodies leaves
    // it byte for byte as it was and its object is not compiled again. The edit below adds a
    // temporary to `main`, emitted before the instances: numbered on from the module's own
    // code, the instance's temporary would be renamed by it.
    const PAIR: &str = "\
struct Pair<A: Clone> {
    pub first: A

    pub fn repeat(&self, n: i32) -> i32 {
        let mut count = 0
        for _ in 0..n {
            count += 1
        }
        return count
    }
}
";
    const BEFORE: &str = "\
on start() {
    let p = Pair<i32>{ first: 1 }
    println!(\"{}\", p.repeat(3))
}
";
    const AFTER: &str = "\
on start() {
    for _ in 0..2 {
        println!(\"again\")
    }
    let p = Pair<i32>{ first: 1 }
    println!(\"{}\", p.repeat(3))
}
";
    let manifest = "[module]\nname = \"t\"\nsources = [\"src/**/*.dz\"]\n\n\
                    [dependencies]\nstd = { open = true }\n";
    let dir = scratch("dz_instance_file", manifest, BEFORE);
    std::fs::write(dir.join("src/pair.dz"), PAIR).unwrap();
    let generate = || {
        let out = Command::new(dz())
            .args(["c", dir.to_str().unwrap()])
            .output()
            .expect("failed to run dz");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let read = |name: &str| std::fs::read_to_string(dir.join("build/c").join(name)).unwrap();
        (read("t.c"), read("t.inst.c"))
    };
    let (own, instances) = generate();
    let definition = "t_Pair_1_i32__repeat(DZ_UNUSED t_Pair_1_i32* self, int32_t n) {";
    assert!(instances.contains(definition), "the instance's body is in its file\n{instances}");
    assert!(!own.contains(definition), "the module's own file has no instance body\n{own}");

    std::fs::write(dir.join("src/main.dz"), AFTER).unwrap();
    let (edited, after) = generate();
    assert_ne!(own, edited, "the edit changes the module's own file");
    assert_eq!(instances, after, "a body edit must leave the instance file as it was");

    // Two objects, one program.
    if c_compiler().is_some() {
        let out = Command::new(dz())
            .args(["run", "--backend", "c", dir.to_str().unwrap()])
            .output()
            .expect("failed to run dz");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "again\nagain\n3");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Write a throwaway project and return its directory.
/// `type_info` decides what the table holds (spec §13.2): with `"none"` a reflection call
/// is an error; with `"all"` every declared type is described, a generic instance and an
/// imported header's type among what that reaches, and the table still compiles
/// warning-clean on both compilers (invariant 7).
#[test]
fn type_info_none_refuses_reflection_and_all_describes_everything() {
    let source = "struct Probe {\n    pub a: i32 = 0\n    pub bytes: List<u8>\n}\n\n\
                  struct Holder<T> {\n    pub item: T\n}\n\n\
                  union Shape {\n    Circle { radius: f32 }\n    Dot {}\n}\n\n\
                  on start() {\n    println!(\"{}\", typeof<Probe>().name())\n    \
                  let h = Holder<List<u8>>{ item: List<u8>() }\n    println!(\"{}\", h.item.len())\n    \
                  let s = Shape::Dot{}\n    let _ = s\n}\n";
    let none = scratch(
        "dz_type_info_none",
        "[module]\nname = \"n\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n\n[build]\ntype_info = \"none\"\n",
        source,
    );
    let out = Command::new(dz()).args(["check", none.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && stderr.contains("DZ0555"), "{stderr}");
    let _ = std::fs::remove_dir_all(&none);

    let all = scratch(
        "dz_type_info_all",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n\n[build]\ntype_info = \"all\"\n",
        source,
    );
    let out = Command::new(dz()).args(["c", all.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    // The table is in the glue the program's files share.
    let table = all.join("build/c/dz_glue.c");
    let text = std::fs::read_to_string(&table).expect("the table is written");
    // Every declared type is in it, `Shape` included though nothing names it.
    for name in ["\"Probe\"", "\"Shape\"", "\"List<u8>\"", "\"TypeRow\""] {
        assert!(text.contains(name), "`{name}` missing from the table");
    }
    for cc in ["clang", "gcc"] {
        let Ok(out) = Command::new(cc)
            .args(["-std=c11", "-Wall", "-Wextra", "-fsyntax-only"])
            .arg(&table)
            .output()
        else {
            continue;
        };
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success() && stderr.trim().is_empty(), "{cc}: {stderr}");
    }
    let _ = std::fs::remove_dir_all(&all);
}

/// A program's own `List<T>` is not the generic `std`'s instances are of (spec §13.1, T-0299),
/// and a `Type` nothing gave a type to links, with no table to read, and panics when asked.
#[test]
fn a_type_knows_its_generic_and_a_default_one_names_none() {
    let manifest = "[module]\nname = \"g\"\nsources = [\"src/**/*.dz\"]\n\n\
                    [dependencies]\nstd = { open = true }\n";
    let own = scratch(
        "dz_type_own_list",
        manifest,
        "struct List<T> {\n    pub top: T\n}\n\non start() {\n    \
         let mine = typeof<List<i32>>()\n    \
         println!(\"{} {}\", mine.generic_type() == typeof<std::List>(), \
         mine.generic_type() == typeof<List>())\n}\n",
    );
    let unset = scratch(
        "dz_type_unset",
        manifest,
        "on start() {\n    let t: Type\n    println!(\"{}\", t.name())\n}\n",
    );
    if !["clang++", "g++"]
        .iter()
        .any(|c| matches!(Command::new(c).arg("--version").output(), Ok(o) if o.status.success()))
    {
        return;
    }
    let out =
        Command::new(dz()).args(["run", "--backend", "c", own.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "false true");
    let out = Command::new(dz())
        .args(["run", "--backend", "c", unset.to_str().unwrap()])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && stderr.contains("names no type"), "{stderr}");
    let _ = std::fs::remove_dir_all(&own);
    let _ = std::fs::remove_dir_all(&unset);
}

#[test]
fn the_access_helpers_cost_nothing_in_the_generated_code() {
    // Every `xs[i]` goes through `dz_index`, and every `xs[lo..hi]` through
    // `dz_check_range`. They are always-inline so that they do not survive into the object
    // code, at -O0 too, because a game has to stay playable in a debug build. This test
    // fails if that guarantee is ever lost. Inlined at every call, a `static` function is
    // not emitted at all, so the assembly must not name either; only the cold
    // `dz_panic_bounds` stays a call. Whatever the instruction is called (`call`, `bl`),
    // a name in the assembly is a call or a definition, and both mean it was not inlined.
    let Some(cc) = ["clang", "gcc"]
        .iter()
        .find(|c| matches!(Command::new(c).arg("--version").output(), Ok(o) if o.status.success()))
    else {
        return;
    };

    let dir = scratch(
        "dz_zero_overhead",
        "[module]\nname = \"perf\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "fn sum(xs: &[]i32) -> i32 {\n    let mut total = 0\n    for i in 0..xs.len {\n        \
         total += xs[i]\n    }\n    return total\n}\n\non start() {\n    println!(\"{}\", 0)\n}\n",
    );
    let out = Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let c = std::fs::read_to_string(dir.join("build/c/perf.c")).unwrap();
    // Without a call to inline, the test would hold nothing.
    assert!(c.contains("dz_index("), "the index is no longer checked through `dz_index`:\n{c}");

    for opt in ["-O0", "-O2"] {
        let asm = dir.join(format!("perf{opt}.s"));
        let out = Command::new(cc)
            .args(["-std=c11", "-fno-strict-aliasing", opt, "-S"])
            .arg(dir.join("build/c/perf.c"))
            .arg("-o")
            .arg(&asm)
            .output()
            .expect("failed to run the C compiler");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));

        let text = std::fs::read_to_string(&asm).unwrap();
        let leaked: Vec<&str> = text
            .lines()
            .filter(|l| l.contains("dz_index") || l.contains("dz_check_range"))
            .collect();
        assert!(
            leaked.is_empty(),
            "access helpers were not inlined at {opt} under {cc}:\n{}",
            leaked.join("\n")
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
