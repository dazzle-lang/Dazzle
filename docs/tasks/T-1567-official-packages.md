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

**The order of the network, the owner's, 2027-01-02:**

1. **TCP and UDP**, being built as the package `net`, with no async: what does not wait gives nothing when there is nothing, and what waits
   has a time limit.
2. **Multiplayer messages over UDP**: sent again when lost, and kept in order.
3. **HTTP.**

**Open, the owner's question of the same day**: "for webservices might be important to have async/await. Not sure if this can be achieved
easily or not". Nothing of it is decided. D-0282 already leaves async functions for a design of their own.

`dz query uses` (T-1637) has no kind for the network, since `std` has none: a program that used `net` would show a library that touches C
code. Once the package exists, the command should call it the network.
