// A small C++ library, vendored as source, exercising what spec §15.2 says C++ maps to:
// namespaces, a class with methods and a constructor, an overload set, a class C++
// destroys itself, and a scoped enum.
#ifndef SHAPES_HPP
#define SHAPES_HPP

#include <cstddef>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace shapes {

struct Point {
    int x;
    int y;
};

// A scoped enum: its enumerators are reached only through it (spec §15.2, §18.38).
enum class Kind {
    Round = 1,
    Square = 2,
};

// Constants at a namespace's scope, one of each kind: each is a Dazzle `const` of the type
// it is declared with (spec §15.2, T-0359). A variable is not imported.
constexpr int LIMIT = 64;
constexpr double RATIO = 2.5;
constexpr bool VERBOSE = false;
constexpr Kind FAVOURITE = Kind::Square;
const unsigned short PORT = 8080;

// A global variable: a Dazzle `static` C++ owns, so a function touching it runs on the
// main thread (spec §7.7, §22.5; T-0364). `tally_global()` reads it back on the C++ side.
extern int counter_global;
int tally_global();

/**
 * @brief The area of a shape of the given kind.
 *
 * A round shape is approximated rather than measured, which is enough for a test.
 *
 * @param kind which shape to measure
 * @param size the shape's defining length
 * @return the area, in whole units
 * @note This is not a real geometry library.
 */
int area_of(Kind kind, int size);

// The library's name, a literal: the recipe's `static_text` (T-0746).
const char* library_name();

// References, which a C++ API takes almost everywhere a C one would take a pointer:
// `const Point&` is a `&Point` and `Point&` a `&mut Point` (spec §15.2).
int length_sq(const Point& p);
void translate(Point& p, int dx, int dy);

// Default arguments: a call may leave them out, and C++ supplies them (spec §15.2).
int scaled(int value, int times = 2, int plus = 0);

// An overloaded free function: every overload is imported, and the call chooses by its
// arguments' count and types (spec §15.3). The second takes a default, so `describe(p)`
// reaches it with one argument.
int describe(int value);
int describe(Point p, int weight = 10);
int describe(unsigned value, unsigned bias);

// An array parameter is a pointer to its first element in C++, and the whole array by
// reference in Dazzle: `&mut [3]f32` (spec §15.2).
void halve(float rgb[3]);
float total(const float rgb[3]);

namespace geom {

// A nested namespace, which Dazzle reaches as `shapes::geom::manhattan`.
int manhattan(Point a, Point b);

}  // namespace geom

// A class with a constructor, a const method, a mutating method, and an overload set.
class Counter {
public:
    explicit Counter(int start);

    int value() const;
    void add(int by);
    // Overloaded on argument type: §15.3 resolves these by exact match at the call site.
    void add(Point p);

private:
    int total;
};

// A class that owns something and destroys it itself, with no copy constructor: Dazzle
// makes it move-only and never emits a `drop` for it (spec §15.2).
class Buffer {
public:
    explicit Buffer(int count);
    Buffer(const Buffer&) = delete;
    ~Buffer();

    int len() const;
    int sum() const;
    void fill(int value);

    // Static members, which Dazzle names through the class (spec §15.2): functions, one
    // overloaded and one with a default argument, and constants.
    static constexpr int MAX = 1024;
    static constexpr double GROWTH = 1.5;
    static constexpr bool ZEROED = true;
    static int alive();
    static int widest(int a, int b);
    static int widest(int a, int b, int c);
    static int rounded(int n, int to = 8);

    // Types nested in the class, which Dazzle names through it (spec §15.2).
    struct Stats {
        int reads;
        int writes;
    };
    enum class Mode { Read, Write };
    Stats stats() const;
    void set_mode(Mode mode);
    Mode mode() const;

    // A public method using a private nested type: left out, naming it.
    struct Secret;
    Secret* secret();

private:
    struct Hidden {
        int x;
    };

public:
    Hidden hidden() const;

private:
    int* data;
    int count;
    int reads = 0;
    int writes = 0;
    Mode current = Mode::Read;
};

// An overload set whose members differ in a parameter Dazzle passes with a cast: an
// array, which reaches C++ as the pointer to its first element. The cast is the overload's
// own, so the call must know which one it reached (T-0017).
class Summer {
public:
    int total(const int xs[4]) const;
    int total(int a, int b) const;
};

// A class whose move is code of its own: it keeps its own address, and its move constructor
// sets it again. Copying its bytes would leave it pointing at the old object, so a `List`
// of it moves each element through its move constructor (D-0105). It has no default
// constructor: a `List` of it compiles though `List::resize` would need one, and a call to
// `resize` is refused (T-0230).
class Anchored {
public:
    explicit Anchored(int id);
    Anchored(Anchored&& other);
    Anchored(const Anchored&) = delete;
    ~Anchored();

    // Its id, or -1 if it was moved without its move constructor.
    int id() const;

private:
    const Anchored* self;
    int value;
};

// A template: not imported on its own. `[cpp.instantiate]` names the instantiations a
// project wants, and each comes in as an ordinary concrete type (spec §15.4).
template <class T>
class Pair {
public:
    Pair(T first, T second) : a(first), b(second) {}

    T sum() const { return a + b; }
    T first() const { return a; }

private:
    T a;
    T b;
};

// Bit-fields, which C places where C++ does when given the same declarations (spec
// §15.6): one packed after a `char`, a private one leaving a gap Dazzle cannot name, and
// two types sharing a storage unit.
class Packed {
public:
    char c;
    unsigned x : 4;

private:
    unsigned hidden : 9;

public:
    unsigned y : 6;
    unsigned char z : 3;
    bool on : 1;

    int sum() const { return c + x + y + z + on + static_cast<int>(hidden); }
};

// A class whose move is code is kept on the heap behind the C (spec §15.6); its public
// field is still read and written in place.
class Tagged {
public:
    explicit Tagged(int v) : tag(v) {}
    Tagged(Tagged&& other) : tag(other.tag) { other.tag = 0; }

    int twice() const { return tag * 2; }

    int tag;
};

// Inheritance (T-0018): a derived class has its public bases' methods and fields, and a `&`
// to it is a `&` to each base. `Square` reaches `Shape::doubled`, which calls back into
// `Square::area` through C++'s own vtable.
class Shape {
public:
    virtual ~Shape() = default;
    virtual float area() const = 0;
    float doubled() const { return area() * 2; }
    int tag = 0;
};

class Square : public Shape {
public:
    explicit Square(float s) : side(s) { tag = 4; }
    float area() const override { return side * side; }
    float side;
};

inline float area_of(const Shape& s) { return s.area(); }

// Multiple inheritance: `Sized` is the second base, placed after `Named` in an `Item`, so
// `grown()`, `size` and `size_of(&item)` each see 3 only when the pointer to an `Item` is
// moved to its `Sized`; unmoved, they would read `Named`'s 7.
struct Named {
    int id = 7;
    int ident() const { return id; }
};

struct Sized {
    int size = 3;
    int grown() const { return size * 2; }
};

class Item : public Named, public Sized {
public:
    Item() {}
    int weight = 1;
};

inline int size_of(const Sized& s) { return s.size; }

// A function template: each instance the manifest names is a function of its own, by the
// name given there (spec §15.4, T-0361).
template <typename T>
T biggest(T a, T b) {
    return a > b ? a : b;
}

// A class whose move is code of its own is kept on the heap, and is passed where its base
// is wanted, the base kept so too: what Jolt's shape settings are (T-0010).
class Keeper {
public:
    Keeper() : id(7) {}
    Keeper(Keeper&& o) noexcept : id(o.id) { o.id = 0; }
    virtual ~Keeper() {}
    virtual int which() const { return id; }

    int id;
};

class Keeper2 : public Keeper {
public:
    Keeper2() { id = 9; }
    Keeper2(Keeper2&& o) noexcept : Keeper(static_cast<Keeper&&>(o)) {}
    int which() const override { return id * 2; }
};

inline int which_of(const Keeper* k) { return k->which(); }

// `const` and non-`const` overloads with the same parameters, as Jolt's
// `GetBodyInterface()`: a receiver that can be written calls the non-`const` one, as C++
// does (spec §15.3).
class Sides {
public:
    int face() { return 1; }
    int face() const { return 2; }
};

// A class with virtual functions and no constructor of its own is made by the default one
// C++ gives it, `shapes::Poly()`, which sets its vtable; a literal of it is refused, since
// it would leave the vtable out (T-0367). `PolyMore` overrides through the base's.
class Poly {
public:
    virtual int f() const { return 1 + x; }
    int x = 0;
};

class PolyMore : public Poly {
public:
    int f() const override { return 10 + x; }
};

inline int call_poly(const Poly& p) { return p.f(); }

// A base that is a template's instance gives its members, as Jolt's `RefTarget<T>` gives
// `SetEmbedded()` (spec §15.2).
template <typename T>
class Counted {
public:
    int count() const { return n; }
    void add() { n++; }

    int n = 0;
};

class Tallied : public Counted<Tallied> {
public:
    Tallied() {}

    int extra = 3;
};

// A class's member function templates: each instance the manifest names is a method of the
// class, or an associated function for a `static` one, by the name given there (spec §15.4,
// T-0365). `mixed` is named nowhere, and is left out saying so.
class Scaler {
public:
    Scaler() : factor(3) {}
    template <typename T>
    T scaled(T v) const { return v * factor; }
    template <typename T>
    void add(T v) { factor += static_cast<int>(v); }
    template <typename T>
    static T twice(T v) { return v + v; }
    template <typename T>
    T mixed(T v) const { return v; }

    int factor;
};

// A field of the library's own template, at an instantiation the manifest names: it is
// that type, `IntPair`, to read and to assign (spec §15.4, T-0361).
class Span2 {
public:
    Span2() : ends(0, 10), weight(1) {}
    int width() const { return ends.sum() * weight; }

    Pair<int> ends;
    int weight;
    Pair<int>* also;
};

// A member whose type the import does not bring, a nested struct its class keeps private
// here, is left out with its reason, and the class is still built and used (T-0354).
class Tally {
    struct Stats {
        int reads;
        int writes;
    };

public:
    Tally() : count(0), last{0, 0} {}
    void bump() {
        count++;
        last.writes++;
    }
    Stats stats() const { return last; }

    int count;
    Stats last;
};

// C++'s standard library stays in C++ (D-0147): its views cross as parameters, without a
// copy, and a pointer to one of its types is a handle. A declaration that takes or gives
// one by value or by reference is left out, with its reason and the shim to write.
std::size_t letters(std::string_view text);
float weigh(std::span<const float> xs);
void stamp(std::span<int> xs, int value);
std::string* label();
std::size_t label_len(const std::string* s);
std::string shout(const std::string& s);

// A pointer to a standard library template's instance is a handle, named with the
// arguments it is written with: `^mut shp::std::vector<i32>` (D-0150).
std::vector<int>* ints(int n);
void push_int(std::vector<int>* v, int x);
int sum_ints(const std::vector<int>* v);
std::vector<std::string>* words();
std::size_t count_words(const std::vector<std::string>* w);

// Operators, which become Dazzle's operator traits (spec §11.2, §15.2): members, and free
// ones whose first operand is the class.
struct Vec2 {
    float x;
    float y;
    Vec2 operator+(const Vec2& o) const;
    Vec2 operator*(float k) const;
    Vec2 operator-() const;
    Vec2& operator+=(const Vec2& o);
    bool operator==(const Vec2& o) const;
    bool operator!=(const Vec2& o) const;
    bool operator<(const Vec2& o) const;
    float operator()(int axis) const;
};

Vec2 operator-(const Vec2& a, const Vec2& b);

// An array class: `[]` reads through the `const` one and writes through the other.
class Grid {
public:
    Grid();
    float& operator[](int i);
    const float& operator[](int i) const;

private:
    float cells[4] = {0, 0, 0, 0};
};

}  // namespace shapes

#endif
