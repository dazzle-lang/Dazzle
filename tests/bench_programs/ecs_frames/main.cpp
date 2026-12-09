// The C++ half of `ecs_frames` (T-0524), on `ecs`'s library: the systems stored in the world,
// `physics` running three on threads of their own, and a snapshot built fresh each frame and
// stored in the world, replacing the last. Integer arithmetic only, as the Dazzle half.

#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <thread>
#include <utility>
#include <vector>

#include "../ecs/ecs.hpp"

using ecs::Entity;
using ecs::Storage;
using ecs::World;

static const int32_t ARENA = 1048576;
static const int32_t CELL_SHIFT = 14;
static const int32_t CELLS = 64;
static const int32_t LIFESPAN = 600;

struct Position {
    int32_t x, y;
};
struct Velocity {
    int32_t x, y;
};
struct Team {
    uint32_t side;
};
struct Health {
    int32_t hp;
};
struct Age {
    int32_t frames;
};

// SplitMix64, as every benchmark here generates its input.
struct Rng {
    uint64_t state;
    uint64_t next() {
        state += 0x9E3779B97F4A7C15ull;
        uint64_t z = state;
        z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9ull;
        z = (z ^ (z >> 27)) * 0x94D049BB133111EBull;
        return z ^ (z >> 31);
    }
    uint64_t below(uint64_t n) { return next() % n; }
};

struct Seen {
    Entity entity;
    int32_t x, y;
    uint32_t side;
};
struct Snapshot {
    std::vector<Seen> seen;
};
struct Crowd {
    std::vector<int32_t> counts;
};
struct Score {
    uint64_t hash = 1469598103934665603ull;
};
struct Replaced {
    uint64_t count = 0;
};

static void spawn_unit(World& world, Rng& rng, uint32_t side) {
    Entity e = world.spawn();
    int32_t x = static_cast<int32_t>(rng.below(ARENA));
    int32_t y = static_cast<int32_t>(rng.below(ARENA));
    world.insert(e, Position{x, y});
    int32_t vx = static_cast<int32_t>(rng.below(4096)) - 2048;
    int32_t vy = static_cast<int32_t>(rng.below(4096)) - 2048;
    world.insert(e, Velocity{vx, vy});
    world.insert(e, Team{side});
    world.insert(e, Health{50 + static_cast<int32_t>(rng.below(50))});
    world.insert(e, Age{static_cast<int32_t>(rng.below(LIFESPAN))});
}

static void bounce(int32_t& p, int32_t& v) {
    if (p < 0) {
        p = -p;
        v = -v;
    }
    if (p >= ARENA) {
        p = 2 * (ARENA - 1) - p;
        v = -v;
    }
}

static void movement(Storage<Position>& positions, Storage<Velocity>& velocities) {
    for (auto [e, p, v] : ecs::Query2<Position, Velocity>(positions, velocities)) {
        p.x += v.x;
        p.y += v.y;
        bounce(p.x, v.x);
        bounce(p.y, v.y);
    }
}

static void aging(Storage<Age>& ages) {
    for (Age& a : ages.values) a.frames += 1;
}

static void healing(Storage<Health>& healths) {
    for (Health& h : healths.values) {
        if (h.hp < 100) h.hp += 1;
    }
}

// The three run at once: each writes a component of its own.
static void physics(World& w) {
    Storage<Position>& positions = w.storage<Position>();
    Storage<Velocity>& velocities = w.storage<Velocity>();
    Storage<Age>& ages = w.storage<Age>();
    Storage<Health>& healths = w.storage<Health>();
    std::thread a([&] { movement(positions, velocities); });
    std::thread b([&] { aging(ages); });
    std::thread c([&] { healing(healths); });
    a.join();
    b.join();
    c.join();
}

static size_t cell_of(int32_t x, int32_t y) {
    return static_cast<size_t>((y >> CELL_SHIFT) * CELLS + (x >> CELL_SHIFT));
}

static void snapshot(World& w) {
    std::vector<Seen> seen;
    std::vector<int32_t> counts(CELLS * CELLS * 2);
    for (auto [e, p, t] : w.query2<Position, Team>()) {
        seen.push_back(Seen{e, p.x, p.y, t.side});
        counts[cell_of(p.x, p.y) * 2 + t.side] += 1;
    }
    w.set_resource(Snapshot{std::move(seen)});
    w.set_resource(Crowd{std::move(counts)});
}

static void combat(World& w) {
    Crowd& crowd = w.resource<Crowd>();
    Storage<Team>& teams = w.storage<Team>();
    for (auto [e, h, p] : w.query2<Health, Position>()) {
        const Team* t = teams.get(e);
        if (!t) continue;
        int32_t enemies = crowd.counts[cell_of(p.x, p.y) * 2 + 1 - t->side];
        h.hp -= enemies < 3 ? enemies : 3;
    }
}

static void present(World& w) {
    uint64_t hash = w.resource<Score>().hash;
    for (const Seen& s : w.resource<Snapshot>().seen) {
        uint64_t values[] = {s.entity.index, static_cast<uint64_t>(static_cast<int64_t>(s.x)),
                             static_cast<uint64_t>(static_cast<int64_t>(s.y)), s.side};
        for (uint64_t v : values) hash = (hash ^ v) * 1099511628211ull;
    }
    w.resource<Score>().hash = hash;
}

static void expire(World& w) {
    std::vector<Entity> gone;
    std::vector<uint32_t> sides;
    Storage<Team>& teams = w.storage<Team>();
    for (auto [e, h, a] : w.query2<Health, Age>()) {
        if (h.hp <= 0 || a.frames >= LIFESPAN) {
            const Team* t = teams.get(e);
            if (!t) continue;
            gone.push_back(e);
            sides.push_back(t->side);
        }
    }
    Rng rng = w.resource<Rng>();
    for (size_t i = 0; i < gone.size(); ++i) {
        w.despawn(gone[i]);
        spawn_unit(w, rng, sides[i]);
    }
    w.set_resource(rng);
    w.resource<Replaced>().count += gone.size();
}

int main(int argc, char** argv) {
    long long units = argc > 1 ? std::atoll(argv[1]) : 60000;
    long long frames = argc > 2 ? std::atoll(argv[2]) : 200;

    World world;
    Rng rng{42};
    for (long long i = 0; i < units; ++i) spawn_unit(world, rng, static_cast<uint32_t>(i % 2));
    world.set_resource(rng);
    world.set_resource(Score{});
    world.set_resource(Replaced{});
    world.set_resource(Snapshot{});
    world.set_resource(Crowd{});
    world.add_system(physics);
    world.add_system(snapshot);
    world.add_system(combat);
    world.add_system(present);
    world.add_system(expire);
    for (long long f = 0; f < frames; ++f) world.step();

    // Every live unit, in slot order, so all halves fold the same values in the same order.
    uint64_t checksum = world.resource<Score>().hash;
    uint64_t alive = 0;
    for (size_t i = 0; i < world.slots(); ++i) {
        auto e = world.entity_in(i);
        if (!e) continue;
        const Position* p = world.storage<Position>().get(*e);
        if (!p) continue;
        const Health* h = world.storage<Health>().get(*e);
        const Age* a = world.storage<Age>().get(*e);
        uint64_t values[] = {e->index,
                             e->generation,
                             static_cast<uint64_t>(static_cast<int64_t>(h->hp)),
                             static_cast<uint64_t>(static_cast<int64_t>(a->frames)),
                             static_cast<uint64_t>(static_cast<int64_t>(p->x)),
                             static_cast<uint64_t>(static_cast<int64_t>(p->y))};
        for (uint64_t v : values) checksum = (checksum ^ v) * 1099511628211ull;
        alive += 1;
    }
    std::printf("%lld units, %lld frames: %llu alive, %llu replaced\n", units, frames,
                static_cast<unsigned long long>(alive),
                static_cast<unsigned long long>(world.resource<Replaced>().count));
    std::printf("checksum %llu\n", static_cast<unsigned long long>(checksum));
    return 0;
}
