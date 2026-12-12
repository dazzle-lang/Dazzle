# 4. Visibility

Visibility says which code may name a declaration. There are four levels, and the default
is private. `[DECIDED]`

| On | `private` (default) | `protected` | `pub(module)` | `pub` |
|---|---|---|---|---|
| Top-level declaration | visible within its module | not allowed | same as private | exported from the module |
| Struct field | visible only inside the struct's own methods | also inside the methods of the structs that inherit it | visible anywhere in the module | visible to importers |
| Method | visible only inside the struct's own methods | also inside the methods of the structs that inherit it | visible anywhere in the module | visible to importers |
| Constructor | callable only inside the struct's own functions | also by the structs that inherit it, as `: Base(…)` | callable anywhere in the module | callable by importers |
| Enum / union variant | always as visible as its type | — | — | — |

A struct's own methods are those in its body and in its `impl` blocks (§7.3), and those of
a trait's `impl` for it written in its module (§7.6). A union's methods follow the same rules
as a struct's, and a trait's methods are as visible as the trait.

Naming what is not visible is an error: a top-level declaration of another module is
`DZ0304`, and a field, method or constructor is `DZ0506`.

```dz error=DZ0506
pub struct Player {
    m_hp: i32 = 100                 // private
    pub name: String

    pub Player(n: const &str) { name = String(n) }

    pub fn hp(&self) -> i32 { return m_hp }
}

fn main() {
    let p = Player("Ada")
    println!("{} {}", p.name, p.hp())
    println!("{}", p.m_hp)          // error DZ0506: `m_hp` is private to `Player`
}
```

### Module and member levels

**At top level, `private` and `pub(module)` mean the same thing.** The module is the
encapsulation boundary, and there is no privacy narrower than a module for a top-level
declaration. `pub(module)` is for **struct members**, where it says "the rest of this module
may use this, but nobody who imports the module may":

```dz
pub struct SpriteBatch {
    m_verts:                 List<Vertex>     // private: only SpriteBatch's own methods
    pub(module) m_gl_handle: u32              // the rest of the engine may use this
    pub         count:       u32              // anyone may read

    pub fn draw(&mut self, s: &Sprite) { ... }
    fn flush(&mut self) { ... }               // private helper
}
```

**There is no file-private level.** It would make every helper weigh two boundaries
instead of one. Its main benefit, keeping the parts of a module from depending on each
other by accident, comes better from keeping modules small.

### `protected`

**`protected` opens a member to the structs that inherit from its struct** (§7.3), wherever
they are written, and to nothing else. It is a different axis from the other three, which is
why it is a keyword of its own rather than a `pub(…)` form. `private`, `pub(module)` and
`pub` widen by *where the code is written*: this type, this module, anywhere. `protected`
widens by *what the type is*: a struct that inherits may reach the member, and one that does
not may not, however close it sits.

```dz error=DZ0506
struct Unit {
    protected m_hp: i32 = 10

    protected fn hurt(&mut self, n: i32) { m_hp -= n }
}

struct Archer : Unit {
    pub fn trip(&mut self) { self.hurt(1) }   // Archer inherits from Unit
}

fn main() {
    let mut a = Archer{}
    a.trip()
    a.hurt(1)                                 // error DZ0506: main does not inherit Unit
}
```

`protected` means nothing without inheritance, so it is refused on a top-level declaration,
where nothing can inherit (`DZ0201`).

### Constructors

**A constructor is a member like any other** `[DECIDED — D-0115]`. One with no keyword is
private, so a type can make its values only through functions of its own:

```dz
pub struct Handle {
    m_id: u32 = 0

    Handle(id: u32) { m_id = id }             // only Handle's own functions

    pub fn open(path: &str) -> Handle {
        return Handle(lookup(path))
    }
}
```

Calling it from outside is `DZ0506`. Its visibility governs default initialisation too:
`let h: Handle` needs a constructor that takes no arguments and is visible where it is
written (§6.2), and is `DZ0590` without one.
