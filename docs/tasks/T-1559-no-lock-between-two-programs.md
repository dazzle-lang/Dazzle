---
id: T-1559
title: std has no lock between two programs
milestone: M12
status: open
kind: feature
area: stdlib
filed: 2026-12-29
---

Asked for by a real project, 2026-12-29. `std` has nothing by which one program keeps another from a file or a folder they share, so it is done through a C library today. Agreed the same day, with what T-0891 leaves (standard input and running another
program), after JSON, TOML and CSV. The network is T-1567's.
