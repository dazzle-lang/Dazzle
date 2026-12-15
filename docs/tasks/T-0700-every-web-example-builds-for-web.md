---
id: T-0700
title: "every_web_example_builds_for_the_web finds no example on a fresh machine: raylib's recipe is in a git checkout not yet fetched"
milestone: none
status: done
kind: bug
area: testing
---

CI's `web` job failed with `[]` (2026-12-15): the test picks the examples whose manifests,
their dependencies' included, have a `.target.web` recipe, and raylib's is the binding's, a
git dependency since T-0691, read from a checkout a fresh machine has only once something
fetched it. Hidden behind cancelled runs from T-0691 on.

## Done

The test runs `dz fetch --target web` on each example that depends on something by git, the
work its build for the web starts with. With the binding's checkout moved out of the cache,
it fetched it and passed.

## Where the code is

| What | Where |
|---|---|
| The test | `crates/dz/tests/run.rs`, `every_web_example_builds_for_the_web` |
| How it follows dependencies | `crates/dz/tests/run.rs`, `manifests` |
