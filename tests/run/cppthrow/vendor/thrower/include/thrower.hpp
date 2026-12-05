#pragma once

namespace thrower {

// Throws `std::invalid_argument` for a negative `x`.
int checked(int x);

// Throws an `int`, which is not a `std::exception`, for a negative `x`.
int odd_throw(int x);

class Gauge {
public:
    // Throws `std::out_of_range` for a reading above 100.
    explicit Gauge(int limit);
    int read(int value) const;

private:
    int limit;
};

}
