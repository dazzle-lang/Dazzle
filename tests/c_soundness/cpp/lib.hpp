#pragma once
#include <cstdlib>
#include <memory>
#include <vector>

struct Node {
    std::unique_ptr<Node> kid;
    std::vector<int> xs;
    int n = 1;

    Node() {}
    Node &child() {
        if (!kid) {
            kid = std::make_unique<Node>();
            kid->n = 77;
        }
        return *kid;
    }
    int &at() {
        if (xs.empty()) xs.push_back(5);
        return xs[0];
    }
    void grow() { xs.resize(xs.size() + 1000); }
};

inline Node g_node;
inline void new_global() { g_node = Node(); }

// It keeps memory behind a raw pointer, and has no destructor to say so.
struct Plain {
    int *p;
    int n;

    int &at() {
        if (!p) {
            p = (int *)malloc(sizeof(int));
            *p = 5;
        }
        return *p;
    }
    void grow() {
        free(p);
        p = (int *)malloc(4000);
        *p = 9;
    }
};

struct V2 {
    float x, y;
    float sum() const { return x + y; }
};

inline Plain g_plain;
inline void grows(Plain &a) { a.grow(); }
inline void grow_global() { g_plain.grow(); }
inline void doubled(V2 &a) { a.x *= 2; a.y *= 2; }
