//! Generated textures for the ground: grass and rock for the terrain, asphalt, paving for the
//! platforms and stones for the track bed. They only add structure: each is multiplied by a
//! colour and scaled so that its average leaves that colour as it is.

use bevy::asset::embedded_asset;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;

use crate::mesh_data::{MeshData, hash01};
use crate::textures::{Content, repeating_image};

/// Side of all textures here in pixels.
pub(crate) const SIZE: usize = 512;
/// Sides of the ground that one texture covers (m).
pub const ASPHALT_TILE: f32 = 4.0;
pub const PAVING_TILE: f32 = 4.8;
pub const BALLAST_TILE: f32 = 2.0;
/// Paving slabs per side of the texture.
const SLABS: usize = 8;
/// The middle of a slab of average colour, for parts of a platform that are not paved.
pub const PLAIN: Vec2 = Vec2::splat(0.5 / SLABS as f32);
/// Stones per side of the ballast texture.
const STONES: u32 = 32;

/// The material of the terrain: vertex colours with structure from [`ground_detail`]. The
/// alpha of a vertex says how much grass there is: 1 for grass, 0 for rock.
pub type GroundMaterial = ExtendedMaterial<StandardMaterial, GroundDetail>;

#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
pub struct GroundDetail {
    #[texture(100)]
    #[sampler(101)]
    detail: Handle<Image>,
}

impl MaterialExtension for GroundDetail {
    fn fragment_shader() -> ShaderRef {
        "embedded://jaerbanen/ground.wesl".into()
    }

    fn deferred_fragment_shader() -> ShaderRef {
        Self::fragment_shader()
    }
}

pub fn plugin(app: &mut App) {
    embedded_asset!(app, "ground.wesl");
    app.add_plugins(MaterialPlugin::<GroundMaterial>::default());
}

pub fn ground_material(images: &mut Assets<Image>) -> GroundMaterial {
    GroundMaterial {
        base: StandardMaterial {
            perceptual_roughness: 0.95,
            ..default()
        },
        extension: GroundDetail {
            detail: images.add(repeating_image(ground_detail(), SIZE, Content::Values)),
        },
    }
}

/// `colour` with one of the textures below on it.
fn textured(images: &mut Assets<Image>, colour: LinearRgba, pixels: Vec<Vec3>) -> StandardMaterial {
    let scale = 1.0 / mean(&pixels);
    StandardMaterial {
        base_color: Color::linear_rgb(
            colour.red * scale.x,
            colour.green * scale.y,
            colour.blue * scale.z,
        ),
        base_color_texture: Some(images.add(repeating_image(pixels, SIZE, Content::Colour))),
        ..default()
    }
}

pub fn asphalt_material(images: &mut Assets<Image>) -> StandardMaterial {
    StandardMaterial {
        perceptual_roughness: 0.9,
        ..textured(images, LinearRgba::WHITE, asphalt())
    }
}

pub fn paving_material(images: &mut Assets<Image>) -> StandardMaterial {
    StandardMaterial {
        perceptual_roughness: 0.85,
        ..textured(images, LinearRgba::WHITE, paving())
    }
}

pub fn ballast_material(images: &mut Assets<Image>) -> StandardMaterial {
    StandardMaterial {
        perceptual_roughness: 0.95,
        ..textured(images, LinearRgba::rgb(0.225, 0.213, 0.196), ballast())
    }
}

fn mean(pixels: &[Vec3]) -> Vec3 {
    pixels.iter().sum::<Vec3>() / pixels.len() as f32
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// Smooth noise from 0 to 1 with one random value per unit; `wrap` maps the grid to itself.
fn noise(p: Vec2, seed: u32, wrap: impl Fn(i32) -> u32) -> f32 {
    let cell = p.floor();
    let t = p - cell;
    let (x, y) = (cell.x as i32, cell.y as i32);
    let at = |dx: i32, dy: i32| hash01(wrap(x + dx), wrap(y + dy), seed);
    let (tx, ty) = (smooth(t.x), smooth(t.y));
    let low = at(0, 0).lerp(at(1, 0), tx);
    low.lerp(at(0, 1).lerp(at(1, 1), tx), ty)
}

/// Noise that repeats: `cells` random values per side of the texture, then twice as many at
/// half the strength, and so on.
pub(crate) fn tiling_noise(uv: Vec2, cells: u32, octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut total, mut strength) = (0.0, 0.0, 1.0);
    for k in 0..octaves {
        let n = cells << k;
        let wrap = |i: i32| i.rem_euclid(n as i32) as u32;
        sum += strength * noise(uv * n as f32, seed + k, wrap);
        total += strength;
        strength *= 0.5;
    }
    sum / total
}

/// The nearest of the points scattered one to a cell, with `cells` per side of the texture.
struct Nearest {
    /// From the point to here, in cells.
    offset: Vec2,
    /// How far the border with the next point is, in cells.
    border: f32,
    /// Random number of this point.
    id: f32,
}

fn nearest(uv: Vec2, cells: u32, seed: u32) -> Nearest {
    let p = uv * cells as f32;
    let cell = p.floor();
    let mut found = (f32::MAX, Vec2::ZERO, 0.0);
    let mut second = f32::MAX;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let c = cell + Vec2::new(dx as f32, dy as f32);
            let wrap = |v: f32| (v as i32).rem_euclid(cells as i32) as u32;
            let (x, y) = (wrap(c.x), wrap(c.y));
            let jitter = Vec2::new(hash01(x, y, seed), hash01(x, y, seed + 1));
            let offset = p - (c + 0.15 + 0.7 * jitter);
            let d = offset.length();
            if d < found.0 {
                second = found.0;
                found = (d, offset, hash01(x, y, seed + 2));
            } else {
                second = second.min(d);
            }
        }
    }
    Nearest {
        offset: found.1,
        border: (second - found.0) / 2.0,
        id: found.2,
    }
}

pub(crate) fn pixels(f: impl Fn(Vec2) -> Vec3) -> Vec<Vec3> {
    (0..SIZE * SIZE)
        .map(|i| f((Vec2::new((i % SIZE) as f32, (i / SIZE) as f32) + 0.5) / SIZE as f32))
        .map(|p| p.clamp(Vec3::ZERO, Vec3::ONE))
        .collect()
}

/// Moves each channel so that it averages 0.5.
pub(crate) fn centred(mut pixels: Vec<Vec3>) -> Vec<Vec3> {
    let shift = 0.5 - mean(&pixels);
    for p in &mut pixels {
        *p = (*p + shift).clamp(Vec3::ZERO, Vec3::ONE);
    }
    pixels
}

/// Structure of the terrain: grass in red, rock in green and broad patches in blue.
fn ground_detail() -> Vec<Vec3> {
    let mut detail = pixels(|uv| {
        let grass = 0.25 + 0.5 * tiling_noise(uv, 9, 4, 20);
        // Slabs of rock of different brightness with dark cracks, uneven by the noise.
        let bend = Vec2::new(tiling_noise(uv, 6, 3, 30), tiling_noise(uv, 6, 3, 35)) - 0.5;
        let slab = nearest(uv + bend * 0.16, 5, 40);
        let crack = 1.0 - (slab.border / 0.07).min(1.0);
        let rock = 0.3 * slab.id + 0.5 * tiling_noise(uv, 8, 5, 45) - 0.35 * crack;
        let broad = (tiling_noise(uv, 4, 4, 50) - 0.5) * 1.6;
        Vec3::new(grass, rock + 0.2, broad + 0.5)
    });
    // Short blades of grass in all directions, some light and some dark.
    for i in 0..5200 {
        let random = |k: u32| hash01(i, k, 60);
        let start = Vec2::new(random(0), random(1)) * SIZE as f32;
        let along = Vec2::from_angle(random(2) * std::f32::consts::TAU);
        let (length, shade) = (8.0 + 10.0 * random(3), (random(4) - 0.5) * 0.5);
        for step in 0..length as i32 {
            let p = start + along * step as f32;
            let wrap = |v: f32| (v.floor() as i32).rem_euclid(SIZE as i32) as usize;
            let fade = 1.0 - step as f32 / length;
            for side in [Vec2::ZERO, along.perp()] {
                let at = p + side;
                detail[wrap(at.y) * SIZE + wrap(at.x)].x += shade * fade;
            }
        }
    }
    centred(detail)
}

/// Fine light and dark grains with slightly worn patches.
fn asphalt() -> Vec<Vec3> {
    pixels(|uv| {
        let grain = tiling_noise(uv, 128, 2, 70) - 0.5;
        let worn = tiling_noise(uv, 5, 3, 75) - 0.5;
        Vec3::splat(0.68 + 0.50 * grain + 0.34 * worn)
    })
}

/// Square slabs with dark joints, each of a slightly different shade.
fn paving() -> Vec<Vec3> {
    pixels(|uv| {
        let p = uv * SLABS as f32;
        let slab = p.floor();
        let edge = (p - slab).min(1.0 - (p - slab)).min_element();
        let joint = 1.0 - ((edge - 0.012) / 0.016).clamp(0.0, 1.0);
        let id = match slab {
            Vec2::ZERO => 0.5,
            _ => hash01(slab.x as u32, slab.y as u32, 80),
        };
        let grain = tiling_noise(uv, 64, 3, 85) - 0.5;
        Vec3::splat((0.80 + 0.12 * (id - 0.5) + 0.10 * grain) * (1.0 - 0.42 * joint))
    })
}

/// Crushed stone: each piece has its own shade and tilt, with dark gaps between them.
fn ballast() -> Vec<Vec3> {
    pixels(|uv| {
        let stone = nearest(uv, STONES, 90);
        let tilt = Vec2::from_angle(stone.id * 97.0);
        let light = 0.62 + 0.44 * (stone.id - 0.5) + 0.42 * stone.offset.dot(tilt);
        let gap = 1.0 - smooth((stone.border / 0.11).min(1.0));
        let grain = tiling_noise(uv, 128, 1, 95) - 0.5;
        let v = (light + 0.08 * grain) * (1.0 - 0.6 * gap);
        // Some pieces are browner than others.
        let brown = (stone.id * 13.0).fract() * 0.14;
        Vec3::new(v, v * (1.0 - 0.5 * brown), v * (1.0 - brown))
    })
}

/// Varies the colours of the vertices from `first` on by up to `amount`, in patches some 10 m
/// wide that never repeat. This hides that the texture on them does.
pub fn vary_colours(m: &mut MeshData, first: usize, amount: f32) {
    for (c, p) in m.colors.iter_mut().zip(&m.positions).skip(first) {
        let at = Vec2::new(p[0], p[2]);
        let n =
            0.6 * noise(at / 13.0, 100, |i| i as u32) + 0.4 * noise(at / 5.0, 101, |i| i as u32);
        let tone = 1.0 + amount * (2.0 * n - 1.0);
        for v in &mut c[..3] {
            *v *= tone;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> [(&'static str, Vec<Vec3>); 4] {
        [
            ("ground", ground_detail()),
            ("asphalt", asphalt()),
            ("paving", paving()),
            ("ballast", ballast()),
        ]
    }

    #[test]
    fn textures_continue_across_their_edges() {
        for (name, p) in all() {
            // Mean difference between two neighbouring columns, and rows.
            let step = |a: usize, b: usize| {
                let columns = |y: usize| (p[y * SIZE + a] - p[y * SIZE + b]).abs();
                let rows = |x: usize| (p[a * SIZE + x] - p[b * SIZE + x]).abs();
                let sum = |f: &dyn Fn(usize) -> Vec3| (0..SIZE).map(f).sum::<Vec3>() / SIZE as f32;
                sum(&columns).max(sum(&rows))
            };
            // The seam is like the borders of cells inside, which are at powers of two here.
            let inside = (1..SLABS)
                .map(|k| k * SIZE / SLABS)
                .map(|k| step(k - 1, k))
                .fold(Vec3::ZERO, Vec3::max);
            let seam = step(SIZE - 1, 0);
            assert!(
                (seam - inside * 1.25).max_element() < 0.004,
                "{name}: {seam} {inside}"
            );
        }
    }

    #[test]
    fn textures_have_every_smaller_version_of_the_same_brightness() {
        for (name, p) in all() {
            assert!(
                p.iter()
                    .all(|p| p.min_element() >= 0.0 && p.max_element() <= 1.0),
                "{name}"
            );
            let average = mean(&p);
            let image = repeating_image(p, SIZE, Content::Values);
            assert_eq!(image.texture_descriptor.mip_level_count, 10);
            let data = image.data.unwrap();
            assert_eq!(data.len(), (0..10).map(|k| 4 << (2 * k)).sum::<usize>());
            let last = &data[data.len() - 4..];
            let last = Vec3::new(last[0] as f32, last[1] as f32, last[2] as f32) / 255.0;
            assert!(last.distance(average) < 0.01, "{name}: {last} {average}");
        }
    }

    #[test]
    fn textures_keep_the_colour_they_are_put_on() {
        assert!(mean(&ground_detail()).distance(Vec3::splat(0.5)) < 0.005);
        let mut images = Assets::<Image>::default();
        let pixels = ballast();
        let average = mean(&pixels);
        let colour = LinearRgba::rgb(0.2, 0.3, 0.4);
        let base = textured(&mut images, colour, pixels).base_color.to_linear();
        assert!((base.to_vec3() * average).distance(colour.to_vec3()) < 1e-4);
        // Unpaved parts of a platform keep theirs too.
        let pixels = paving();
        let at = (PLAIN * SIZE as f32).as_uvec2();
        let plain = pixels[at.y as usize * SIZE + at.x as usize] / mean(&pixels);
        assert!(plain.distance(Vec3::ONE) < 0.12, "{plain}");
    }

    #[test]
    fn varied_colours_stay_close_to_the_original() {
        let mut m = MeshData::default();
        for i in 0..2000 {
            m.push_vertex(
                Vec3::new(i as f32 * 3.1 - 3000.0, 0.0, 7.0),
                Vec3::Y,
                Vec2::ZERO,
            );
        }
        m.fill_color([0.5, 0.5, 0.5, 1.0]);
        vary_colours(&mut m, 1, 0.2);
        assert_eq!(m.colors[0][0], 0.5);
        assert!(
            m.colors
                .iter()
                .all(|c| (0.4..=0.6).contains(&c[0]) && c[3] == 1.0)
        );
        let mean = m.colors.iter().map(|c| c[0]).sum::<f32>() / 2000.0;
        assert!((mean - 0.5).abs() < 0.01, "{mean}");
    }
}
