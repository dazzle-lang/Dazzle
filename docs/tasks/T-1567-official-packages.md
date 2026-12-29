---
id: T-1567
title: Network, compression and regular expressions as packages of their own
milestone: M12
status: open
kind: feature
area: stdlib
filed: 2026-12-29
---

Agreed 2026-12-29: these are official packages beside `std`, not in it, so that `std` stays quick to build and works on the web and on small devices. `std` cannot open a connection today, which a real project asked for the same day; it is reached through a C library.
