// What T-0369 probed at the C++ boundary and found defined: each class or function here is
// one hazard a safe Dazzle program meets, and `src/main.dz` shows it handled. What was
// refused is in `crates/dz/tests/run.rs`; what was neither is a bug task of its own.
#pragma once

#include <cstddef>
#include <cstdint>
#include <string>

namespace hz {

// Every special member of `Counted` and `Owner` counts, so the program can say each object
// was built once and destroyed once, whatever Dazzle did with it in between.
int live();
int built();
int destroyed();
void reset_counts();

// A move constructor that is code: kept on the heap behind the C (spec §15.6). It aborts on
// a copy or move from, or a destruction of, an object already destroyed.
class Counted {
public:
    explicit Counted(int v);
    Counted(const Counted& o);
    Counted(Counted&& o) noexcept;
    ~Counted();
    int value() const;
    bool alive() const;

private:
    int v;
    int magic;
};

// A destructor and nothing else: move-only, moved as its bytes (D-0146).
class Owner {
public:
    explicit Owner(int v);
    ~Owner();
    int value() const;

private:
    int* p;
};

// A `std::string` member, which libstdc++ keeps inside the object when it is short and
// points at: the class's move is its member's code, so it is kept on the heap too.
class Named {
public:
    explicit Named(int i);
    bool ok(int i) const;

private:
    std::string s;
};

// `T&` and `const T&` to one value: C++ allows the alias, and this kills nothing.
int sum_both(int& a, const int& b);
// A reference back into what it was given.
const int& identity(const int& x);
const int& pick(const int& a, const int& b);

// A public field viewed across a non-`const` method of its object.
struct Field {
    int a;
    void bump();
};

// Enums with a fixed underlying type, narrower and wider than `int`.
enum Small : std::uint8_t { SmallA = 1, SmallB = 255 };
enum class Big : std::int64_t { Low = -1, High = 1099511627776 };
enum Wide : unsigned { WideTop = 0xFFFFFFFFu };
struct SmallPair {
    Small s;
    std::uint8_t tail;
};
SmallPair small_pair();
Big big();
Wide wide();

// Sizes at the edges of their types.
std::uint64_t huge();
std::size_t huge_size();
int takes_int(int x);
unsigned takes_unsigned(unsigned x);

// An array of arrays, and a type over-aligned for `malloc`.
struct Matrix {
    int m[2][3];
    int at(int r, int c) const;
};
struct alignas(32) Aligned {
    float x;
    int misaligned_by() const;  // how far `this` is from its alignment
};

// A `const` method that writes a `mutable` member.
struct Hits {
    int base;
    mutable int hits;
    int get() const { return base + ++hits; }
};

struct Statics {
    static const int K = 3;
};

// Callbacks: called back during the call, kept and called later, held in a struct, and
// called back into a library that is already running one.
typedef int (*IntFn)(int);
int call_twice(IntFn f, int x);
void store_callback(IntFn f);
int call_stored(int x);
struct Handler {
    IntFn on_event;
    int extra;
};
int fire(const Handler& h, int x);
int call_throwing_after(IntFn f, int x);  // calls `f`, then throws

// A virtual call through a base, on a derived class held in a `List`.
class VirtualBase {
public:
    VirtualBase() {}
    virtual int f() const { return 7; }
};
class Derived : public VirtualBase {
public:
    Derived() {}
    int f() const override { return 9; }
    int extra = 1;
};
int call_base(const VirtualBase& b);

// Exceptions from an operator and from a default constructor.
struct ThrowsOps {
    int v;
    ThrowsOps operator+(const ThrowsOps& o) const;  // past 100
    bool operator==(const ThrowsOps& o) const;      // a negative `v`
};
class ThrowsDefault {
public:
    ThrowsDefault();
    int v;
};

// A destructor that throws, for a negative `v`: a panic where Dazzle drops it (T-0385).
class ThrowsInDtor {
public:
    explicit ThrowsInDtor(int v);
    ~ThrowsInDtor() noexcept(false);
    int v;
};

// Built at its default, a class C++ does not make by zeroing it is made by its default
// constructor: initialisers, a private one too, and a heap-kept class's (T-0368).
struct WithDefaults {
    int cap = 16;
    int used = 0;
    int per_slot() const { return 64 / cap; }
};
class PrivateInit {
public:
    int get() const { return secret; }

private:
    int secret = 42;
};
// A member C++ makes by its constructor, vtable and all: the class is made by the
// constructor C++ gives it, never by a literal (T-0375).
struct HoldsVirtual {
    VirtualBase inner;
    int n;
};
int call_inner(const HoldsVirtual& h);

class Mover {
public:
    Mover();
    Mover(Mover&& o) noexcept;
    ~Mover();
    int get() const;

private:
    int v;
};

// Neither is trivially copyable, so each is kept on the heap and moved as the pointer to
// it, and built where its constructor runs: one that keeps its own address, and one C++
// never moves at all, which registers where it is (T-0377).
class SelfRef {
public:
    SelfRef() : self(this) {}
    SelfRef(const SelfRef& o) : n(o.n), self(this) {}
    bool ok() const { return self == this; }
    int n = 0;

private:
    const SelfRef* self;
};
class Pinned {
public:
    Pinned();
    Pinned(const Pinned&) = delete;
    Pinned(Pinned&&) = delete;
    ~Pinned();
    bool ok() const;  // built here, and not destroyed
};
// One C++ keeps, handed out by reference: reached through the box the runtime keeps for it.
Pinned& shared_pinned();

// A reference member is bound by a constructor and is not a field Dazzle names: its bytes
// stay in the class, which only the constructor makes (T-0376).
struct RefHolder {
    explicit RefHolder(int& r) : r(r), tag(5) {}
    int& r;
    int tag;
    int read() const { return r + tag; }
};

// Packed to a byte: `i` sits at offset 1, and the C struct is packed alike (T-0383).
#pragma pack(push, 1)
struct Packed {
    char c;
    int i;
    int sum() const { return c + i; }
};
// A class and an array as packed members, at offset 1 and 5: a method on `nested`, or a
// reference to an element of `xs`, would be a misaligned address (T-0399).
struct PackedInner {
    int v;
    int get() const { return v; }
};
struct PackedOuter {
    char c;
    PackedInner nested;
    int xs[2];
};
#pragma pack(pop)

// A `const` member with a default member initialiser, and no constructor: C++ gives the
// class a default constructor, which `let l: hz::Limits` builds it by (T-0400).
struct Limits {
    const int k = 1;
    int used = 0;
};

// A `const` member, which a literal sets and nothing writes after (T-0384).
struct ConstMember {
    const int k;
    int v;
    int get_k() const { return k; }
};

// Bit-fields given a value known only as the program runs, which truncates (T-0382).
struct Bits {
    int s : 3;
    unsigned u : 4;
    bool b : 1;
};
int bits_s(const Bits& b);
unsigned bits_u(const Bits& b);

// An enum value none of the enum's variants has, as C and C++ allow (T-0379).
enum class Color { Red = 1, Green = 2, Blue = 3 };
Color bad_color();  // 9

}  // namespace hz
