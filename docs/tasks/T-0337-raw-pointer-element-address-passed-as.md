---
id: T-0337
title: A raw pointer's element address passed as a pointer argument emits the element
milestone: none
status: done
kind: bug
area: codegen
---

Found while writing T-0201's tests. `unsafe { &mut p[i] }`, where `p` is a `^mut u8`, checks
as a `^mut u8`, but passed straight to a function taking one, the C++ passes the element
(`uint8_t`) rather than its address, and the C++ compiler rejects it (`DZ0803`, "no matching
function for call"). Bound first with a type, `let q: ^mut u8 = unsafe { &mut p[i] }`, as
`ScopeArena` writes it, it compiles. A C++ error in generated code is a compiler bug
(invariant 7). The smallest program:

```dz
fn first(p: ^mut u8) -> u8 {
    return unsafe { p[0] }
}

fn main() {
    let mut arena = ScopeArena{}
    let b = arena.alloc(16, 8)
    unsafe {
        b[4] = 9
    }
    println!("{}", first(unsafe { &mut b[4] }))
}
```

**Where the code is.** Not yet looked for: the emission of an `unsafe` block's value as an
argument in `dz_cpp` (`crates/dz_cpp/src/lib.rs`), where a block's value that is an address
of an element seems to lose its `&`. Done means the program above prints `9`, as a case in
`tests/run/`.

**Done (2026-12-05), with the C++ output (T-0342).** The C output passes the address, and
the program above prints `9`; it is a case in `tests/run/former_cpp_errors`.
