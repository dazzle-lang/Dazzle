---
id: D-0150
title: How a pointer to a C++ standard library template's instance is named
status: decided
revises: D-0147
---

**Decided, 2026-12-05, by the user: spec §15.2, r201.** Built in
[T-0363](../tasks/T-0363-what-pointer-standard-library-template-instance.md).

**The question.** D-0147 made a pointer to a C++ standard library type a handle, named
through the import's key: `std::string*` is `^mut lib::std::string`. It left
`std::vector<int>*` without a name: `vector<int>` was no name Dazzle could write, and two
instances are two types, so they need two names. What it did meanwhile was leave out what
used one.

**The options.** Leave it out; a name made up from the arguments, `lib::std::vector_int`;
a name the manifest gives, as `[cpp.instantiate]` does for a library's own templates. And,
proposed when the user asked "shouldn't it be like `^something`?": the template's name with
the instance's arguments, in Dazzle's own spelling.

**Decided: the template with its arguments.** `std::vector<int>*` is
`^mut lib::std::vector<i32>`, and `const std::vector<std::string>*` is
`^lib::std::vector<lib::std::string>`. It is a handle (§18.40), held and passed back and
never looked inside, like `lib::std::string`.

- **One handle per template**, `lib::std::vector`, with as many type parameters as its
  instances are written with. Each instance is a type of its own, because its arguments
  differ. Generic code may hold one, `^lib::std::vector<T>`, and nothing can be done with it
  that a handle does not allow.
- **The arguments are as the header writes them**, without the defaults C++ fills in, so
  `std::vector<int>` has one, not its allocator too. An argument is a number, `bool`, an
  enum or class the import has, a pointer, or another standard library type, named as a
  handle is. A handle is a fine argument: the type only names it.
- **Two C++ types Dazzle would name alike are not both the type.** `long` and `long long`
  are both `i64` on 64-bit Linux, so `std::vector<long>` and `std::vector<long long>` would
  be one `vector<i64>`. The first the header uses is; what uses the other is left out,
  saying why. So is an instance written with more arguments than the first,
  `std::vector<int, std::allocator<int>>` beside `std::vector<int>`.

**Why.** It reads as what it is, needs nothing in the manifest, and two instances are two
types without a rule to make them so. The clash rule keeps one Dazzle type from standing
for two C++ ones, which a wrapper would cast between.

**What it changes.** §15.2's row for the standard library says it. D-0147 is revised: a
pointer to a template's instance is a handle too.
