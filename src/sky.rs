//! Sun, sky with clouds, haze and the light that the sky casts on everything.
//!
//! The sky is painted once at the start into cube maps: a sharp one that is seen, and small
//! blurred ones that light the scene and are reflected by metal, paint and water. None of it
//! costs anything to update per frame.
//!
//! Bevy sends meshes and their haze through the tone mapping, but not the sky behind them. So
//! the sky is tone mapped here, by the same curve, and far hills fade into it without an edge.

use std::f32::consts::PI;

use bevy::asset::RenderAssetUsages;
use bevy::camera::Exposure;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::image::{ImageSampler, ImageSamplerDescriptor};
use bevy::light::{EnvironmentMapLight, Skybox};
use bevy::prelude::*;
use bevy::render::render_resource::{
    Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
};

use crate::mesh_data::hash01;

/// Towards the sun: low in the west, in the afternoon.
const TO_SUN: Vec3 = Vec3::new(-60.0, 35.0, 25.0);
const SUN_COLOUR: Color = Color::srgb(1.0, 0.91, 0.76);
const SUN_ILLUMINANCE: f32 = 10_500.0;
/// Strength of the light from the sky, 1 being what the painted sky would give.
const SKY_LIGHT: f32 = 1.0;

// Colours of the sky as linear light, in units where 1 is a white wall in full light.
const HAZE: Vec3 = Vec3::new(0.78, 0.92, 1.08);
const ZENITH: Vec3 = Vec3::new(0.12, 0.33, 0.80);
/// Extra light in the haze towards the sun, and how narrow it is.
const GLOW: Vec3 = Vec3::new(0.55, 0.40, 0.20);
const GLOW_EXPONENT: f32 = 6.0;
const CLOUD_LIT: Vec3 = Vec3::new(1.75, 1.68, 1.55);
const CLOUD_SHADE: Vec3 = Vec3::new(0.70, 0.78, 0.90);
/// What the ground sends back up, for the underside of things.
const GROUND: Vec3 = Vec3::new(0.23, 0.23, 0.19);

/// Where the haze starts, and where it hides everything, before the edge of the terrain (m).
const HAZE_START: f32 = 700.0;
pub const HAZE_END: f32 = 4500.0;

/// Side of each face of the visible sky, and of the one that is reflected, in pixels.
const SKY_SIZE: usize = 1024;
const REFLECTED_SIZE: usize = 64;
const DIFFUSE_SIZE: usize = 8;

/// A cube map: six square faces of linear colours.
struct Cube {
    size: usize,
    pixels: Vec<Vec3>,
}

impl Cube {
    /// Paints every pixel by its direction in the world, one thread per face.
    fn paint(size: usize, colour: impl Fn(Vec3) -> Vec3 + Sync) -> Self {
        let mut pixels = vec![Vec3::ZERO; size * size * 6];
        std::thread::scope(|scope| {
            for (face, part) in pixels.chunks_mut(size * size).enumerate() {
                let colour = &colour;
                scope.spawn(move || {
                    for (i, p) in part.iter_mut().enumerate() {
                        *p = colour(direction(face, i % size, i / size, size));
                    }
                });
            }
        });
        Self { size, pixels }
    }

    fn halved(&self) -> Self {
        let (n, half) = (self.size, self.size / 2);
        let pixels = (0..half * half * 6)
            .map(|i| {
                let (face, y, x) = (i / (half * half), i / half % half, i % half);
                let k = face * n * n + 2 * y * n + 2 * x;
                (self.pixels[k] + self.pixels[k + 1] + self.pixels[k + n] + self.pixels[k + n + 1])
                    / 4.0
            })
            .collect();
        Self { size: half, pixels }
    }

    /// The mean over all directions, each weighed by `weight` of its cosine to the pixel's.
    fn blurred(&self, size: usize, weight: impl Fn(f32) -> f32 + Sync) -> Self {
        let n = self.size;
        let from: Vec<(Vec3, Vec3, f32)> = (self.pixels.iter().enumerate())
            .map(|(i, &c)| {
                let (face, y, x) = (i / (n * n), i / n % n, i % n);
                let at = |k: usize| (2.0 * k as f32 + 1.0) / n as f32 - 1.0;
                // Pixels in the corners of a face cover less of the sky.
                let area = (1.0 + at(x).powi(2) + at(y).powi(2)).powf(-1.5);
                (direction(face, x, y, n), c, area)
            })
            .collect();
        Self::paint(size, |d| {
            let (mut sum, mut total) = (Vec3::ZERO, 0.0);
            for &(towards, colour, area) in &from {
                let cos = d.dot(towards);
                if cos > 0.0 {
                    let w = weight(cos) * area;
                    sum += colour * w;
                    total += w;
                }
            }
            sum / total
        })
    }
}

/// World direction of a pixel of a cube map as Bevy samples it, with the z axis mirrored.
fn direction(face: usize, x: usize, y: usize, size: usize) -> Vec3 {
    let u = (2.0 * x as f32 + 1.0) / size as f32 - 1.0;
    let v = (2.0 * y as f32 + 1.0) / size as f32 - 1.0;
    let d = match face {
        0 => Vec3::new(1.0, -v, -u),
        1 => Vec3::new(-1.0, -v, u),
        2 => Vec3::new(u, 1.0, v),
        3 => Vec3::new(u, -1.0, -v),
        4 => Vec3::new(u, -v, 1.0),
        _ => Vec3::new(-u, -v, -1.0),
    };
    Vec3::new(d.x, d.y, -d.z).normalize()
}

fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Smooth noise from 0 to 1 with bumps about 1 apart.
fn noise(p: Vec2, seed: u32) -> f32 {
    let cell = p.floor();
    let f = p - cell;
    let f = f * f * (3.0 - 2.0 * f);
    let at = |dx: i32, dy: i32| {
        hash01(
            (cell.x as i32 + dx) as u32,
            (cell.y as i32 + dy) as u32,
            seed,
        )
    };
    let low = at(0, 0) + (at(1, 0) - at(0, 0)) * f.x;
    let high = at(0, 1) + (at(1, 1) - at(0, 1)) * f.x;
    low + (high - low) * f.y
}

/// Noise with ever finer detail, from 0 to 1. Each layer is turned to hide the grid.
fn layered_noise(mut p: Vec2, layers: u32) -> f32 {
    let turn = Vec2::from_angle(0.65);
    let (mut sum, mut total, mut part) = (0.0, 0.0, 1.0);
    for k in 0..layers {
        sum += part * noise(p, 40 + k);
        total += part;
        part *= 0.5;
        p = turn.rotate(p) * 2.03 + Vec2::new(17.3, 9.1);
    }
    sum / total
}

/// How thick the clouds are at a place on their layer, from 0 to 1.
fn cloud(p: Vec2) -> f32 {
    smoothstep(0.50, 0.74, layered_noise(p, 6))
}

/// Colour of the haze in a direction. Must match what Bevy makes of [`haze`].
fn haze_colour(dir: Vec3) -> Vec3 {
    let towards = dir.dot(TO_SUN.normalize()).max(0.0);
    HAZE + GLOW * towards.powf(GLOW_EXPONENT)
}

/// Linear light from the sky. Below the horizon there is only haze.
fn sky_colour(dir: Vec3) -> Vec3 {
    let haze = haze_colour(dir);
    if dir.y <= 0.0 {
        return haze;
    }
    // Hills reach a few degrees above the horizon, so the sky behind them is still haze.
    let clear = 1.0 - (-(dir.y * 2.6).powf(1.4)).exp();
    let to_sun = TO_SUN.normalize();
    let near_sun = dir.dot(to_sun).max(0.0);
    let glow = GLOW * (near_sun.powf(GLOW_EXPONENT) * 0.5 + near_sun.powf(60.0));
    let mut sky = haze.lerp(ZENITH + glow, clear);
    sky += Vec3::new(9.0, 8.2, 6.5) * smoothstep(0.99985, 0.99996, near_sun);

    // The layer curves down to the horizon, where the clouds sink into the haze.
    let at = dir.xz() / (dir.y + 0.12) * 1.5;
    let thick = cloud(at);
    if thick > 0.0 {
        // Lit where there is less cloud on the side of the sun.
        let sunward = cloud(at + to_sun.xz().normalize() * 0.22);
        let lit = (0.75 + 0.6 * (thick - sunward) - 0.35 * thick).clamp(0.0, 1.0);
        let colour = CLOUD_SHADE.lerp(CLOUD_LIT, lit) + GLOW * near_sun.powf(12.0);
        sky = sky.lerp(colour, thick * 0.92 * smoothstep(0.03, 0.22, dir.y));
    }
    sky
}

/// Bevy's `SomewhatBoringDisplayTransform`, as in `tonemapping.wesl`.
fn tone_map(c: Vec3) -> Vec3 {
    let curve = |v: f32| 1.0 - (-v).exp();
    let luma = c.dot(Vec3::new(0.2126, 0.7152, 0.0722));
    let blue = c.dot(Vec3::new(-0.1146, -0.3854, 0.5));
    let red = c.dot(Vec3::new(0.5, -0.4542, -0.0458));
    let bt = curve(blue.hypot(red) * 2.4);
    let desaturate = ((bt - 0.7) * 0.8).max(0.0).powi(2);
    let by_luma = c * (curve(luma) / luma.max(1e-5)).max(0.0);
    let by_channel = c.lerp(Vec3::splat(luma), desaturate).map(curve);
    by_luma.lerp(by_channel, bt * bt) * 0.97
}

/// Packs a colour as `Rgb9e5Ufloat`: three 9-bit numbers with a shared exponent.
fn pack(c: Vec3) -> u32 {
    let c = c.clamp(Vec3::ZERO, Vec3::splat(65_408.0));
    let mut exponent = (c.max_element().max(1e-10).log2().floor() as i32).max(-16) + 16;
    let scaled = |exponent: i32| (c / 2f32.powi(exponent - 24)).round();
    if scaled(exponent).max_element() > 511.0 {
        exponent += 1;
    }
    let [r, g, b] = scaled(exponent).to_array().map(|v| v as u32);
    r | g << 9 | b << 18 | (exponent as u32) << 27
}

/// A cube map image from ever smaller versions of the same cube.
fn cube_image(levels: &[Cube]) -> Image {
    let size = levels[0].size as u32;
    let mut image = Image::new_uninit(
        Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 6,
        },
        TextureDimension::D2,
        TextureFormat::Rgb9e5Ufloat,
        RenderAssetUsages::RENDER_WORLD,
    );
    let mut data = Vec::new();
    for face in 0..6 {
        for level in levels {
            let n = level.size * level.size;
            let pixels = &level.pixels[face * n..(face + 1) * n];
            data.extend(pixels.iter().flat_map(|&c| pack(c).to_le_bytes()));
        }
    }
    image.data = Some(data);
    image.texture_descriptor.mip_level_count = levels.len() as u32;
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::Cube),
        ..default()
    });
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor::linear());
    image
}

/// The sky as rougher and rougher surfaces reflect it, from a mirror to fully matt.
fn reflections() -> Vec<Cube> {
    let mirror = Cube::paint(REFLECTED_SIZE, |d| {
        // The sun is left out: it is a light of its own.
        sky_colour(d)
            .min(Vec3::splat(2.0))
            .lerp(GROUND, smoothstep(0.02, -0.06, d.y))
    });
    let count = REFLECTED_SIZE.ilog2() as usize;
    let mut sizes = vec![mirror];
    for _ in 0..count {
        sizes.push(sizes.last().unwrap().halved());
    }
    let blurred: Vec<Cube> = (2..=count)
        .map(|level| {
            let alpha2 = (level as f32 / count as f32).powi(4);
            // Enough of the sky to fill the highlight without visible steps.
            let from = &sizes[level.min(2)];
            from.blurred(REFLECTED_SIZE >> level, |cos| {
                // GGX, seen from straight above: the half vector is half the angle away.
                let half2 = (1.0 + cos) / 2.0;
                cos * alpha2 / (PI * (half2 * (alpha2 - 1.0) + 1.0).powi(2))
            })
        })
        .collect();
    sizes.truncate(2);
    sizes.extend(blurred);
    sizes
}

/// Haze that makes [`haze_colour`] when Bevy adds the light of the sun to it.
fn haze(exposure: f32) -> DistanceFog {
    let sun = SUN_COLOUR.to_linear().to_vec3() * SUN_ILLUMINANCE * exposure;
    let linear = |c: Vec3| Color::linear_rgb(c.x, c.y, c.z);
    DistanceFog {
        color: linear(HAZE),
        directional_light_color: linear(GLOW / sun),
        directional_light_exponent: GLOW_EXPONENT,
        falloff: FogFalloff::Linear {
            start: HAZE_START,
            end: HAZE_END,
        },
    }
}

/// Spawns the sun and returns what the camera needs to show the sky and be lit by it.
pub fn spawn_sky(commands: &mut Commands, images: &mut Assets<Image>) -> impl Bundle + use<> {
    commands.spawn((
        DirectionalLight {
            shadow_maps_enabled: true,
            color: SUN_COLOUR,
            illuminance: SUN_ILLUMINANCE,
            ..default()
        },
        Transform::from_translation(TO_SUN).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    // The sky map lights everything, from the right side.
    commands.insert_resource(GlobalAmbientLight::NONE);

    let reflected = reflections();
    let diffuse = reflected[2].blurred(DIFFUSE_SIZE, |cos| cos);
    let visible = Cube::paint(SKY_SIZE, |d| tone_map(sky_colour(d)));
    let exposure = Exposure::default();
    (
        exposure,
        Tonemapping::SomewhatBoringDisplayTransform,
        haze(exposure.exposure()),
        Skybox {
            image: Some(images.add(cube_image(&[visible]))),
            brightness: 1.0 / exposure.exposure(),
            ..default()
        },
        EnvironmentMapLight {
            diffuse_map: images.add(cube_image(&[diffuse])),
            specular_map: images.add(cube_image(&reflected)),
            intensity: SKY_LIGHT / exposure.exposure(),
            ..default()
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unpack(p: u32) -> Vec3 {
        let part = |shift: u32| (p >> shift & 511) as f32;
        Vec3::new(part(0), part(9), part(18)) * 2f32.powi((p >> 27) as i32 - 24)
    }

    #[test]
    fn packed_colours_come_back() {
        for c in [
            Vec3::ZERO,
            Vec3::ONE,
            Vec3::new(0.999, 0.4, 0.01),
            Vec3::new(9.0, 8.2, 6.5),
            Vec3::splat(511.6 / 512.0),
        ] {
            let error = (unpack(pack(c)) - c).abs().max_element();
            assert!(error <= c.max_element() / 500.0, "{c} off by {error}");
        }
    }

    #[test]
    fn faces_of_the_cube_look_the_right_way() {
        let middle = |face| direction(face, 32, 32, 65);
        let axes = [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::NEG_Z,
            Vec3::Z,
        ];
        for (face, axis) in axes.into_iter().enumerate() {
            assert!(middle(face).distance(axis) < 1e-5, "face {face}");
        }
        // The upper row of each side is up.
        for face in [0, 1, 4, 5] {
            assert!(direction(face, 32, 0, 65).y > 0.5);
        }
    }

    #[test]
    fn sky_meets_the_haze_at_the_horizon() {
        for k in 0..36 {
            let (sin, cos) = (k as f32 * PI / 18.0).sin_cos();
            let at = |up: f32| Vec3::new(sin, up, cos).normalize();
            let gap = tone_map(sky_colour(at(0.02))) - tone_map(haze_colour(at(-0.01)));
            assert!(gap.abs().max_element() < 0.03, "{k}: {gap}");
        }
    }

    #[test]
    fn haze_adds_up_with_the_light_of_the_sun() {
        let exposure = Exposure::default().exposure();
        let fog = haze(exposure);
        // As in `fog.wesl`, looking straight at the sun.
        let sun = SUN_COLOUR.to_linear().to_vec3() * SUN_ILLUMINANCE * exposure;
        let seen = fog.color.to_linear().to_vec3()
            + sun * fog.directional_light_color.to_linear().to_vec3();
        assert!(seen.distance(haze_colour(TO_SUN.normalize())) < 1e-4);
    }

    #[test]
    fn tone_mapping_keeps_order_and_range() {
        let mut last = -1.0;
        for k in 0..100 {
            let v = tone_map(Vec3::splat(k as f32 * 0.1)).x;
            assert!(v > last && v < 1.0);
            last = v;
        }
    }

    #[test]
    fn blurring_an_even_sky_changes_nothing() {
        let even = Cube::paint(8, |_| Vec3::new(0.2, 0.5, 0.9));
        for p in even.blurred(4, |cos| cos).pixels {
            assert!(p.distance(Vec3::new(0.2, 0.5, 0.9)) < 1e-4);
        }
    }

    #[test]
    fn light_from_above_is_brighter_than_from_below() {
        let levels = reflections();
        let sizes: Vec<_> = levels.iter().map(|c| c.size).collect();
        assert_eq!(sizes, [64, 32, 16, 8, 4, 2, 1]);
        let light = levels[2].blurred(1, |cos| cos).pixels;
        assert!(light[2].element_sum() > 1.5 * light[3].element_sum());
        assert!(light.iter().all(|c| c.is_finite()));
    }

    #[test]
    fn clouds_leave_blue_sky_between_them() {
        let all = 10_000;
        let clear = (0..all)
            .filter(|i| cloud(Vec2::new((i % 100) as f32, (i / 100) as f32) * 0.21) == 0.0)
            .count();
        assert!((all / 4..all * 9 / 10).contains(&clear), "{clear} clear");
    }
}
