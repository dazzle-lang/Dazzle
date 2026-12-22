#include "parts.h"

#include <cstdlib>
#include <vector>

static int32_t twice(int32_t value) { return value * 2; }

int32_t parts_count = 1;
int32_t parts_table[3] = {10, 20, 30};
PartsStep parts_step_ptr = twice;

PartsBits parts_bits(void) {
    PartsBits bits = {};
    bits.kind = 3;
    bits.level = 9;
    bits.wide = 0x1234567890;
    return bits;
}

int32_t parts_bits_sum(PartsBits bits) {
    return bits.kind + bits.level + static_cast<int32_t>(bits.wide >> 32);
}

PartsFlags parts_flags(PartsFlags flags) {
    flags.on = !flags.on;
    flags.mode += 1;
    flags.after += 2;
    return flags;
}

PartsSmall parts_small(PartsSmall a, float by) { return {a.x * by, a.y * by}; }

PartsOdd parts_odd(PartsOdd odd, int32_t add) {
    for (uint8_t &b : odd.bytes) b = static_cast<uint8_t>(b + add);
    return odd;
}

PartsLarge parts_large(int32_t before, PartsLarge large, double after) {
    parts_count += 1;
    return {large.d + after, large.i + before, large.f};
}

PartsLarge parts_visit(PartsVisit visit, PartsLarge large) {
    return visit(large, PartsSmall{1.5f, 2.5f}, 2.0f);
}

int32_t *parts_make(int32_t n) {
    std::vector<int32_t> made;
    for (int32_t i = 0; i < n; i++) made.push_back(i * i);
    int32_t *xs = static_cast<int32_t *>(std::malloc(made.size() * sizeof(int32_t)));
    for (int32_t i = 0; i < n; i++) xs[i] = made[i];
    return xs;
}

int32_t parts_take(int32_t *xs, int32_t n) {
    int32_t sum = 0;
    for (int32_t i = 0; i < n; i++) sum += xs[i];
    std::free(xs);
    return sum;
}
