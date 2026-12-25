#pragma once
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
