// N-body gravity, the parallel benchmark (tests/bench_programs/README.md): every step, each
// body's acceleration is computed from all the others on every core, and then the bodies
// are moved on one. `src/main.dz` and `rust/` are the same program in Dazzle and Rust, and
// all must print the same checksum, so every float expression is written alike in each and
// nothing is reordered (`-ffp-contract=off`).
//
// Written as a C++17 reviewer would accept it with the standard library alone: a
// `std::thread` per core each step, the bodies split into one range per thread, all joined
// before the bodies move. The standard library has no thread pool, and its parallel
// algorithms need TBB.
//
// Usage: nbody [bodies] [steps]

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <thread>
#include <vector>

// SplitMix64, the same generator the other halves write out.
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

    // A number in -1 to 1, in steps of a thousandth.
    float unit() { return float(next() % 2001) / 1000.0f - 1.0f; }

private:
    uint64_t state_;
};

struct Body {
    float x, y, z, mass;
};

struct Vec {
    float x, y, z;
};

constexpr float kStep = 0.01f;
constexpr float kSoftening = 0.01f;

// The acceleration on body `i` from every body.
Vec acceleration(const std::vector<Body>& bodies, size_t i) {
    const Body b = bodies[i];
    float ax = 0.0f, ay = 0.0f, az = 0.0f;
    for (const Body& other : bodies) {
        float dx = other.x - b.x;
        float dy = other.y - b.y;
        float dz = other.z - b.z;
        float d2 = dx * dx + dy * dy + dz * dz + kSoftening;
        float inv = 1.0f / std::sqrt(d2);
        float s = other.mass * inv * inv * inv;
        ax += dx * s;
        ay += dy * s;
        az += dz * s;
    }
    return Vec{ax, ay, az};
}

// Every acceleration, one contiguous range per core, the last on this thread.
void accelerate(const std::vector<Body>& bodies, std::vector<Vec>& out, unsigned cores) {
    const size_t n = out.size();
    const size_t size = (n + cores - 1) / cores;
    auto fill = [&](size_t from, size_t to) {
        for (size_t i = from; i < to; ++i) out[i] = acceleration(bodies, i);
    };
    std::vector<std::thread> threads;
    size_t from = 0;
    for (; from + size < n; from += size) threads.emplace_back(fill, from, from + size);
    fill(from, n);
    for (std::thread& t : threads) t.join();
}

uint64_t mix(uint64_t checksum, float value) {
    // The value's bits, so a difference in the last place shows.
    uint32_t bits;
    std::memcpy(&bits, &value, sizeof bits);
    return (checksum ^ bits) * 1099511628211ull;
}

int main(int argc, char** argv) {
    int64_t count = argc > 1 ? std::strtoll(argv[1], nullptr, 10) : 4000;
    int64_t steps = argc > 2 ? std::strtoll(argv[2], nullptr, 10) : 60;
    const unsigned cores = std::max(1u, std::thread::hardware_concurrency());

    Rng rng(7);
    std::vector<Body> bodies;
    std::vector<Vec> velocities;
    std::vector<Vec> accelerations;
    for (int64_t i = 0; i < count; ++i) {
        float x = rng.unit();
        float y = rng.unit();
        float z = rng.unit();
        bodies.push_back(Body{x, y, z, 1.0f / float(count)});
        velocities.push_back(Vec{0.0f, 0.0f, 0.0f});
        accelerations.push_back(Vec{0.0f, 0.0f, 0.0f});
    }

    for (int64_t step = 0; step < steps; ++step) {
        accelerate(bodies, accelerations, cores);
        for (size_t i = 0; i < bodies.size(); ++i) {
            velocities[i].x += accelerations[i].x * kStep;
            velocities[i].y += accelerations[i].y * kStep;
            velocities[i].z += accelerations[i].z * kStep;
            bodies[i].x += velocities[i].x * kStep;
            bodies[i].y += velocities[i].y * kStep;
            bodies[i].z += velocities[i].z * kStep;
        }
    }

    uint64_t checksum = 1469598103934665603ull;
    for (size_t i = 0; i < bodies.size(); ++i) {
        checksum = mix(checksum, bodies[i].x);
        checksum = mix(checksum, bodies[i].y);
        checksum = mix(checksum, bodies[i].z);
        checksum = mix(checksum, velocities[i].x);
        checksum = mix(checksum, velocities[i].y);
        checksum = mix(checksum, velocities[i].z);
    }
    std::printf("%lld bodies, %lld steps\n", (long long)count, (long long)steps);
    std::printf("checksum %llu\n", (unsigned long long)checksum);
    return 0;
}
