# Sparse-set ECS

A headless example of entities, component pools, and queries. It needs only the Dazzle standard library.

```sh
dz run examples/ecs
dz test examples/ecs
```

`World` keeps one sparse-set pool for each component type in a `TypeMap`. Each pool has dense
arrays for keys and component values, plus a sparse array that maps an entity index back to
its dense row. Removing a component moves the last row into the gap and repairs the sparse
index. Entity keys carry a generation so a recycled slot cannot bring an old key back to life.

One query serves any number of components, and its type arguments say what it reads and what
it writes:

```dz
fn move_entities(moving: Query<&mut Position, &Velocity>) {
    for _, &mut position, &velocity in moving {
        position.x += velocity.x
    }
}

parallel {
    move_entities(world.query<&mut Position, &Velocity>())
    regenerate(world.query<&mut Health, &Velocity>())
}
```

Both systems read `Velocity` and each writes a component of its own, so they run at the same
time; a system writing what another reads does not compile, and neither does spawning while
one runs. `query.dz` is the whole of it, with no `unsafe`: `&T` and `&mut T` implement its
`Access` trait, which turns each into a view of that component's pool. The query walks the
smallest pool and probes the others, and allocates nothing.

The collision system nests two queries and updates both entities in place. The cleanup system
collects dead entity keys first, then despawns them after the query has finished; a spawn or a
despawn inside a query loop does not compile.

The demo prints the surviving moving entities after one tick and checks that reusing an entity
slot leaves the old key invalid.
