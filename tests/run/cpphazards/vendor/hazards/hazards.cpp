#include "hazards.hpp"

#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <stdexcept>

namespace hz {

static int n_live, n_built, n_destroyed;
static const int MAGIC = 0x5a5a;

int live() { return n_live; }
int built() { return n_built; }
int destroyed() { return n_destroyed; }
void reset_counts() { n_live = n_built = n_destroyed = 0; }

static void dead(const char* what) {
    fprintf(stderr, "%s\n", what);
    abort();
}

Counted::Counted(int v) : v(v), magic(MAGIC) { n_live++, n_built++; }
Counted::Counted(const Counted& o) : v(o.v), magic(MAGIC) {
    if (o.magic != MAGIC) dead("copied from a dead Counted");
    n_live++, n_built++;
}
Counted::Counted(Counted&& o) noexcept : v(o.v), magic(MAGIC) {
    if (o.magic != MAGIC) dead("moved from a dead Counted");
    o.v = -1;
    n_live++, n_built++;
}
Counted::~Counted() {
    if (magic != MAGIC) dead("a Counted destroyed twice");
    magic = 0;
    n_live--, n_destroyed++;
}
int Counted::value() const { return v; }
bool Counted::alive() const { return magic == MAGIC && v >= 0; }

Owner::Owner(int v) : p(new int(v)) { n_live++, n_built++; }
Owner::~Owner() {
    delete p;
    p = nullptr;
    n_live--, n_destroyed++;
}
int Owner::value() const { return *p; }

Named::Named(int i) : s("n" + std::to_string(i)) {}
bool Named::ok(int i) const { return s == "n" + std::to_string(i); }

int sum_both(int& a, const int& b) {
    a += 1;
    return a + b;
}
const int& identity(const int& x) { return x; }
const int& pick(const int& a, const int& b) { return a > b ? a : b; }

void Field::bump() { a++; }

SmallPair small_pair() { return SmallPair{SmallB, 7}; }
Big big() { return Big::High; }
Wide wide() { return WideTop; }
Color bad_color() { return static_cast<Color>(9); }

std::uint64_t huge() { return (1ull << 40) + 7; }
std::size_t huge_size() { return SIZE_MAX; }
int takes_int(int x) { return x; }
unsigned takes_unsigned(unsigned x) { return x; }

int Matrix::at(int r, int c) const { return m[r][c]; }
int Aligned::misaligned_by() const { return (int)(((std::uintptr_t)this) % 32); }

int call_twice(IntFn f, int x) { return f(f(x)); }
static IntFn stored;
void store_callback(IntFn f) { stored = f; }
int call_stored(int x) { return stored(x); }
int fire(const Handler& h, int x) { return h.on_event(x) + h.extra; }
int call_throwing_after(IntFn f, int x) {
    int r = f(x);
    throw std::runtime_error("after the callback returned " + std::to_string(r));
}

int call_base(const VirtualBase& b) { return b.f(); }
int call_inner(const HoldsVirtual& h) { return h.inner.f() + h.n; }

ThrowsOps ThrowsOps::operator+(const ThrowsOps& o) const {
    if (v + o.v > 100) throw std::overflow_error("past 100");
    return ThrowsOps{v + o.v};
}
bool ThrowsOps::operator==(const ThrowsOps& o) const {
    if (v < 0) throw std::domain_error("a negative compared");
    return v == o.v;
}

ThrowsDefault::ThrowsDefault() : v(0) { throw std::runtime_error("no default today"); }

ThrowsInDtor::ThrowsInDtor(int v) : v(v) {}
ThrowsInDtor::~ThrowsInDtor() noexcept(false) {
    if (v < 0) throw std::runtime_error("from a destructor");
}

Mover::Mover() : v(11) {}
Mover::Mover(Mover&& o) noexcept : v(o.v) { o.v = 0; }
Mover::~Mover() {}
int Mover::get() const { return v; }

// Where each `Pinned` was built, so one moved or destroyed elsewhere aborts.
static const Pinned* pinned_at[64];
static int n_pinned;
Pinned::Pinned() {
    if (n_pinned == 64) dead("too many Pinned");
    pinned_at[n_pinned++] = this;
}
bool Pinned::ok() const {
    for (int i = 0; i < n_pinned; i++)
        if (pinned_at[i] == this) return true;
    return false;
}
Pinned::~Pinned() {
    for (int i = 0; i < n_pinned; i++) {
        if (pinned_at[i] == this) {
            pinned_at[i] = pinned_at[--n_pinned];
            return;
        }
    }
    dead("a Pinned destroyed where it was never built");
}
Pinned& shared_pinned() {
    static Pinned p;
    return p;
}

int bits_s(const Bits& b) { return b.s; }
unsigned bits_u(const Bits& b) { return b.u; }

}  // namespace hz
