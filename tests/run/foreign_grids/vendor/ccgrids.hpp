#pragma once
namespace ccg {
inline void ident(float m[2][2]) { m[0][0] = m[1][1] = 1.0f; m[0][1] = m[1][0] = 0.0f; }
inline float trace(const float m[2][2]) { return m[0][0] + m[1][1]; }
inline float dflt(float (*m)[2], const float by[2][2] = nullptr) { return m[0][0] + (by ? 1.0f : 0.5f); }
inline int total(const int (&a)[4]) { return a[0] + a[1] + a[2] + a[3]; }
inline void fill(int (&a)[4], int v) { a[0] = a[1] = a[2] = a[3] = v; }
inline void bump(long& n, char& c, const long& by) { n += by; ++c; }
struct Letter { char c = 'a'; long n = 3; };
class Board {
public:
    Board() : cells{{1, 2}, {3, 4}} {}
    int sum(const int by[2][2]) const {
        return cells[0][0] * by[0][0] + cells[0][1] * by[0][1] + cells[1][0] * by[1][0]
            + cells[1][1] * by[1][1];
    }

private:
    int cells[2][2];
};
}
