---
id: T-0600
title: `#[export]` reads as decided but is not built and has no marker
milestone: none
status: open
kind: design
area: interop
---

Spec §15.5 describes `#[export]` as settled design with no `[PROPOSED]` marker. It is not
built: `dz` refuses it with `DZ0316`. T-0083 (library outputs) is the work it belongs to.
Mark it, or say in the text that it is not built.

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
