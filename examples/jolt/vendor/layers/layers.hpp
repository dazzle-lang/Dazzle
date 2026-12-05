// What Jolt needs that Dazzle cannot write yet, in C++: the program calls everything else.
//
// - Jolt sorts bodies into layers through three abstract classes a program implements. A
//   Dazzle struct cannot implement a C++ abstract class yet (T-0009), so these are C++'s,
//   with two layers, one for what does not move and one for what does.
// - `JPH::Factory::sInstance` is a class's static variable, which the import does not reach.
#pragma once

#include <Jolt/Jolt.h>
#include <Jolt/Physics/Collision/BroadPhase/BroadPhaseLayer.h>
#include <Jolt/Physics/Collision/ObjectLayer.h>

namespace layers {

// The two object layers: what does not move collides only with what does.
constexpr JPH::ObjectLayer NON_MOVING = 0;
constexpr JPH::ObjectLayer MOVING = 1;

// The three filters Jolt's `PhysicsSystem::Init` takes, alive for the whole program.
const JPH::BroadPhaseLayerInterface* broad_phases();
const JPH::ObjectVsBroadPhaseLayerFilter* object_vs_broad_phase();
const JPH::ObjectLayerPairFilter* object_pairs();

// `JPH::Factory::sInstance`, made before `JPH::RegisterTypes()` and freed after the last
// physics system is gone.
void make_factory();
void free_factory();

}  // namespace layers
