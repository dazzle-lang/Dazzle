#include "thrower.hpp"

#include <stdexcept>

namespace thrower {

int checked(int x) {
    if (x < 0) {
        throw std::invalid_argument("negative");
    }
    return x * 2;
}

int odd_throw(int x) {
    if (x < 0) {
        throw 7;
    }
    return x;
}

Gauge::Gauge(int limit) : limit(limit) {}

int Gauge::read(int value) const {
    if (value > limit) {
        throw std::out_of_range("over the limit");
    }
    return value;
}

}
