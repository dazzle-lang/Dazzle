---
id: T-0358
title: C++ operators as Dazzle's operator traits
milestone: M7b
status: open
kind: feature
area: interop
where: `crates/dz_cppimport/src/clang.rs` (`collect_methods`, `function`); the checker's trait impls; `crates/dz_c/src/wrap.rs`
---

**What is missing.** Probed 2026-12-05 with ImGui-style and Jolt-style math types:

```cpp
struct Vec2 {
    float x, y;
    Vec2 operator+(const Vec2& o) const;
    bool operator==(const Vec2& o) const;
};
```

`a + b` and `a == b` on two `pr::Vec2` are DZ0531, "`+` cannot be applied to `Vec2`". The
help suggests implementing `Add`, but a program cannot do that for an imported type outside
the module that carries the recipe (§15.2). The importer drops every member named
`operator…` with a bare `continue`, and records no reason. Jolt's `Vec3`, `Quat` and
`Mat44` are used almost entirely through operators. ImGui's `ImVec2` has them when built
with `IMGUI_DEFINE_MATH_OPERATORS`.

**The mapping**, onto spec §11.2's traits:

| C++ | Dazzle |
|---|---|
| `operator+ - * / %` (member, or free with the class first) | `Add`, `Sub`, `Mul`, `Div`, `Rem`, `Rhs` the parameter's type, `Output` the result's |
| unary `operator-` | `Neg` |
| `operator+= -= *= /=` | `AddAssign` and its siblings (§11.2) |
| `operator==` | `Eq`, when its parameter is the class itself |
| `operator<` with `operator==` | `Ord`, its `cmp` made from the two |
| `operator[]` returning `T&`, and `const T&` | `IndexMut` and `Index` |
| `operator!=`, `<=`, `>`, `>=` | nothing: Dazzle derives them from `Eq` and `Ord` |
| `operator()`, conversion operators, `operator=`, `<<`, `->`, `new`, `delete` | left out, each with its reason (T-0015) |

Several overloads of one operator become one `impl` each, which §11.2 allows ("a type may
implement one operator trait at several arguments"). An operator whose types do not cross is
left out like any function.

## Where the code is

| What | Where |
|---|---|
| Member operators dropped | `collect_methods` in `crates/dz_cppimport/src/clang.rs`, "An operator is spelled `operator+`" |
| Free functions | `Walker::function` in the same file; a free `operator+` arrives there |
| A header's declarations as the checker's items | `crates/dz_check/src/lib.rs`, the `DeclKind` arms near line 1931 |
| How an operator on a struct is checked | the operator-trait lookup that reports DZ0531 in `crates/dz_check/src/check.rs` |
| The wrapper | `Gen::callable` in `crates/dz_c/src/wrap.rs`: an operator's wrapper is an ordinary function calling `a + b` |

**What to build.** Import each mappable operator as a method with a reserved name, such as
`Method { name: "operator+", … }`, and an `Operator` tag. The checker gives the class an
implementation of the trait whose method calls it. The wrapper is
`Vec2 dz_w_pr_Vec2_add(const Vec2* a, const Vec2* b) { return *a + *b; }`. The checker
already treats an implementation of `Add` as making `+` legal, so no operator lowering
changes.

**Done when** `tests/run/cppinterop` adds two imported vectors with `+`, compares them
with `==` and `!=`, indexes an imported array class with `[]` for reading and writing, and
uses `+=`. `dz api` lists the traits the class implements, and an `operator()` is in the
left-out list.
