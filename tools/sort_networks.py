#!/usr/bin/env python3
"""The sorting networks `List::sort` uses for its short runs (`LIST_NETWORK` in
`crates/dz_project/src/std/collections/list.dz`, T-0487), for every run length 2..16:
Batcher's odd-even merge sort for the next power of two, with every comparator that reaches
past the run dropped (the missing inputs are +inf, so such a comparator never swaps). Each
is checked by the 0-1 principle: a network sorts every input if it sorts every input of 0s
and 1s. Prints the table and where each length starts, for `list.dz`.

    python3 tools/sort_networks.py [longest]
"""
import sys


def batcher(n):
    """Batcher's odd-even merge sort for n a power of two: (i, j) pairs, i < j."""
    out = []
    p = 1
    while p < n:
        k = p
        while k >= 1:
            for j in range(k % p, n - k, 2 * k):
                for i in range(min(k, n - j - k)):
                    if (i + j) // (p * 2) == (i + j + k) // (p * 2):
                        out.append((i + j, i + j + k))
            k //= 2
        p *= 2
    return out


def sorts(net, n):
    for bits in range(1 << n):
        v = [(bits >> i) & 1 for i in range(n)]
        for i, j in net:
            if v[j] < v[i]:
                v[i], v[j] = v[j], v[i]
        if any(v[i] > v[i + 1] for i in range(n - 1)):
            return False
    return True


def network(n):
    p = 1
    while p < n:
        p *= 2
    return [(i, j) for i, j in batcher(p) if j < n]


# The longest run `LIST_INSERTION_RUN` lets the networks sort.
MAX = int(sys.argv[1]) if len(sys.argv) > 1 else 16
flat, starts = [], []
for n in range(0, MAX + 1):
    starts.append(len(flat) // 2)
    if n < 2:
        continue
    net = network(n)
    assert sorts(net, n), n
    for i, j in net:
        flat += [i, j]
    print(f"n={n}: {len(net)} comparators", file=sys.stderr)
starts.append(len(flat) // 2)
print("pairs", len(flat) // 2)
print("FLAT", ", ".join(map(str, flat)))
print("STARTS", ", ".join(map(str, starts)))
