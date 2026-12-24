---
id: D-0216
title: How a map is given a hasher of its own
status: open
---

**Open: the user has not decided it.** From [D-0194](D-0194-whether-text-hash-seeded.md), which keeps text's
hash as it is and wants a seeded one a map may choose. Nothing of it is built.

**Why a `HashMap` cannot take one today.** `HashMap<K, V>` asks the key, `key.hash()`, wherever it looks one up, and
`Hash::hash(&self) -> u64` is given nothing to mix in. A seed mixed into its answer afterwards does not help:
two keys made to have one hash still have one. The seed has to go in before the text does, so it has to
reach whatever reads the text.

**What a program does today**: a key of its own, whose `Hash` reads the text with the program's hash and seed.

```dz
struct Name {
    pub text: String
}

impl Hash for Name {
    fn hash(&self) -> u64 {
        return sip13(text.as_str(), SEED.load(), 0)       // the program's own function and static
    }
}
```

It costs a map without it nothing. The key is not a `String`, so `get_str` is not there, and a lookup needs a
`Name`.

**Three ways to put it in the map:**

1. **A function in the map**, `HashMap<String, i32>(hash: seeded_text)`, a `fn(&K) -> u64` field that is
   `null` or `K`'s own by default. The type is the same, so such a map goes wherever a `HashMap` does. Every
   map is 8 bytes larger, 56 to 64, and every lookup of every map calls through a pointer, or first asks if
   there is one: an `i32` key's hash, a few instructions written in place today, becomes a call. `get_str`
   needs a second function, from `&str`.
2. **A third type parameter**, `HashMap<K, V, H: Hasher<K> = PlainHash>`, as Rust and C++ have. A map that
   does not ask pays nothing, in size or time, and a seeded one holds its seed. It needs type parameters with
   defaults, which the language has not, and a function taking a `HashMap<K, V>` does not take a seeded one
   unless it is generic over `H`.
3. **A type of its own**, `SeededMap<K, V>`, over the same table, whose keys implement `HashSeeded`, `fn
   hash_seeded(&self, seed: u64) -> u64`, which `std` gives for text and numbers. Nothing changes for
   `HashMap`, and nothing is needed of the language. It is a second map to learn, and a function takes one
   or the other. The table's code is shared by the slot functions that already take a hash (`find_by`).

**What was measured** (2026-12-24, Windows, clang, `--release`, 50,000 `String` keys of 10 to 15 bytes, each
looked up once, the best of 40): 27 to 28 ns a lookup with today's hash, the same through a function pointer,
and 37 ns with SipHash-1-3 written in Dazzle, 35% more. Text is long enough to hide the call; a number's
would not be, which was not measured. FNV-1a with a seed is not enough on its own: it is a hash whose
collisions can be worked out for many seeds, which is why Rust pays for SipHash.

**Claude suggests the third**: only a program that reads strangers' text needs it, and it is the one that costs
the others nothing and the language nothing.
