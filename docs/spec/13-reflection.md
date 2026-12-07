# 13. Reflection

Reflection is **a compile-time-generated static table**, in the Odin spirit: your data
carries nothing, and the metadata lives in read-only memory beside it. `[DECIDED]`

## 13.1 The type table

The compiler writes one table per program. A `Type` names one entry of it: `typeof<T>()` gives
`T`'s, a `Type` nothing gave a value names none and panics when asked, and **nothing in your structs ever stores one unless you put it there yourself**.
Everything about a type is asked by calling a function of its `Type`; no part of the table is a
public field. `[DECIDED — §18.128]` The table's types are ordinary declarations of the standard
library (§14.4):

```dz
pub struct Type { … }               // `Eq` and `Hash`; four bytes, copied freely

pub fn typeof<T>() -> Type          // resolved at compile time

pub enum TypeKind : u8 {
    Void  Bool  Char  I8  I16  I32  I64  Isize  U8  U16  U32  U64  Usize  F32  F64
    Str  Cstr  Pointer  Slice  Array  Optional  Tuple  Function  TraitObject
    Struct  Union  Enum
}

impl Type {
    pub fn name(&self) -> const &str            // `Transform`, `List<i32>`, `&[]u8` — as Dazzle writes it
    pub fn module_name(&self) -> const &str     // the declaring module of a named type; empty otherwise
    pub fn kind(&self) -> TypeKind
    pub fn size(&self) -> usize
    pub fn align(&self) -> usize
    pub fn fields(&self) -> const &[]FieldInfo      // what a value is made of; see below
    pub fn variants(&self) -> const &[]VariantInfo  // an enum's or a union's
    pub fn element_type(&self) -> Type          // what a pointer, slice, array, optional or `List`
                                                // holds; an enum's backing type
    pub fn length(&self) -> usize               // an array's length
    pub fn is_mutable(&self) -> bool            // a `^mut`, `&mut` or `[]mut`
    pub fn tag_offset(&self) -> usize           // where a union keeps which variant it holds (a `u32`)

    pub fn is_generic(&self) -> bool
    pub fn generic_type(&self) -> Type          // `List` for `List<i32>`; itself when not generic
    pub fn generic_argument_count(&self) -> usize
    pub fn generic_argument(&self, i: usize) -> Type

    // Reading a value of the type, at a pointer the caller vouches holds one.
    pub unsafe fn count(&self, value: ^u8) -> usize             // array, slice, `List`
    pub unsafe fn element(&self, value: ^u8, i: usize) -> ^u8 in value  // array, slice, `List`
    pub unsafe fn has_value(&self, value: ^u8) -> bool          // optional
    pub unsafe fn value_of(&self, value: ^u8) -> ^u8 in value      // optional
}

impl FieldInfo {
    pub fn name(&self) -> const &str
    pub fn field_type(&self) -> Type
    pub fn offset(&self) -> usize               // bytes from the start of the value
    pub fn visibility(&self) -> Visibility      // Private, Protected, Module, Public
    pub fn is_public(&self) -> bool
    pub fn is_owning(&self) -> bool             // an `own` field
    pub fn tag(&self) -> const &str             // the field's tag, `json:"hp"`, or empty
    pub fn tag_value(&self, key: &str) -> (&str)? in self  // `f.tag_value("json")` → `"hp"`
}

impl VariantInfo {
    pub fn name(&self) -> const &str
    pub fn value(&self) -> i64                  // an enum variant's value; a union variant's tag
    pub fn fields(&self) -> const &[]FieldInfo  // a union variant's payload, offsets from the union's start
}
```

**Every kind of type is described**, so generic code can walk any value it is handed
`[DECIDED — §18.59]`:

| `kind()` | What else it answers |
|---|---|
| the primitives, `Void` … `F64` | nothing: `size()` says how many bytes to read |
| `Str`, `Cstr` | `fields()`: `ptr` and `byte_len` for a `&str`; a `&cstr` is one pointer |
| `Pointer` | `element_type()`, `is_mutable()` — `^T`, `^mut T`, `&T`, `&mut T` and `own` pointers alike |
| `Slice` | `element_type()`, `is_mutable()`, `count`, `element`, and `fields()`: `ptr`, `len` |
| `Array` | `element_type()`, `length()`, `count`, `element`: the elements are contiguous, the element type's size apart |
| `Optional` | `element_type()`, `has_value`, `value_of`, and `fields()`: `value` and `has`, a `bool` saying whether it is there |
| `Tuple` | `fields()` named `0`, `1`, … |
| `Function`, `TraitObject` | nothing more |
| `Struct` | `fields()`: its own and every base's, bases first (§7.3) |
| `Enum` | `variants()` with their values, and `element_type()`, the backing integer type |
| `Union` | `variants()`, each with its payload's fields — a variant carrying an existing struct has one field, named after that struct — and `tag_offset()` |

Every field is described, private ones included, with the visibility it was declared with:
the table describes memory, and what code may *name* is still §4's business. A field whose
address C++ cannot take — an imported C bit-field (§15.2) — is left out.

**Asking for what a type has not got panics**: `element_type()` of a struct, `count` of a
`HashMap`, a `generic_argument` past the last.

**A generic itself.** In `typeof`, a generic struct or union named without arguments is the
generic, not an instance of it: `typeof<List>()`. `t.generic_type()` is that `Type` for every
instance of `t`'s generic, so asking whether `t` is a list of anything is one comparison, and a
program's own `List<T>` is a different one:

```dz
if t.generic_type() == typeof<List>() {
    let element = t.generic_argument(0)
}
```

A generic itself has a name, a module, a kind and `is_generic()`, and no size, fields or
arguments; `generic_type()` of it is itself. A pack's types are each one
generic argument (§8.7). Only `typeof` takes a generic without arguments. `[DECIDED —
§18.128]`

**`count` and `element` read a container without knowing its fields.** They answer for an
array, a slice and `std`'s `List`, where `element_type()` is the `T`; a container of a
program's own is walked by its fields like any struct. `element` checks `i` against `count`.
All four readers are `unsafe`: nothing checks that the pointer holds a value of this type.

**Field tags.** A field may end in a raw string, its *tag*: free-form text that means
nothing to the compiler and is carried into the table for the library that reads it.
`key:"value"` pairs separated by spaces are the convention, as in Odin and Go, and
`FieldInfo::tag_value` looks one up:

```dz
pub struct Player {
    pub name:   String              `json:"player_name"`
    pub hp:     i32 = 100           `json:"health" save:"-"`
    m_session:  u64
}
```

The tag comes after the type and the default. `[DECIDED — §18.59]`

## 13.2 What gets included

Controlled by `type_info` in `dazzle.toml`:

- `"none"` — no table at all. Smallest possible binary; a reflection call is an error
  (`DZ0555`).
- `"used"` *(default)* — a type is in the table if the program calls `typeof<T>()` on it, or
  reaches it from such a type: through its fields, variants, element type and generic
  arguments, and the generic it is an instance of. This is the pay-for-what-you-use setting.
  There is no attribute to opt a type in: code that must find types it does not name — an
  editor listing every component — keeps them itself,
  `let components = [typeof<Transform>(), typeof<Health>()]`, which is also what puts them in
  the table.
- `"all"` — every non-generic type the program declares, and every instance of a generic
  one it uses. What an editor build wants.

## 13.3 Reading and writing fields

Because a field says where it is and what type it is, generic code can walk a value it does
not know the type of:

```dz
pub fn write_json(out: &mut String, value: ^u8, t: Type) {
    switch t.kind() {
        case Struct {
            if t.generic_type() == typeof<List>() {
                out.push('[')
                for i in 0..unsafe { t.count(value) } {
                    if i > 0 { out.push(',') }
                    write_json(out, unsafe { t.element(value, i) }, t.element_type())
                }
                out.push(']')
                return
            }
            out.push('{')
            for &f in t.fields() {
                let key = f.tag_value("json") or f.name()
                out.push_str(format!("\"{}\":", key).as_str())
                write_json(out, unsafe { ((value as usize) + f.offset()) as ^u8 }, f.field_type())
            }
            out.push('}')
        }
        case I32 { out.push_str(format!("{}", unsafe { (value as ^i32)^ }).as_str()) }
        // ...
    }
}
```

That is the whole serializer, and it is the same code that drives an editor inspector, a
network replication layer, and a save system. A value carries no type of its own, so there is
no `value.GetType()` as in C#: the pointer and its `Type` travel together.

## 13.4 Compile-time reflection

A macro generates specialised code per field with no runtime table lookup at all. Macros
expand before types exist (§12.11), so such a macro takes the declaration itself and reads
its fields from what was written:

```dz
macro serializable -> decl {
    syntax Field { $name: ident : $type: type $( = $default: expr )? }

    pattern { struct $name: ident { $fields: []Field } }

    expand {
        struct $name {
            #for f in $fields { pub $f.name: $f.type #if $f.default { = $f.default } }
        }

        impl Serialize for $name {
            fn serialize(&self, w: &mut Writer) {
                #for f in $fields {
                    w.key(#expr_text($f.name))
                    $f.name.serialize(w)
                }
            }
        }
    }
}

#serializable struct Transform {
    position: Vec3
    scale: f32 = 1
}
```

The two mechanisms are complementary: a macro generates fast, specialised code for types
you declare through it; the runtime table handles every type, including those you only know
by `Type`. Iterating `T::fields` of a type *parameter* at compile time is deferred
(§12.11).

## 13.5 Mapping back to the generated code

Field offsets in the table are computed by the C compiler, with `offsetof`, so the table is
correct under any padding, packing, or ABI the target uses. It is filled in once, the first
time it is read, rather than by a global constructor (§16.4). Type names are the
Dazzle-level names — `Transform`, `List<i32>`, with the module apart — never the mangled C
ones.
