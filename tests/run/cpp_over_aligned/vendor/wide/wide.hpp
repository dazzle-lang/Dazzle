#pragma once

// A type over-aligned for `malloc` and for a plain stack, as one of AVX's vectors is.
struct alignas(32) Aligned {
    float x;
    int misaligned_by() const;  // how far `this` is from its alignment
};
