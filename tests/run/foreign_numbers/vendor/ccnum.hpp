#pragma once

#define CC_MASK 0xFFFFFFFF
#define CC_FULL 0xFFFFFFFFFFFFFFFFULL
#define CC_LOWEST (-9223372036854775807LL - 1)

namespace num {
enum Wide : unsigned { WIDE_TOP = 0xFFFFFFFFu, WIDE_LOW = 1 };
enum Huge : unsigned long long { HUGE_TOP = 0xFFFFFFFFFFFFFFFFULL };
enum class Scoped : long long { Far = 5000000000 };
constexpr unsigned long long LIMIT = ~0ULL;
struct Box {
    static constexpr long long FAR = -5000000000;
    enum { ROOM = 4 };
    int n = 0;
};
}  // namespace num
