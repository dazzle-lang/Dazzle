---
id: T-0365
title: C++ member function templates through [cpp.instantiate]
milestone: M7b
status: done
kind: feature
area: interop
---

**Done (2026-12-05, r199).** A key naming a member function template's instance imports it
as a method of the class, with the class's receiver rules, or an associated function when
the template is `static`. The instantiation file takes its address, `static auto const
__dz_mfn_K = &pr::Bag::get<int>;`, and the method is read from the `CXXMethod` that refers
to; `Method::cpp_name` holds the instance's spelling, `get<int>`, which the wrapper calls.
A template with no instance named is left out with the reason. A derived class does not
take its base's instances (inheritance is read before the instantiations).

**Split from T-0361 (2026-12-05)**, which built free function templates. A function
template declared inside a class, `template <class T> T get(int i) const;`, was not
imported, and nothing said so: `collect_methods` passed over a `CXCursor_FunctionTemplate`
child.

**What to build.** A key naming one, `"JPH::BodyInterface::CreateBody<JPH::Shape>" =
"create_body_shape"`, imports the instance as a method of the class's Dazzle type by the
given name, with the class's receiver rules (`const` takes `&self`). The instantiation file
takes its address as for a free one (`&JPH::BodyInterface::CreateBody<JPH::Shape>`), and the
wrapper calls it on the object as it calls any method, writing the instance's spelling. A
static one is an associated function, as T-0357's are. Until then, the class's `dz api`
lists a member template among the left out, with the reason.

## Where the code is

| What | Where |
|---|---|
| A member template met, left out until named | `collect_methods` in `crates/dz_cppimport/src/clang.rs`; `Walker::member_templates`, `MEMBER_TEMPLATE` |
| An instance asked for, and read | `instantiate`, `split_member`, `referenced_function` and `Walker::member_instance`, same file |
| The C++ spelling | `Method::cpp_name` in `crates/dz_cppimport/src/lib.rs` |
| A method's wrapper | `Gen::callable` in `crates/dz_c/src/wrap.rs` |
| Tests | `tests/run/cppinterop` (`Scaler`); `a_member_function_template_instance_is_a_method` in `crates/dz_cppimport/tests/import.rs` |

**Done when** `tests/run/cppinterop`'s `shapes` has a class with a member function template,
two of its instances named in the manifest are called as methods, and §15.4 and §21 say so.
