//! A ray tracer: the Rust half of a whole-program benchmark (tests/bench_programs/README.md).
//! `src/main.dz` and `main.cpp` are the same program in Dazzle and C++, and all must print
//! the same checksum.
//!
//! Written as a Rust reviewer would accept it: a `Copy` `Vec3` with operator traits, enums
//! for the shapes and materials, `Option` for a hit, `Vec`, and `f32`'s methods. Every float
//! expression is the one the other halves write, in the same order, so they compute the same
//! bits; Rust never fuses `a * b + c` unless asked with `mul_add`.
//!
//! Usage: idiomatic [width] [height] [grid]

use std::ops::{Add, Div, Mul, Sub};

#[derive(Clone, Copy, Default)]
struct Vec3 {
    x: f32,
    y: f32,
    z: f32,
}

const fn vec3(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3 { x, y, z }
}

impl Vec3 {
    fn dot(self, r: Vec3) -> f32 {
        self.x * r.x + self.y * r.y + self.z * r.z
    }

    fn length(self) -> f32 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }

    fn normalized(self) -> Vec3 {
        let len = self.length();
        if len == 0.0 {
            return Vec3::default();
        }
        vec3(self.x / len, self.y / len, self.z / len)
    }

    fn lerp(self, to: Vec3, t: f32) -> Vec3 {
        vec3(
            self.x + (to.x - self.x) * t,
            self.y + (to.y - self.y) * t,
            self.z + (to.z - self.z) * t,
        )
    }

    fn reflect(self, normal: Vec3) -> Vec3 {
        self - normal * (2.0 * self.dot(normal))
    }
}

impl Add for Vec3 {
    type Output = Vec3;
    fn add(self, b: Vec3) -> Vec3 {
        vec3(self.x + b.x, self.y + b.y, self.z + b.z)
    }
}

impl Sub for Vec3 {
    type Output = Vec3;
    fn sub(self, b: Vec3) -> Vec3 {
        vec3(self.x - b.x, self.y - b.y, self.z - b.z)
    }
}

impl Mul for Vec3 {
    type Output = Vec3;
    fn mul(self, b: Vec3) -> Vec3 {
        vec3(self.x * b.x, self.y * b.y, self.z * b.z)
    }
}

impl Mul<f32> for Vec3 {
    type Output = Vec3;
    fn mul(self, s: f32) -> Vec3 {
        vec3(self.x * s, self.y * s, self.z * s)
    }
}

impl Div<f32> for Vec3 {
    type Output = Vec3;
    fn div(self, s: f32) -> Vec3 {
        vec3(self.x / s, self.y / s, self.z / s)
    }
}

// The C++ half writes 6.28318530717959f, which is this `f32`.
const TAU: f32 = std::f32::consts::TAU;

/// SplitMix64, the same generator the other halves write out.
struct Rng {
    state: u64,
}

impl Rng {
    fn new(seed: u64) -> Self {
        Rng { state: seed }
    }

    fn next(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }

    /// In `[0, 1)`: the top 24 bits, which an `f32` holds exactly.
    fn next_f32(&mut self) -> f32 {
        (self.next() >> 40) as f32 / 16777216.0
    }

    fn unit_vec3(&mut self) -> Vec3 {
        let z = self.next_f32() * 2.0 - 1.0;
        let angle = self.next_f32() * TAU;
        let r = (1.0 - z * z).sqrt();
        vec3(r * angle.cos(), r * angle.sin(), z)
    }
}

const LIGHT_RADIUS: f32 = 0.7;
const MAX_DEPTH: i32 = 5;

struct Ray {
    origin: Vec3,
    dir: Vec3,
}

#[derive(Clone, Copy)]
enum Material {
    Matte { color: Vec3 },
    Mirror { tint: Vec3 },
    Checker { a: Vec3, b: Vec3 },
}

enum Shape {
    Sphere { center: Vec3, radius: f32, material: Material },
    Floor { y: f32, material: Material },
}

struct Hit {
    t: f32,
    point: Vec3,
    normal: Vec3,
    material: Material,
}

/// Where `ray` first meets `shape`, if it does before `t_max`.
fn intersect(shape: &Shape, ray: &Ray, t_max: f32) -> Option<Hit> {
    match *shape {
        Shape::Sphere { center, radius, material } => {
            let oc = ray.origin - center;
            let b = oc.dot(ray.dir);
            let c = oc.dot(oc) - radius * radius;
            let disc = b * b - c;
            if disc < 0.0 {
                return None;
            }
            let t = -b - disc.sqrt();
            if t < 0.001 || t > t_max {
                return None;
            }
            let p = ray.origin + ray.dir * t;
            Some(Hit { t, point: p, normal: (p - center) / radius, material })
        }
        Shape::Floor { y, material } => {
            if ray.dir.y > -0.0001 {
                return None;
            }
            let t = (y - ray.origin.y) / ray.dir.y;
            if t < 0.001 || t > t_max {
                return None;
            }
            let p = ray.origin + ray.dir * t;
            Some(Hit { t, point: p, normal: vec3(0.0, 1.0, 0.0), material })
        }
    }
}

struct Scene {
    shapes: Vec<Shape>,
    light: Vec3,
}

impl Scene {
    fn closest(&self, ray: &Ray, t_max: f32) -> Option<Hit> {
        let mut best = None;
        let mut limit = t_max;
        for shape in &self.shapes {
            if let Some(hit) = intersect(shape, ray, limit) {
                limit = hit.t;
                best = Some(hit);
            }
        }
        best
    }

    fn sky(&self, dir: Vec3) -> Vec3 {
        let t = 0.5 * (dir.y + 1.0);
        vec3(1.0, 0.95, 0.9).lerp(vec3(0.35, 0.55, 0.95), t)
    }

    /// Light arriving along `ray`.
    fn trace(&self, ray: &Ray, depth: i32, rng: &mut Rng) -> Vec3 {
        let Some(hit) = self.closest(ray, 1000.0) else {
            return self.sky(ray.dir);
        };

        let base = match hit.material {
            Material::Mirror { tint } => {
                if depth >= MAX_DEPTH {
                    return Vec3::default();
                }
                let bounce = Ray { origin: hit.point, dir: ray.dir.reflect(hit.normal) };
                return self.trace(&bounce, depth + 1, rng) * tint;
            }
            Material::Matte { color } => color,
            Material::Checker { a, b } => {
                let odd = (hit.point.x.floor() + hit.point.z.floor()) as i32 % 2 != 0;
                if odd {
                    a
                } else {
                    b
                }
            }
        };

        // Lambert shading and a Blinn-Phong highlight, with a shadow ray towards a point on
        // the light.
        let to_light = self.light + rng.unit_vec3() * LIGHT_RADIUS - hit.point;
        let l = to_light.normalized();
        let shadow = Ray { origin: hit.point, dir: l };
        let blocked = self.closest(&shadow, to_light.length()).is_some();
        let lit = if blocked { 0.0 } else { hit.normal.dot(l).max(0.0) };
        let shine = if blocked {
            0.0
        } else {
            hit.normal.dot((l - ray.dir).normalized()).max(0.0).powf(60.0) * 0.5
        };
        let fog = (-hit.t * 0.02).exp();
        let color = base * (0.12 + 0.88 * lit) + vec3(shine, shine, shine);
        color * fog + self.sky(ray.dir) * (1.0 - fog)
    }
}

fn build_scene() -> Scene {
    let shapes = vec![
        Shape::Floor {
            y: 0.0,
            material: Material::Checker { a: vec3(0.9, 0.9, 0.88), b: vec3(0.2, 0.22, 0.28) },
        },
        Shape::Sphere {
            center: vec3(0.0, 1.0, 4.0),
            radius: 1.0,
            material: Material::Mirror { tint: vec3(0.95, 0.85, 0.6) },
        },
        Shape::Sphere {
            center: vec3(-2.2, 0.7, 5.0),
            radius: 0.7,
            material: Material::Matte { color: vec3(0.9, 0.25, 0.2) },
        },
        Shape::Sphere {
            center: vec3(2.1, 0.6, 3.4),
            radius: 0.6,
            material: Material::Matte { color: vec3(0.2, 0.6, 0.95) },
        },
        Shape::Sphere {
            center: vec3(0.9, 0.35, 2.3),
            radius: 0.35,
            material: Material::Mirror { tint: vec3(0.9, 0.9, 0.9) },
        },
    ];
    Scene { shapes, light: vec3(-4.0, 7.0, -3.0) }
}

/// One colour channel, gamma-corrected, as a byte.
fn to_byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0 + 0.5) as u8
}

/// The image, three bytes a pixel. Each pixel takes `grid` x `grid` rays, one jittered within
/// each cell of a grid across it.
fn render(scene: &Scene, width: i32, height: i32, grid: i32, rng: &mut Rng) -> Vec<u8> {
    let mut pixels = vec![0u8; width as usize * height as usize * 3];
    let eye = vec3(0.0, 1.4, -1.5);
    let aspect = width as f32 / height as f32;
    for y in 0..height {
        for x in 0..width {
            let mut sum = Vec3::default();
            for sy in 0..grid {
                for sx in 0..grid {
                    let px = x as f32 + (sx as f32 + rng.next_f32()) / grid as f32;
                    let py = y as f32 + (sy as f32 + rng.next_f32()) / grid as f32;
                    let u = px / width as f32 * 2.0 - 1.0;
                    let v = 1.0 - py / height as f32 * 2.0;
                    let dir = vec3(u * aspect * 0.6, v * 0.6 - 0.18, 1.0).normalized();
                    sum = sum + scene.trace(&Ray { origin: eye, dir }, 0, rng);
                }
            }
            let c = sum / (grid * grid) as f32;
            let i = (y as usize * width as usize + x as usize) * 3;
            pixels[i] = to_byte(c.x);
            pixels[i + 1] = to_byte(c.y);
            pixels[i + 2] = to_byte(c.z);
        }
    }
    pixels
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut arg = |default: i32| args.next().and_then(|a| a.parse().ok()).unwrap_or(default);
    let width = arg(960);
    let height = arg(540);
    let grid = arg(4);

    let scene = build_scene();
    let mut rng = Rng::new(2024);
    let pixels = render(&scene, width, height, grid, &mut rng);

    // FNV-1a over every byte, and the mean brightness as a sanity line a reader can check.
    let mut checksum: u64 = 1469598103934665603;
    let mut total: u64 = 0;
    for &b in &pixels {
        checksum = (checksum ^ u64::from(b)).wrapping_mul(1099511628211);
        total += u64::from(b);
    }
    println!(
        "{}x{}, {} rays a pixel, mean byte {}",
        width,
        height,
        grid * grid,
        total / pixels.len() as u64
    );
    println!("checksum {checksum}");
}
