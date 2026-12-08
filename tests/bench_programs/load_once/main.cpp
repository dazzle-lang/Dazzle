// A large temporary used once, then data the program keeps: the C++ half of a
// whole-program benchmark (tests/bench_programs/README.md). `src/main.dz` is the same
// program in Dazzle and says what it measures; both must print the same checksum.
//
// Written as a C++ reviewer would accept it: `load`'s scratch vector is a local, freed when
// it returns, and `build` returns the vector `main` keeps, moved into place. Both grow one
// push_back at a time, without a reserve, as the Dazzle half's lists do.
//
// Usage: load_once [elements] [passes]
#include <cerrno>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <vector>

namespace {

// SplitMix64, the same generator the Dazzle half writes out.
class Rng {
public:
    explicit Rng(uint64_t seed) : state_(seed) {}

    uint64_t next() {
        state_ += 0x9E3779B97F4A7C15ull;
        uint64_t z = state_;
        z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9ull;
        z = (z ^ (z >> 27)) * 0x94D049BB133111EBull;
        return z ^ (z >> 31);
    }

private:
    uint64_t state_;
};

// The temporary, freed on return.
uint64_t load(Rng& rng, size_t n) {
    std::vector<uint64_t> scratch;
    for (size_t i = 0; i < n; ++i) {
        scratch.push_back(rng.next());
    }
    uint64_t h = 0;
    for (uint64_t v : scratch) {
        h ^= v;
    }
    return h;
}

// The data the program keeps.
std::vector<uint64_t> build(Rng& rng, size_t n) {
    std::vector<uint64_t> world;
    for (size_t i = 0; i < n; ++i) {
        world.push_back(rng.next());
    }
    return world;
}

// The whole argument as a number, or `fallback` if it is not one, as Dazzle's `parse_i64`.
int64_t parse_or(const char* text, int64_t fallback) {
    char* end = nullptr;
    errno = 0;
    long long v = std::strtoll(text, &end, 10);
    return end == text || *end != '\0' || errno == ERANGE ? fallback : int64_t(v);
}

}  // namespace

int main(int argc, char** argv) {
    int64_t n = argc > 1 ? parse_or(argv[1], 16000000) : 16000000;
    int64_t passes = argc > 2 ? parse_or(argv[2], 1) : 1;

    Rng rng(7);
    uint64_t seed = load(rng, size_t(n));
    std::vector<uint64_t> world;
    for (int64_t pass = 0; pass < passes; ++pass) {
        world = build(rng, size_t(n));
    }
    uint64_t sum = seed;
    for (uint64_t v : world) {
        sum = (sum ^ v) * 1099511628211ull;
    }
    std::printf("checksum %llu\n", (unsigned long long)sum);
    return 0;
}
