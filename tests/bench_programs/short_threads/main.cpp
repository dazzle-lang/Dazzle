// Short threads, one after another: the C++ half of a whole-program benchmark
// (tests/bench_programs/README.md). `src/main.dz` is the same program in Dazzle, and says
// what it measures; both must print the same checksum.
//
// Written as a C++ reviewer would accept it with the standard library alone: a std::thread
// per job, joined before the next starts, each building its own std::vector on the default
// heap and adding its sum to one std::atomic.
//
// Usage: short_threads [threads]
#include <atomic>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <thread>
#include <vector>

namespace {

std::atomic<uint64_t> total{0};

// A small job on its own thread: a list of 1,000 numbers.
void job(uint64_t id) {
    std::vector<uint64_t> xs;
    for (uint64_t i = 0; i < 1000; ++i) {
        xs.push_back(i + id);
    }
    uint64_t sum = 0;
    for (uint64_t x : xs) {
        sum += x;
    }
    total += sum;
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
    int64_t n = arg_or(argc, argv, 20000);
    for (int64_t i = 0; i < n; ++i) {
        std::thread t(job, uint64_t(i));
        t.join();
    }
    std::printf("checksum %llu\n", (unsigned long long)total.load());
    return 0;
}
