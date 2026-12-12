---
id: T-0599
title: Rules marked [PROPOSED] that are already built
milestone: none
status: open
kind: design
area: language
---

These rules are marked `[PROPOSED]` in the spec but are built and in use. Each needs the
user's call: decide it (a decision file, and `[DECIDED — D-NNNN]`), or change it.

- §5.2: method receivers are auto-referenced, and a free call `resize(buf, 8)` is refused.
- §5.4: tuples, nested destructuring, `if let` patterns and packs.
- §9.4: no implicit `it` (`it` is an unknown name).
- §3.3: `f(a<b, c>(d))` is read as a generic call.
- §8.5: generic parameters are inputs, associated types are outputs; all of std uses it.
- §12.7: `#expr_text`, typed `&str`, emitted by the C backend.
- §2.2: `dz fmt` removes semicolons.
- §22.10: `Mutex<T>`; D-0114 is still `status: open`.
- §22.11: `spawn`; D-0117 is still `status: open`.

Also: §9.8's allocation failure is half built (`alloc` panics, `try_alloc` is not in std), and
§11.1's "a bitwise operator mixed with a comparison needs parentheses" is not built
(`a & b == 2` is `(a & b) == 2`).

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
