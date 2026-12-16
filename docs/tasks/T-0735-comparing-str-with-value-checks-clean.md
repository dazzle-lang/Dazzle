---
id: T-0735
title: "Comparing a (&str)? with a value checks clean and then fails to build: the C backend does not build it yet"
milestone: M22
status: open
kind: bug
area: codegen
---

Found 2026-12-16 by the cgltf binding's tests, `image.uri() == "planks.png"`, where
`Image::uri` returns `(&str)?`: `dz check` accepts it, and `dz build` (and `dz test`) stops at
`DZ0801`, "comparing Optional(Str): the C backend does not build this yet". The same
comparison against `none` builds, and so does `n == 3` on an `i32?`. A program the checker
accepts must build (invariant 5); this is the same kind of gap as T-0733. cgltf's test works
around it with `let uri = image.uri() or panic!(…)` first.

Reproduced on `master` at 0a15160d:

```dz
struct Image {
    pub m_uri: String
}

impl Image {
    pub fn uri(&self) -> (&str)? in self@* {
        if m_uri.len() == 0 {
            return none
        }
        return m_uri.as_str()
    }
}

fn main() {
    let im = Image{ m_uri: String("planks.png") }
    println!("{}", im.uri() == "planks.png")   // DZ0801 at build; checks clean
}
```

What it should do is the checker's rule for `T? == T` already: true when present and equal.
Whether a `(&str)?` against a `String`, a `const &str` or another `(&str)?` builds too should be
checked with it.

## Where the code is

| What | Where |
|---|---|
| The refusal | `crates/dz_c/src/lib.rs`, `Emitted::unsupported` (`DZ0801`); the comparison's lowering, found from the message "comparing" |
| The checker's rule for comparing an optional | `crates/dz_check/src/check.rs`, the `==` on `Ty::Optional` |
