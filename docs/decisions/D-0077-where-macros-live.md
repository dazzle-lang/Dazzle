---
id: D-0077
title: Where macros live
status: decided
revised: r65 (D-0009)
---

**Revised since, by r65 (D-0009):** a dependency's macro is `dep::max!(a, b)` where it is called like a function, and `#dep::machine` where it writes declarations (§12.5). The rest is the decision as it was made; the spec is what the language is now.

**A macro is a declaration**: private by default, `pub macro` to export, invoked as `#dep::name` from a dependency, usable before its declaration. An expansion may invoke macros, to a depth of 64, but may not declare one, so the set of macros is known before any expansion runs (§12.5)
