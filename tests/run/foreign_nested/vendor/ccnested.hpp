#pragma once
namespace cn {
enum { LOW = 2, HIGH = 5 };
class Pool {
public:
    enum { SIZE = 64, ALIGN = 16 };
    Pool() {}
    int size() const { return SIZE; }

private:
    enum { SECRET = 9 };
};
}
namespace cn {
// No constructor of its own, and members C++ initialises: `V3()` is the one C++ gives it.
struct V3 {
    float x = 1.5f;
    float y = 2.0f;
};
}
struct Plain {
    struct Part { int p; } part;
    enum { PARTS = 3 };
};
inline int part_p(const Plain::Part& part) { return part.p; }
