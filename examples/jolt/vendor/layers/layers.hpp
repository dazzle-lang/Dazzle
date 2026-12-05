// What Jolt needs that is C++'s to write: the program calls everything else.
//
// - Jolt is told about layers and contacts through classes with virtual functions, which a
//   program derives from. A Dazzle struct does not inherit a C++ class (D-0148), so the
//   classes are here: three layer filters, with one layer for what does not move and one
//   for what does, and a contact listener that calls a Dazzle function.
// - `JPH::Factory::sInstance` is a class's static variable, which the import does not reach.
#pragma once

#include <Jolt/Jolt.h>
#include <Jolt/Physics/Collision/BroadPhase/BroadPhaseLayer.h>
#include <Jolt/Physics/Collision/ContactListener.h>
#include <Jolt/Physics/Collision/ObjectLayer.h>

namespace layers {

// The two object layers: what does not move collides only with what does.
constexpr JPH::ObjectLayer NON_MOVING = 0;
constexpr JPH::ObjectLayer MOVING = 1;

// The three filters Jolt's `PhysicsSystem::Init` takes, alive for the whole program.
const JPH::BroadPhaseLayerInterface* broad_phases();
const JPH::ObjectVsBroadPhaseLayerFilter* object_vs_broad_phase();
const JPH::ObjectLayerPairFilter* object_pairs();

// Jolt's contact listener, forwarding the start of each contact to a Dazzle function, with
// the state that function was given. Begun from what `dz` offers when a Dazzle struct names
// `JPH::ContactListener` as its base, with only the function the program wants kept.
class Contacts final : public JPH::ContactListener {
public:
    Contacts() {}

    void* state = nullptr;
    void (*added)(void* state) = nullptr;

    void OnContactAdded(const JPH::Body&, const JPH::Body&, const JPH::ContactManifold&,
                        JPH::ContactSettings&) override {
        if (added != nullptr) {
            added(state);
        }
    }
};

// `JPH::Factory::sInstance`, made before `JPH::RegisterTypes()` and freed after the last
// physics system is gone.
void make_factory();
void free_factory();

}  // namespace layers
