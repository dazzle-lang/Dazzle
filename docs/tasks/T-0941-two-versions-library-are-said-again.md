---
id: T-0941
title: Two versions of a library are said again for each of its C libraries
milestone: M12
status: done
kind: bug
area: project
filed: 2026-12-23
---

Found by checking the bindings, 2026-12-23. A program with imgui 0.2.0 and imgui-opengl3 0.1.0, which is
over imgui 0.1.0, gets the right `DZ0010`, two modules of one name, and then a `DZ0004` "has two recipes"
for each `[cpp.libs]` recipe the two versions share. The second kind says nothing new: one mistake is
one error. The recipes are compared in `load_for`, `crates/dz_project/src/lib.rs`, after every manifest
is read: leave out those of a module whose name was refused.

**Done** (2026-12-24). The recipes of two modules of one name are not compared. Test:
`two_versions_of_a_library_are_said_once` in `crates/dz_driver/tests/cmake.rs`, which also holds that two
libraries of different names with the same recipe are still told.
