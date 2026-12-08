// A game's frame of several systems whose temporaries come and go at different sizes and
// rates: the C++ half of a whole-program benchmark (tests/bench_programs/README.md).
// `src/main.dz` is the same program in Dazzle and describes it in full; both must print the
// same checksum.
//
// Written as a C++ reviewer would accept it: each system builds its std::vector,
// std::unordered_map, std::priority_queue and std::string temporaries fresh in the function
// that uses them, on the default heap, and they are freed when it returns.
// std::pmr::monotonic_buffer_resource could give each system an arena; that is what the
// Dazzle compiler does by itself (spec §14.6), and is not what C++ does unless asked.
//
// Usage: frame_systems [frames] [each]
#include <algorithm>
#include <charconv>
#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <functional>
#include <queue>
#include <string>
#include <string_view>
#include <system_error>
#include <unordered_map>
#include <vector>

namespace {

constexpr uint64_t kPrime = 1099511628211ull;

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

    uint64_t below(uint64_t n) { return next() % n; }

private:
    uint64_t state_;
};

// 32 bytes.
struct Particle {
    int32_t x;
    int32_t y;
    int32_t vx;
    int32_t vy;
    int32_t life;
    int32_t kind;
    uint64_t seed;
};

// Every frame: spawn the frame's particles, step them, sort their keys, fold them in.
uint64_t movement(Rng& rng, uint64_t sum) {
    size_t n = 70000 + size_t(rng.below(30000));
    std::vector<Particle> particles;
    for (size_t i = 0; i < n; ++i) {
        uint64_t r = rng.next();
        particles.push_back(Particle{int32_t(r & 0xFFFF), int32_t((r >> 16) & 0xFFFF),
                                     int32_t((r >> 32) & 15) - 8, int32_t((r >> 36) & 15) - 8,
                                     int32_t((r >> 40) & 255), int32_t(i % 6), r});
    }
    std::vector<uint32_t> keys;
    for (Particle& p : particles) {
        p.x += p.vx;
        p.y += p.vy;
        keys.push_back((uint32_t(p.y) & 0xFFFF) << 16 | (uint32_t(p.x) & 0xFFFF));
    }
    std::sort(keys.begin(), keys.end());
    uint64_t h = sum;
    for (size_t i = 0; i < keys.size(); i += 64) {
        h = (h ^ keys[i]) * kPrime;
    }
    return h;
}

struct Cell {
    int32_t x = 0;
    int32_t y = 0;

    bool operator==(const Cell& o) const { return x == o.x && y == o.y; }
    bool operator!=(const Cell& o) const { return !(*this == o); }
};

struct CellHash {
    size_t operator()(const Cell& c) const noexcept {
        size_t seed = std::hash<int32_t>{}(c.x);
        size_t h = std::hash<int32_t>{}(c.y);
        return seed ^ (h + 0x9E3779B97F4A7C15ull + (seed << 6) + (seed >> 2));
    }
};

class Grid {
public:
    Grid(int32_t width, int32_t height, Rng& rng) : width_(width), height_(height) {
        size_t cells = size_t(width) * size_t(height);
        walls_.reserve(cells);
        for (size_t i = 0; i < cells; ++i) {
            walls_.push_back(rng.below(100) < 25);
        }
    }

    int32_t width() const { return width_; }

    bool is_open(Cell c) const {
        if (c.x < 0 || c.y < 0 || c.x >= width_ || c.y >= height_) {
            return false;
        }
        return !walls_[size_t(c.y) * size_t(width_) + size_t(c.x)];
    }

    Cell random_open(Rng& rng) const {
        Cell c;
        do {
            c.x = int32_t(rng.below(uint64_t(width_)));
            c.y = int32_t(rng.below(uint64_t(height_)));
        } while (!is_open(c));
        return c;
    }

private:
    int32_t width_;
    int32_t height_;
    // Not std::vector<bool>: the Dazzle half stores one byte per cell, and a reviewer would
    // not want the bit-packed specialisation in a hot loop either.
    std::vector<uint8_t> walls_;
};

// The open set's entry, in the same total order as the Dazzle `Node`: by f, then the
// deeper node, then position.
struct Node {
    int32_t f;
    int32_t g;
    Cell cell;
};

bool operator>(const Node& a, const Node& b) {
    if (a.f != b.f) return a.f > b.f;
    if (a.g != b.g) return a.g < b.g;
    if (a.cell.y != b.cell.y) return a.cell.y > b.cell.y;
    return a.cell.x > b.cell.x;
}

int32_t distance(Cell a, Cell b) {
    return std::abs(a.x - b.x) + std::abs(a.y - b.y);
}

constexpr int32_t kStepsX[4] = {1, 0, -1, 0};
constexpr int32_t kStepsY[4] = {0, 1, 0, -1};

// One A* query: the path's length and a hash of its cells, or the nodes expanded when the
// goal cannot be reached.
uint64_t find_path(const Grid& grid, Cell start, Cell goal) {
    std::priority_queue<Node, std::vector<Node>, std::greater<Node>> open;
    std::unordered_map<Cell, int32_t, CellHash> best;
    std::unordered_map<Cell, Cell, CellHash> came_from;
    uint64_t expanded = 0;
    best[start] = 0;
    open.push(Node{distance(start, goal), 0, start});
    while (!open.empty()) {
        Node node = open.top();
        open.pop();
        // A stale entry: this cell was reached more cheaply after it was pushed.
        if (node.g > best.at(node.cell)) {
            continue;
        }
        ++expanded;
        if (node.cell == goal) {
            uint64_t h = uint64_t(node.g);
            for (Cell at = goal; at != start; at = came_from.at(at)) {
                h = (h ^ uint64_t(int64_t(at.y * grid.width() + at.x))) * kPrime;
            }
            return h;
        }
        for (int d = 0; d < 4; ++d) {
            Cell next{node.cell.x + kStepsX[d], node.cell.y + kStepsY[d]};
            if (!grid.is_open(next)) {
                continue;
            }
            int32_t g = node.g + 1;
            auto [it, inserted] = best.try_emplace(next, INT32_MAX);
            if (g >= it->second) {
                continue;
            }
            it->second = g;
            came_from[next] = node.cell;
            open.push(Node{g + distance(next, goal), g, next});
        }
    }
    return expanded;
}

// On about half the frames, 2 to 12 queries.
uint64_t plan(const Grid& grid, Rng& rng, uint64_t sum) {
    if (rng.below(2) == 0) {
        return sum;
    }
    uint64_t queries = 2 + rng.below(11);
    uint64_t h = sum;
    for (uint64_t q = 0; q < queries; ++q) {
        Cell start = grid.random_open(rng);
        Cell goal = grid.random_open(rng);
        h = (h ^ find_path(grid, start, goal)) * kPrime;
    }
    return h;
}

// A spike: a map of 150,000 to 400,000 flows and the sorted list of its keys.
uint64_t flows(Rng& rng, uint64_t sum) {
    uint64_t n = 150000 + rng.below(250000);
    std::unordered_map<uint64_t, uint64_t> amounts;
    for (uint64_t i = 0; i < n; ++i) {
        amounts[rng.below(n * 2)] += i;
    }
    std::vector<uint64_t> keys;
    for (const auto& [key, amount] : amounts) {
        keys.push_back(key);
    }
    std::sort(keys.begin(), keys.end());
    uint64_t h = sum;
    for (size_t i = 0; i < keys.size(); i += 256) {
        h = (h ^ keys[i] ^ amounts.at(keys[i])) * kPrime;
    }
    return h;
}

// Every frame: the labels a window draws.
uint64_t ui(Rng& rng, int64_t frame, uint64_t sum) {
    std::vector<std::string> labels;
    for (int i = 0; i < 300; ++i) {
        uint64_t hp = rng.below(100);
        labels.push_back("unit " + std::to_string(i) + " hp " + std::to_string(hp) + " frame " +
                         std::to_string(frame));
    }
    uint64_t h = sum;
    for (const std::string& s : labels) {
        h = (h ^ uint64_t(s.size())) * kPrime;
    }
    return h;
}

// An optional sign and digits, nothing else, as the Dazzle half's `parse_i64` reads it;
// anything else is the default.
int64_t parse_or(std::string_view s, int64_t fallback) {
    if (!s.empty() && s[0] == '+') {
        s.remove_prefix(1);
        if (!s.empty() && s[0] == '-') {
            return fallback;
        }
    }
    int64_t value = 0;
    auto [end, ec] = std::from_chars(s.data(), s.data() + s.size(), value);
    if (s.empty() || ec != std::errc() || end != s.data() + s.size()) {
        return fallback;
    }
    return value;
}

}  // namespace

int main(int argc, char** argv) {
    int64_t frames = argc > 1 ? parse_or(argv[1], 600) : 600;
    // `each` prints every frame: its time and whether the flow field's spike ran in it.
    bool each = argc > 2 && std::strcmp(argv[2], "each") == 0;
    Rng rng(2026);
    Grid grid(192, 192, rng);
    uint64_t sum = 1469598103934665603ull;
    std::vector<uint64_t> times;
    uint64_t quiet = 0;
    for (int64_t frame = 0; frame < frames; ++frame) {
        auto began = std::chrono::steady_clock::now();
        sum = movement(rng, sum);
        sum = plan(grid, rng, sum);
        bool spike = quiet == 0;
        if (spike) {
            sum = flows(rng, sum);
            quiet = 1 + rng.below(4);
        } else {
            --quiet;
        }
        sum = ui(rng, frame, sum);
        uint64_t took = uint64_t(std::chrono::duration_cast<std::chrono::nanoseconds>(
                                     std::chrono::steady_clock::now() - began)
                                     .count());
        times.push_back(took);
        if (each) {
            std::printf("frame %lld %llu %d\n", (long long)frame,
                        (unsigned long long)(took / 1000), spike ? 1 : 0);
        }
    }
    std::sort(times.begin(), times.end());
    auto at = [&](size_t q) {
        return (unsigned long long)(times[(times.size() - 1) * q / 100] / 1000);
    };
    std::printf("frame_us p50 %llu p99 %llu max %llu\n", at(50), at(99),
                (unsigned long long)(times.back() / 1000));
    std::printf("checksum %llu\n", (unsigned long long)sum);
    return 0;
}
