//! `ecs_frames` in Rust (T-0524): the systems stored in the world, `physics` running three on
//! scoped threads, each given only the storages it writes, and a snapshot built fresh each
//! frame and stored in the world, replacing the last. Integer arithmetic only, as the Dazzle
//! half; a query borrows the world, so `combat` takes the crowd out while it walks.

use ecs_frames_bench::ecs::{Entity, Storage, World};

const ARENA: i32 = 1048576;
const CELL_SHIFT: i32 = 14;
const CELLS: i32 = 64;
const LIFESPAN: i32 = 600;

struct Position {
    x: i32,
    y: i32,
}
struct Velocity {
    x: i32,
    y: i32,
}
struct Team {
    side: u32,
}
struct Health {
    hp: i32,
}
struct Age {
    frames: i32,
}

/// SplitMix64, as every benchmark here generates its input.
#[derive(Clone, Copy)]
struct Rng {
    state: u64,
}

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }
}

struct Seen {
    entity: Entity,
    x: i32,
    y: i32,
    side: u32,
}
#[derive(Default)]
struct Snapshot {
    seen: Vec<Seen>,
}
#[derive(Default)]
struct Crowd {
    counts: Vec<i32>,
}
struct Score {
    hash: u64,
}
struct Replaced {
    count: u64,
}

fn spawn_unit(world: &mut World, rng: &mut Rng, side: u32) {
    let e = world.spawn();
    let x = rng.below(ARENA as u64) as i32;
    let y = rng.below(ARENA as u64) as i32;
    world.insert(e, Position { x, y });
    let vx = rng.below(4096) as i32 - 2048;
    let vy = rng.below(4096) as i32 - 2048;
    world.insert(e, Velocity { x: vx, y: vy });
    world.insert(e, Team { side });
    world.insert(e, Health { hp: 50 + rng.below(50) as i32 });
    world.insert(e, Age { frames: rng.below(LIFESPAN as u64) as i32 });
}

fn bounce(p: &mut i32, v: &mut i32) {
    if *p < 0 {
        *p = -*p;
        *v = -*v;
    }
    if *p >= ARENA {
        *p = 2 * (ARENA - 1) - *p;
        *v = -*v;
    }
}

fn movement(positions: &mut Storage<Position>, velocities: &mut Storage<Velocity>) {
    for row in 0..positions.len() {
        let e = positions.entities[row];
        let Some(rv) = velocities.row_of(e) else { continue };
        let p = &mut positions.values[row];
        let v = &mut velocities.values[rv];
        p.x += v.x;
        p.y += v.y;
        bounce(&mut p.x, &mut v.x);
        bounce(&mut p.y, &mut v.y);
    }
}

fn aging(ages: &mut Storage<Age>) {
    for a in &mut ages.values {
        a.frames += 1;
    }
}

fn healing(healths: &mut Storage<Health>) {
    for h in &mut healths.values {
        if h.hp < 100 {
            h.hp += 1;
        }
    }
}

/// The three run at once: each writes a component of its own.
fn physics(w: &mut World) {
    let (positions, velocities, ages, healths) = w.storages4_mut::<Position, Velocity, Age, Health>();
    std::thread::scope(|s| {
        s.spawn(|| movement(positions, velocities));
        s.spawn(|| aging(ages));
        s.spawn(|| healing(healths));
    });
}

fn cell_of(x: i32, y: i32) -> usize {
    ((y >> CELL_SHIFT) * CELLS + (x >> CELL_SHIFT)) as usize
}

fn snapshot(w: &mut World) {
    let mut seen = Vec::new();
    let mut counts = vec![0i32; (CELLS * CELLS * 2) as usize];
    for (e, p, t) in w.query2::<Position, Team>() {
        seen.push(Seen { entity: e, x: p.x, y: p.y, side: t.side });
        counts[cell_of(p.x, p.y) * 2 + t.side as usize] += 1;
    }
    w.set_resource(Snapshot { seen });
    w.set_resource(Crowd { counts });
}

fn combat(w: &mut World) {
    let crowd = std::mem::take(w.resource_mut::<Crowd>());
    let (healths, positions, teams, _) = w.storages4_mut::<Health, Position, Team, Age>();
    for row in 0..healths.len() {
        let e = healths.entities[row];
        let (Some(p), Some(t)) = (positions.get(e), teams.get(e)) else { continue };
        let enemies = crowd.counts[cell_of(p.x, p.y) * 2 + 1 - t.side as usize];
        healths.values[row].hp -= enemies.min(3);
    }
    *w.resource_mut::<Crowd>() = crowd;
}

fn present(w: &mut World) {
    let mut hash = w.resource::<Score>().hash;
    for s in &w.resource::<Snapshot>().seen {
        for v in [s.entity.index as u64, s.x as u64, s.y as u64, s.side as u64] {
            hash = (hash ^ v).wrapping_mul(1099511628211);
        }
    }
    w.resource_mut::<Score>().hash = hash;
}

fn expire(w: &mut World) {
    let mut gone = Vec::new();
    let mut sides = Vec::new();
    let teams = w.storage::<Team>();
    for (e, h, a) in w.query2::<Health, Age>() {
        if h.hp <= 0 || a.frames >= LIFESPAN {
            let Some(t) = teams.get(e) else { continue };
            gone.push(e);
            sides.push(t.side);
        }
    }
    let mut rng = *w.resource::<Rng>();
    for (&e, &side) in gone.iter().zip(&sides) {
        w.despawn(e);
        spawn_unit(w, &mut rng, side);
    }
    w.set_resource(rng);
    w.resource_mut::<Replaced>().count += gone.len() as u64;
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let units: i64 = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(60000);
    let frames: i64 = args.get(2).and_then(|a| a.parse().ok()).unwrap_or(200);

    let mut world = World::new();
    let mut rng = Rng { state: 42 };
    for i in 0..units {
        spawn_unit(&mut world, &mut rng, (i % 2) as u32);
    }
    world.set_resource(rng);
    world.set_resource(Score { hash: 1469598103934665603 });
    world.set_resource(Replaced { count: 0 });
    world.set_resource(Snapshot::default());
    world.set_resource(Crowd::default());
    world.add_system(physics);
    world.add_system(snapshot);
    world.add_system(combat);
    world.add_system(present);
    world.add_system(expire);
    for _ in 0..frames {
        world.step();
    }

    // Every live unit, in slot order, so all halves fold the same values in the same order.
    let mut checksum = world.resource::<Score>().hash;
    let mut alive: u64 = 0;
    for i in 0..world.slots() {
        let Some(e) = world.entity_in(i) else { continue };
        let Some(p) = world.storage::<Position>().get(e) else { continue };
        let h = world.storage::<Health>().get(e).unwrap();
        let a = world.storage::<Age>().get(e).unwrap();
        let values = [
            e.index as u64,
            e.generation as u64,
            h.hp as u64,
            a.frames as u64,
            p.x as u64,
            p.y as u64,
        ];
        for v in values {
            checksum = (checksum ^ v).wrapping_mul(1099511628211);
        }
        alive += 1;
    }
    let replaced = world.resource::<Replaced>().count;
    println!("{units} units, {frames} frames: {alive} alive, {replaced} replaced");
    println!("checksum {checksum}");
}
