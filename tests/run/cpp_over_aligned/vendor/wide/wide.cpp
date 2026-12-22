#include "wide.hpp"

#include <cstdint>

int Aligned::misaligned_by() const { return (int)(((std::uintptr_t)this) % 32); }
