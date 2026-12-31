---
id: D-0283
title: std has modules inside it, for functions that belong to no type
status: decided
revises: D-0057
---

The user's calls, 2026-12-30, on where what reads standard input goes.

1. **A module inside `std` holds functions that belong to no type**: `io`, and when they are built `json`, `toml` and `csv` (T-1564,
   T-1565). It was first a struct with nothing in it, `stdin`, which is a type only because `std` had nowhere else to put a function.
2. **What a value can be of stays a type of `std`**: `File`, `Directory`, `Process`, `Time`, `Random` and `Log` (the user: "a Directory is
   also a struct, that contains information about a directory… as well as Random, I may want to instantiate a custom random"). They are not
   modules, though most are only functions today. T-0891 makes values of one. **Settled 2026-12-31:** `Directory` stays functions alone,
   which hold nothing (T-1592), and a generator of one's own is a type beside `Random`, `Rng` (T-1591).
3. **It is part of `std`, and nothing is listed for it** in `dazzle.toml`: `json::read` where `std` is open, `std::json::read` where it is
   closed. A program's own name, or a dependency's key, is meant before it, as before every name of `std`.
4. **The name is `io`**, not `stdin`: "`std::stdin` is weird", and what is written goes out by the same module. Files stay `File`'s.
5. **What there was is moved, not doubled**: `Process::flush` is gone, and is `io::flush`. Text is `print!`'s, so `io` writes bytes alone.

A module of a program's own still has no modules inside it (§3.1): this is `std`'s alone. The compiler holds one as it holds a C++
namespace (§15.2), which is also reached by a path and imports nothing.
