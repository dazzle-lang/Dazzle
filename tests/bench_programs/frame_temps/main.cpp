// A game's per-frame temporaries: the C++ half of a whole-program benchmark
// (tests/bench_programs/README.md). `src/main.dz` is the same program in Dazzle and says
// what it measures; both must print the same checksum.
//
// Written as a C++ reviewer would accept it: each frame's particles and labels are a
// std::vector and a std::vector<std::string> declared in the loop's body, on the default
// heap, so their arrays are allocated and freed every frame. `reuse` hoists them out of the
// loop and clear()s them, so their arrays grow once and are kept. The particles are pushed
// one at a time, without a reserve, as the Dazzle half grows its list.
//
// Usage: frame_temps [frames] [fresh|reuse]
#include <cerrno>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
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

// 32 bytes, so 131,072 of them are 4 MiB.
struct Particle {
    int32_t x = 0;
    int32_t y = 0;
    int32_t vx = 0;
    int32_t vy = 0;
    int32_t life = 0;
    int32_t kind = 0;
    uint64_t seed = 0;
};

// How many particles frame `frame` spawns: 100,000 to 129,999.
size_t count(int64_t frame) { return size_t(100000 + frame * 7919 % 30000); }

void spawn(std::vector<Particle>& particles, std::vector<std::string>& labels, Rng& rng,
           int64_t frame) {
    size_t n = count(frame);
    for (size_t i = 0; i < n; ++i) {
        uint64_t r = rng.next();
        particles.push_back(Particle{
            int32_t(r & 0xFFFF),
            int32_t((r >> 16) & 0xFFFF),
            int32_t((r >> 32) & 15) - 8,
            int32_t((r >> 36) & 15) - 8,
            int32_t((r >> 40) & 255),
            int32_t(i % 6),
            r,
        });
        if (i % 64 == 0) {
            labels.push_back("p" + std::to_string(frame) + "-" + std::to_string(r & 0xFFF));
        }
    }
}

// Step every particle once and fold the frame into `sum`, as drawing would read it.
uint64_t fold(std::vector<Particle>& particles, const std::vector<std::string>& labels,
              uint64_t sum) {
    uint64_t h = sum;
    for (Particle& p : particles) {
        p.x += p.vx;
        p.y += p.vy;
        p.life -= 1;
        h = (h ^ uint64_t(int64_t(p.x ^ p.y ^ p.life))) * 1099511628211ull;
    }
    for (const std::string& s : labels) {
        h = (h ^ uint64_t(s.size())) * 1099511628211ull;
    }
    return h;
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
    int64_t frames = argc > 1 ? parse_or(argv[1], 500) : 500;
    bool reuse = argc > 2 && std::strcmp(argv[2], "reuse") == 0;

    Rng rng(1234);
    uint64_t sum = 1469598103934665603ull;
    if (reuse) {
        std::vector<Particle> particles;
        std::vector<std::string> labels;
        for (int64_t frame = 0; frame < frames; ++frame) {
            particles.clear();
            labels.clear();
            spawn(particles, labels, rng, frame);
            sum = fold(particles, labels, sum);
        }
    } else {
        for (int64_t frame = 0; frame < frames; ++frame) {
            std::vector<Particle> particles;
            std::vector<std::string> labels;
            spawn(particles, labels, rng, frame);
            sum = fold(particles, labels, sum);
        }
    }
    std::printf("%lld frames, %s\n", (long long)frames, reuse ? "reuse" : "fresh");
    std::printf("checksum %llu\n", (unsigned long long)sum);
    return 0;
}
