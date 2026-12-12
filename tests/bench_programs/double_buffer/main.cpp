// A game's event queue as a double buffer: the C++ half of a whole-program benchmark
// (tests/bench_programs/README.md). `src/main.dz` is the same program in Dazzle and says
// what it measures; both must print the same checksum.
//
// Written as a C++ reviewer would accept it: the queue is a std::vector<Event>, taken each
// frame with std::exchange, which leaves it empty with no array, so it grows again on the
// default heap as the frame's handlers queue the next frame's events. `level` makes the queue
// in a function called once a level; `run` makes one in main and clear()s it at each level's
// start. Both are on the heap, so they cost the same here: the two forms are for the Dazzle
// half, whose queue is in a region.
//
// Usage: double_buffer [frames] [level|run]
#include <cerrno>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <utility>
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

// 16 bytes and a label, which every sixteenth event has.
struct Event {
    int32_t kind = 0;
    uint32_t target = 0;
    int64_t amount = 0;
    std::string label;
};

// The events of this frame and the next.
class Queue {
public:
    void push(Event e) { pending_.push_back(std::move(e)); }
    size_t size() const { return pending_.size(); }
    // Every event queued so far, and the queue left empty for the next frame's.
    std::vector<Event> drain() { return std::exchange(pending_, {}); }
    void clear() { pending_.clear(); }

private:
    std::vector<Event> pending_;
};

constexpr size_t UNITS = 4096;
constexpr int64_t LEVELS = 8;

// How many events frame `frame` spawns besides those queued: 30,000 to 49,999.
size_t count(int64_t frame) { return size_t(30000 + frame * 7919 % 20000); }

void spawn(Queue& queue, Rng& rng, int64_t frame) {
    size_t n = count(frame);
    for (size_t i = 0; i < n; ++i) {
        uint64_t r = rng.next();
        int32_t kind = int32_t(r & 3);
        uint32_t target = uint32_t((r >> 8) & 4095);
        int64_t amount = int64_t((r >> 20) & 63) - 16;
        if (i % 16 == 0) {
            std::string label = "e" + std::to_string(frame) + "-" + std::to_string(r & 0xFFF);
            queue.push(Event{kind, target, amount, std::move(label)});
        } else {
            queue.push(Event{kind, target, amount, {}});
        }
    }
}

// Handles every event taken from the queue: a hit or a heal changes a unit, and a hit that
// leaves it below zero queues its death for the next frame, which queues a respawn.
uint64_t handle(Queue& queue, std::vector<int64_t>& hp, const std::vector<Event>& batch,
                uint64_t sum) {
    uint64_t h = sum;
    for (const Event& e : batch) {
        size_t t = e.target;
        if (e.kind == 0 || e.kind == 1) {
            hp[t] -= e.amount;
            if (hp[t] < 0) {
                queue.push(Event{2, e.target, hp[t], {}});
            }
        } else if (e.kind == 2) {
            queue.push(Event{3, e.target, 100, "r" + std::to_string(t)});
        } else {
            hp[t] = e.amount;
        }
        h = (h ^ (uint64_t(e.kind) ^ uint64_t(e.target) ^ uint64_t(e.amount)) ^
             uint64_t(e.label.size())) *
            1099511628211ull;
    }
    return h;
}

uint64_t frames_of(Queue& queue, Rng& rng, int64_t level, int64_t frames, uint64_t sum) {
    std::vector<int64_t> hp;
    for (size_t i = 0; i < UNITS; ++i) {
        hp.push_back(100);
    }
    uint64_t h = sum;
    for (int64_t frame = 0; frame < frames; ++frame) {
        spawn(queue, rng, level * frames + frame);
        std::vector<Event> batch = queue.drain();
        h = handle(queue, hp, batch, h);
    }
    return (h ^ uint64_t(queue.size())) * 1099511628211ull;
}

// One level, its queue made in this call.
uint64_t level(Rng& rng, int64_t level, int64_t frames, uint64_t sum) {
    Queue queue;
    return frames_of(queue, rng, level, frames, sum);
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
    int64_t frames = argc > 1 ? parse_or(argv[1], 100) : 100;
    bool run = argc > 2 && std::strcmp(argv[2], "run") == 0;

    Rng rng(1234);
    uint64_t sum = 1469598103934665603ull;
    if (run) {
        Queue queue;
        for (int64_t l = 0; l < LEVELS; ++l) {
            queue.clear();
            sum = frames_of(queue, rng, l, frames, sum);
        }
    } else {
        for (int64_t l = 0; l < LEVELS; ++l) {
            sum = level(rng, l, frames, sum);
        }
    }
    std::printf("%lld frames, %s\n", (long long)(frames * LEVELS), run ? "run" : "level");
    std::printf("checksum %llu\n", (unsigned long long)sum);
    return 0;
}
