---
id: T-1664
title: A String gives its bytes away as a List<u8> and is made of one, without a new allocation
milestone: none
status: open
kind: feature
area: std
filed: 2027-01-02
---

Asked for by the HTTP package: an answer's body is a `List<u8>`, and a program makes it as a `String`. Today the way there is a list filled from `text.as_bytes()` and the way back `String::from_utf8(&bytes[..])`, and each allocates and copies.

```dz
let body = page.into_bytes()                         // `page` is given away
let text = String::from_bytes(body) or return none   // `none` where it is not UTF-8
```

**The two do not have the same shape**, so it is no mere renaming:

- a short text, of up to 15 bytes, or 7 on a 32-bit target, is inside the `String` itself, and a list's elements are never in the list;
- a long text has the allocator in a word in front of it, and a zero after it, while a list has its allocator in itself and its elements where its memory starts.

What can be had is **no second allocation**: of a long text, the bytes move down by one word in the memory they are in, and the list takes that memory, all of it, as its room. The way back moves them up by one word, where there is room for that and the zero, and grows
the list's memory where there is not. That is one `memmove`, where a new allocation of a large size may take its pages from the system too. A short text needs an allocation on the way there and none on the way back.

To find out while it is built: whether every allocator takes back with an alignment of 1 what it gave with one of 8, as the list would hand it back; what `#placement` says of a list made of a text's memory; and whether the names should be others. `from_utf8(&[]u8)` stays.
Time both ways against the copy, and do not build it if the copy is as fast.

| What | Where |
|---|---|
| `String`, of 64 and of 32 bits | `crates/dz_project/src/std/text/string.dz`, `string_32.dz` |
| `List` | `crates/dz_project/src/std/collections/list.dz` |
| what gives and takes back memory | `crates/dz_project/src/std/memory/allocator.dz` |
