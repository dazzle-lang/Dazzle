---
id: D-0236
title: `send` in a recipe
status: decided
---

**The owner decided it, 2026-12-24**, on [GAME-32](../audit-game-2026-12-24.md#game-32).

**`send = ["Stream"]` in a library's section of `dazzle.toml` names the C types that may be given to another thread**, so a handle over one is `Send`. The recipe vouches for it, as `keeps` and `frees` do. A name that is no type of the library is an error.

**Built 2026-12-24** (T-1131). What was chosen where this is silent:

- **`Send` alone, never `Share`.** A library that lets a stream move between threads seldom lets two use it at
  once, and `&Audio` read by two passes calls the library from both. A key for that can come when a library
  needs it.
- **Through an owner alone.** A `^mut c::Stream` that is not `own` still makes a struct stay: it says nothing
  of who else holds the stream.
- **The struct's other fields count as before**, and so does a `#[main_thread]` drop: the library's function
  that frees the value must be `thread_safe` for the handle to cross.
- **A C struct held by value crosses as its fields do**, named or not (T-1194). It was `Send` when named,
  whatever pointers were in it, and a copy given to a thread wrote through the same ones as the first: a race
  with no `unsafe`. So `send` reaches a type only in a struct's field that owns one, `own ^mut c::Block`; a bare
  one, one in a tuple, a list, an array, an optional, a union or a `Box`, or one lent as `&mut`, is refused
  unless its fields all cross. **Open, to be relaxed**: this is the stricter reading. A struct that holds one by
  value and frees it in its `drop` is as safe where nothing else kept a copy, which nothing checks today; and so
  is a C++ class that is only moved.
- **An entry names a struct, a union or a handle**, or a typedef of one. A number or an enum crosses already,
  so naming one is an error, as a misspelt name is.
