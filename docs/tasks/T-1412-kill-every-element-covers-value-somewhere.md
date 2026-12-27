---
id: T-1412
title: A kill of every element covers a value somewhere in one, in the new reference check
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-27
---

`tie @values = m_nodes[*]` and `kills self@values` is what today's check tells `TreeMap::add` of `tests/bench_programs/generics` to say, and the new one still
said `DZ0415`: a value got from a method that says `in self@items` is at a place in the nodes' memory that nothing names, and a clause covered such a place only where it was one itself.
What is somewhere in a sequence's memory, and is no sequence, is an element or in one (`Walk::is_in_an_element`), so a clause that ends all that every element owns covers it.

## Where the code is

| What | Where |
|---|---|
| whether the body's own `kills` cover an event | `crates/dz_flow/src/steps/ties/own.rs`, `is_covered` |
| a small form, and one whose clause names another field, still refused | `tests/steps/good_value_somewhere_in_an_element.dz`, `tests/steps/value_in_an_element_and_its_clause_names_another_field.dz` |
