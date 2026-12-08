// A file parsed into many small strings, then the data the program keeps built: the C++ half
// of a whole-program benchmark (tests/bench_programs/README.md). `src/main.dz` is the same
// program in Dazzle, and says what it measures; both must print the same checksum.
//
// Written as a C++ reviewer would accept it: a std::vector of std::string for the parse,
// freed as `parse` returns, and another for the world, returned by value, all on the
// default heap. The Dazzle half's parse lives in its function's region; C++ has no such
// thing unless asked (std::pmr), and is not asked here.
//
// Usage: parse_then_build [strings]
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <string>
#include <vector>

namespace {

// A name of 22 to 33 bytes: the prefix, then one letter per base-4 digit of `i`.
std::string piece(size_t i) {
    std::string s = "tile-entity-component-";
    for (size_t k = i; k > 0; k /= 4) {
        s += k % 2 == 0 ? 'a' : 'b';
    }
    return s;
}

// The temporary: many small strings, gone when it returns.
size_t parse(size_t n) {
    std::vector<std::string> parts;
    for (size_t i = 0; i < n; ++i) {
        parts.push_back(piece(i));
    }
    size_t h = 0;
    for (const std::string& part : parts) {
        h += part.size();
    }
    return h;
}

// The data the program keeps.
std::vector<std::string> build(size_t n) {
    std::vector<std::string> world;
    for (size_t i = 0; i < n; ++i) {
        world.push_back(piece(i + 7));
    }
    return world;
}

// The first argument as a whole number, or `fallback` when there is none or it is not one.
int64_t arg_or(int argc, char** argv, int64_t fallback) {
    if (argc < 2) {
        return fallback;
    }
    char* end = nullptr;
    long long value = std::strtoll(argv[1], &end, 10);
    return end == argv[1] || *end != '\0' ? fallback : int64_t(value);
}

}  // namespace

int main(int argc, char** argv) {
    size_t n = size_t(arg_or(argc, argv, 2000000));
    size_t seed = parse(n);
    std::vector<std::string> world = build(n);
    size_t sum = seed;
    for (const std::string& s : world) {
        sum += s.size();
    }
    std::printf("checksum %zu\n", sum);
    return 0;
}
