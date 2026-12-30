---
id: D-0284
title: One empty impl says that a type is written to JSON and read back
status: decided
---

The user's calls, 2026-12-30, on JSON in `std` (T-1564).

1. **`impl Serialize for Save {}` is written once for each type, and is empty for a struct.** The trait's own code goes over the fields
   (`#for`, §13.6). The user asked why a line that does nothing is needed. It picks that code for the type, as every `impl` does; the other way, the
   compiler working out which types can be saved, was refused: "I don't want to change the compiler because of the serialization".
2. **One trait for every format**, so TOML and CSV (T-1565) need no second line. What differs between them is in the `DataWriter` and
   the `DataReader`.
3. **A missing field keeps its default and an unknown one is passed over**, so files of an older and of a newer program open. **A wrong type is an
   error that says where.**
4. **Another name is a tag**, `` `json:"player_name"` ``, which the language had (§13.1).

Found while it was built, and not the user's calls yet: every field has a default in Dazzle but one of a type with none, so a missing `String` is
empty and not an error; a private field is written, since the `impl` is the type's own; and a fixed array has no `impl`, since an `impl` cannot be
generic over a length (§8.1).
