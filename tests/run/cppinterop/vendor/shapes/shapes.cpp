#include "shapes.hpp"

#include <stdlib.h>

namespace shapes {

int counter_global = 5;

int tally_global() { return counter_global; }

const char* library_name() { return "shapes"; }

int area_of(Kind kind, int size) {
    return kind == Kind::Square ? size * size : 3 * size;
}

int length_sq(const Point& p) { return p.x * p.x + p.y * p.y; }

int scaled(int value, int times, int plus) { return value * times + plus; }

int describe(int value) { return value; }
int describe(Point p, int weight) { return (p.x + p.y) * weight; }
int describe(unsigned value, unsigned bias) { return static_cast<int>(value + bias) * 100; }

void halve(float rgb[3]) {
    for (int i = 0; i < 3; i++) {
        rgb[i] *= 0.5f;
    }
}

float total(const float rgb[3]) { return rgb[0] + rgb[1] + rgb[2]; }

void translate(Point& p, int dx, int dy) {
    p.x += dx;
    p.y += dy;
}

namespace geom {

static int abs_of(int v) { return v < 0 ? -v : v; }

int manhattan(Point a, Point b) {
    return abs_of(a.x - b.x) + abs_of(a.y - b.y);
}

}  // namespace geom

Counter::Counter(int start) : total(start) {}

int Counter::value() const { return total; }

void Counter::add(int by) { total += by; }

void Counter::add(Point p) { total += p.x + p.y; }

int Summer::total(const int xs[4]) const { return xs[0] + xs[1] + xs[2] + xs[3]; }

int Summer::total(int a, int b) const { return a + b; }

Anchored::Anchored(int id) : self(this), value(id) {}

Anchored::Anchored(Anchored&& other) : self(this), value(other.value) { other.value = 0; }

Anchored::~Anchored() {}

int Anchored::id() const { return self == this ? value : -1; }

static int buffers_alive = 0;

Buffer::Buffer(int count) : data((int*)calloc((size_t)count, sizeof(int))), count(count) {
    buffers_alive++;
}

Buffer::~Buffer() {
    free(data);
    buffers_alive--;
}

int Buffer::alive() { return buffers_alive; }

int Buffer::widest(int a, int b) { return a > b ? a : b; }

int Buffer::widest(int a, int b, int c) { return widest(widest(a, b), c); }

int Buffer::rounded(int n, int to) { return (n + to - 1) / to * to; }

Buffer::Stats Buffer::stats() const { return Stats{reads, writes}; }

void Buffer::set_mode(Mode mode) {
    current = mode;
    if (mode == Mode::Write) {
        writes++;
    } else {
        reads++;
    }
}

Buffer::Mode Buffer::mode() const { return current; }

Buffer::Secret* Buffer::secret() { return nullptr; }

Buffer::Hidden Buffer::hidden() const { return Hidden{count}; }

int Buffer::len() const { return count; }

int Buffer::sum() const {
    int total = 0;
    for (int i = 0; i < count; i++) {
        total += data[i];
    }
    return total;
}

std::size_t letters(std::string_view text) { return text.size(); }

float weigh(std::span<const float> xs) {
    float sum = 0;
    for (float x : xs) {
        sum += x;
    }
    return sum;
}

void stamp(std::span<int> xs, int value) {
    for (int& x : xs) {
        x = value;
    }
}

static std::string the_label = "shapes";
std::string* label() { return &the_label; }
std::size_t label_len(const std::string* s) { return s->size(); }
std::string shout(const std::string& s) { return s + "!"; }

static std::vector<int> the_ints;
std::vector<int>* ints(int n) {
    the_ints.assign(static_cast<std::size_t>(n), 1);
    return &the_ints;
}
void push_int(std::vector<int>* v, int x) { v->push_back(x); }
int sum_ints(const std::vector<int>* v) {
    int sum = 0;
    for (int x : *v) {
        sum += x;
    }
    return sum;
}
static std::vector<std::string> the_words = {"one", "two", "three"};
std::vector<std::string>* words() { return &the_words; }
std::size_t count_words(const std::vector<std::string>* w) { return w->size(); }

void Buffer::fill(int value) {
    for (int i = 0; i < count; i++) {
        data[i] = value;
    }
}

Vec2 Vec2::operator+(const Vec2& o) const { return Vec2{x + o.x, y + o.y}; }

Vec2 Vec2::operator*(float k) const { return Vec2{x * k, y * k}; }

Vec2 Vec2::operator-() const { return Vec2{-x, -y}; }

Vec2& Vec2::operator+=(const Vec2& o) {
    x += o.x;
    y += o.y;
    return *this;
}

bool Vec2::operator==(const Vec2& o) const { return x == o.x && y == o.y; }

bool Vec2::operator!=(const Vec2& o) const { return !(*this == o); }

bool Vec2::operator<(const Vec2& o) const { return x < o.x || (x == o.x && y < o.y); }

float Vec2::operator()(int axis) const { return axis == 0 ? x : y; }

Vec2 operator-(const Vec2& a, const Vec2& b) { return Vec2{a.x - b.x, a.y - b.y}; }

Grid::Grid() {}

float& Grid::operator[](int i) { return cells[i]; }

const float& Grid::operator[](int i) const { return cells[i]; }

}  // namespace shapes
