#include "layers.hpp"

#include <Jolt/Core/Factory.h>

namespace layers {
namespace {

// The broad phase has a layer per object layer here, which is the simplest mapping.
const JPH::BroadPhaseLayer BP_NON_MOVING(0);
const JPH::BroadPhaseLayer BP_MOVING(1);

class BroadPhases final : public JPH::BroadPhaseLayerInterface {
public:
    JPH::uint GetNumBroadPhaseLayers() const override { return 2; }
    JPH::BroadPhaseLayer GetBroadPhaseLayer(JPH::ObjectLayer layer) const override {
        return layer == NON_MOVING ? BP_NON_MOVING : BP_MOVING;
    }
};

class ObjectVsBroadPhase final : public JPH::ObjectVsBroadPhaseLayerFilter {
public:
    bool ShouldCollide(JPH::ObjectLayer layer, JPH::BroadPhaseLayer broad) const override {
        return layer == MOVING || broad == BP_MOVING;
    }
};

class ObjectPairs final : public JPH::ObjectLayerPairFilter {
public:
    bool ShouldCollide(JPH::ObjectLayer a, JPH::ObjectLayer b) const override {
        return a == MOVING || b == MOVING;
    }
};

const BroadPhases broad;
const ObjectVsBroadPhase vs_broad;
const ObjectPairs pairs;

}  // namespace

const JPH::BroadPhaseLayerInterface* broad_phases() { return &broad; }
const JPH::ObjectVsBroadPhaseLayerFilter* object_vs_broad_phase() { return &vs_broad; }
const JPH::ObjectLayerPairFilter* object_pairs() { return &pairs; }

void make_factory() { JPH::Factory::sInstance = new JPH::Factory(); }

void free_factory() {
    delete JPH::Factory::sInstance;
    JPH::Factory::sInstance = nullptr;
}

}  // namespace layers
