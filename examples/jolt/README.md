# Jolt physics

A ball dropped on a floor, simulated by [Jolt Physics](https://github.com/jrouwe/JoltPhysics),
a C++ library, compiled from its own source by `dz` and called from Dazzle as it is written.
It needs no window: it prints where the ball is as it falls, bounces and comes to rest.

```bash
dz run examples/jolt
```

```text
step 10: y 1.02, falling at -6.59
step 20: y 0.47, falling at 0.00
...
at rest after 48 steps, y 0.48
1 contact began
```

## What it shows

- **A C++ library built by its own CMake project.** Jolt is fetched with git at the release
  the manifest names, built by its CMake and installed for the program. Every option that
  adds a public define is off, and the defines Jolt's CMake package gives its users,
  `JPH_DEBUG` in a debug build, are given to everything that includes its headers. The build
  needs CMake and, on Windows, Ninja.
- **Classes, constructors and methods, as in C++.** `JPH::PhysicsSystem()` makes the system,
  `system.Init(…)` sets it up, and `JPH::Vec3` and `JPH::Quat` are values:

  ```dz
  let ball = system.GetBodyInterface().CreateAndAddBody(&ball_at, JPH::EActivation::Activate)
  system.GetBodyInterface().SetLinearVelocity(&ball, JPH::Vec3(0.0, -5.0, 0.0))
  let at = system.GetBodyInterface().GetCenterOfMassPosition(&ball)
  println!("y {:.2}", at.GetY())
  ```

- **Inheritance.** `&ball_shape`, a `SphereShapeSettings`, is passed where Jolt wants a
  `ShapeSettings`, and `SetEmbedded()` comes from its base `RefTarget<ShapeSettings>`.
- **A listener that calls Dazzle.** Jolt reports contacts to a `JPH::ContactListener`, a
  class a program derives from. A Dazzle struct does not inherit a C++ class, so
  `layers::Contacts` does, in C++, and calls the function and state the program gives it:
  `contacts.added = touched`. Jolt calls it while it steps, on the program's thread, since
  the job system here has no threads of its own.
- **What `keeps` says.** The recipe names the three calls that keep what they are given:
  `PhysicsSystem::Init` keeps the layer filters, `SetContactListener` the listener, and
  `BodyCreationSettings`'s constructor the shape. Those are written in `unsafe`, where the
  program answers for what they keep outliving them; everything else Jolt is handed only
  during a call.

## The C++ beside it

`vendor/layers` is the little C++ the program needs beside Jolt: Jolt's three layer filters
and the contact listener, which derive from Jolt's classes, and the factory Jolt keeps in a
class's static variable. `dz` writes a listener to start from when a Dazzle struct names a
C++ class as its base: the error's help is a class that forwards each virtual function to a
function pointer. Its header is imported like Jolt's, and the program calls it as
`layers::broad_phases()`.

## Use it as a template

Copy the folder; the manifest names Jolt's repository and release, and `dz` fetches it on the
first build, at the commit `dazzle.lock` pins.
