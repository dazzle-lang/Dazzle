---
id: D-0128
title: Reflection is one Type, asked by calling functions
status: decided
revises: D-0059
---

**Decided, 2026-11-29, r168: spec §13.** The user's call. It amends
[D-0059](D-0059-what-reflection-describes-how-field.md): what is described stays, how it is
asked changes.

**The question.** The `json` benchmark found a list by its name, `info.name.starts_with("List<")`,
which also accepted any program's own `List<T>`, and found the list's data by the private
field names `"m_data"` and `"m_len"`. Nothing in the table said which generic a type is an
instance of.

**Decided.** In the user's words, "i like how c# does reflections, is very straightforward, i
don't like to do info.args[0], i don't like to access fields like that, i prefer to call
functions".

- One `Type`, from `typeof<T>()`, in place of `TypeId`, `TypeInfo`, `typeid_of`,
  `typeinfo_of` and `typeinfo`. The old ones are gone, so there is one way to reflect.
- Everything about a type, a field or a variant is a function: `t.name()`, `t.fields()`,
  `field.field_type()`. No field of theirs is public.
- A generic named without arguments in `typeof` is the generic itself, as C#'s
  `typeof(List<>)` is, and `t.generic_type() == typeof<List>()` asks whether `t` is a list. On a
  type that is no instance, `generic_type()` is the type itself, so one comparison is enough.
- `count` and `element` read an array, a slice or `std`'s `List` at a pointer, as C#'s
  `IList` does, so no code looks for a container's private fields. `has_value` and `value_of`
  read an optional. They are `unsafe`: the pointer and the `Type` are the caller's word.
- `switch t.kind()` stays: a `switch` over `TypeKind` is checked to cover every kind.

**Unlike C#.** There is no `value.GetType()`: a value carries no type (§13.1), so code passes a
pointer and the `Type` together.

**Not taken.** `generic_of<List>()` with public `TypeInfo.generic` and `TypeInfo.args`: the user
prefers calls to fields. A `TypeKind::List`: it answers for one generic only. Naming each
instance, `typeof<List<String>>()`, which needs no language change: a forgotten instance would
be written as `{}` with no error. Keeping `TypeId` and `TypeInfo` beside `Type`: two ways to do
one thing.
