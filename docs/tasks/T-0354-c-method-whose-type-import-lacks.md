---
id: T-0354
title: A C++ method whose type the import lacks is kept, and fails as DZ0801
milestone: M7b
status: done
kind: bug
area: interop
where: `crates/dz_cppimport/src/clang.rs`, `drop_dangling`
---

**What is wrong.** Found 2026-12-05 by probing C++ import through the C output. A method of
an imported class may use a type the import does not have. The probe had two kinds: a
standard library type, and a class nested in another:

```cpp
class Buffer {
public:
    struct Stats { int reads; int writes; };
    Stats stats() const;
};
class Named {
public:
    const std::string& name() const;
    void rename(const std::string& n);
};
```

The importer keeps the method, with a type that names nothing. `dz api lib::Buffer` lists
`fn stats() -> {unknown}`. A program that calls it, or only constructs the class, gets
three errors from the C output. They carry no span and print the compiler's own names:

```
error[DZ0801]: the type Error: the C backend does not build this yet
error[DZ0801]: a call of Buffer, whose C++ declaration has a type no wrapper passes yet (T-0352): ...
error[DZ0801]: an expression the checker refused: the C backend does not build this yet
```

**Why.** `drop_dangling` takes away a free function that names a type the import did not
bring, and records why in `Header::skipped`. It also removes such a field, but records
nothing. It never looks at a class's `methods`. A function's parameters and result go
through `map_type`, and a type that is not known yet becomes `CType::Named`, not
`Unsupported`. So such a method passes `collect_methods`, and nothing after it removes the
method.

## Where the code is

| What | Where |
|---|---|
| Pruning what names a missing type | `drop_dangling` in `crates/dz_cppimport/src/clang.rs` (its `retain_mut` over `self.decls`) |
| Methods collected | `collect_methods` in the same file |
| The struct's methods as the checker sees them | `crates/dz_check/src/lib.rs`, the `DeclKind::Struct { … methods … }` arm near line 1931 |
| The DZ0801 the C output reports | `crates/dz_c/src/lower.rs`, "whose C++ declaration has a type no wrapper passes yet" |

**The fix.** In `drop_dangling`, give `DeclKind::Struct` the treatment `DeclKind::Fn` gets.
Remove each method whose parameters or result name a missing type, and push a `Skipped`
for it: `Buffer::stats`, "it uses `pr::Buffer::Stats`, which was not imported". Do the same
for each field it removes, which it removes today without a record. The loop already runs
until nothing changes, so a removal that makes another dangle is caught.

**Done when**
- A test in `crates/dz_cppimport` imports the header above. `Buffer::stats`,
  `Named::name` and `Named::rename` are absent from the class and present in `skipped`
  with their reasons, and so is a field whose type was not imported.
- A program that only constructs `Buffer` and `Named` builds and runs: a `tests/run` case,
  or a row in `tests/run/cppinterop`.
- A program that calls `stats()` gets DZ0520 at the call, not DZ0801. Its reason comes
  with T-0015.
- When T-0360 imports nested types, `stats()` stays and is callable. This task only keeps
  the import honest until then.

**Done (2026-12-05).** `drop_dangling` now removes such a method as it removes a free
function, and records each removed method and field in `Header::skipped`, as
`Buffer::stats` and `Buffer.last`. Tested by
`a_member_using_a_type_the_import_lacks_is_left_out_with_its_reason` in
`crates/dz_cppimport/tests/import.rs`, and by `tests/run/cppinterop`'s `Tally`. Its nested
`Stats` makes `stats()` and `last` left out, and the class is still built and used.
Calling `stats()` is now DZ0520 at the call. The reason it gives comes with T-0015.
