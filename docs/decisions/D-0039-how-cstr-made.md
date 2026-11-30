---
id: D-0039
title: How is a `cstr` made?
status: decided
revised: r100 (D-0093)
---

**Revised since, by r100 (D-0093):** C's text is `&cstr`, `const &cstr` for a literal and `^cstr` for C's own pointer; a bare `cstr` is `DZ0578`, and measuring a `^cstr` is `unsafe` (§5.3). The rest is the decision as it was made; the spec is what the language is now.

**A string literal is one wherever a `cstr` is wanted**, typed by its context as an untyped number is, and emitted as the C literal itself: it is zero-terminated static storage already, so nothing is allocated. `"x" as cstr` is the explicit spelling; `c as str` measures a C string. A runtime `str` has no terminating zero, so making a C string from one needs an owned copy, freed by its drop — which arrives with `String` (M12) and is spelled then. This replaces §5.3's `[PROPOSED]` "conversion to `cstr` is explicit and may allocate", which contradicted §15.1's own `InitWindow(…, "Dazzle")` (§5.3)
