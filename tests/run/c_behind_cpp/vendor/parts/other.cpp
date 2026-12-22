#include "other.h"
#include "parts.h"

int other_counts(void) {
    PartsLarge large = {1.0, 2, 3.0f};
    return parts_large(1, large, 1.0).i;
}
