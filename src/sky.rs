//! Sun, sky with clouds, haze and the light that the sky casts on everything.
//!
//! The sky is painted into cube maps, once for each choice of [`Conditions`]: a sharp one that is
//! seen, and small blurred ones that light the scene and are reflected by metal, paint and water.
//! None of it costs anything to update per frame. A new choice is painted in the background.
//!
//! Bevy sends meshes and their haze through the tone mapping, but not the sky behind them. So
//! the sky is tone mapped here, by the same curve, and far hills fade into it without an edge.

use std::f32::consts::PI;

use bevy::asset::RenderAssetUsages;
use bevy::camera::Exposure;
use bevy::camera::visibility::VisibilityRange;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::image::{ImageSampler, ImageSamplerDescriptor};
use bevy::light::{EnvironmentMapLight, Skybox};
use bevy::prelude::*;
use bevy::render::render_resource::{
    Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
};
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};

use crate::conditions::{CLEAR_REACH, Conditions, Look};
use crate::mesh_data::{MeshData, hash01};
use crate::settings::{Picture, Settings};
use crate::trees::sun_layers;

/// Strength of the light from the sky, 1 being what the painted sky would give.
const SKY_LIGHT: f32 = 1.0;
/// How narrow the glow towards the sun is.
const GLOW_EXPONENT: f32 = 6.0;
/// The terrain ends beyond this (m).
pub const HAZE_END: f32 = CLEAR_REACH;
/// Nothing is drawn this far beyond where the haze hides everything (m).
const BEYOND_HAZE: f32 = 50.0;
/// In no weather is anything to be seen from here on (m).
pub const OUT_OF_SIGHT: f32 = HAZE_END + BEYOND_HAZE;
/// Meshes are left out from a multiple of this distance on (m).
const RANGE_STEP: f32 = 50.0;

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
fn cloud(look: &Look, p: Vec2) -> f32 {
    let (from, to) = look.cloud_from;
    if from >= 1.0 {
        return 0.0;
    }
    smoothstep(from, to, layered_noise(p, 6))
}

/// Stars per unit of direction: about a quarter of a degree apart at the closest.
const STAR_CELLS: f32 = 200.0;
const STAR_SHARE: f32 = 0.0035;

/// Light of the star in a direction, mostly none.
fn star(dir: Vec3) -> f32 {
    let p = dir * STAR_CELLS;
    let cell = p.floor();
    let key = |k: u32| {
        hash01(
            cell.x as i32 as u32,
            cell.y as i32 as u32,
            (cell.z as i32 as u32).wrapping_mul(31).wrapping_add(k),
        )
    };
    if key(7) > STAR_SHARE || p.distance(cell + 0.5) > 0.45 {
        return 0.0;
    }
    0.12 + 0.9 * key(8).powi(4)
}

/// Colour of the haze in a direction. Must match what Bevy makes of [`haze`].
fn haze_colour(look: &Look, dir: Vec3) -> Vec3 {
    let towards = dir.dot(look.to_sun.normalize()).max(0.0);
    look.haze + look.glow * towards.powf(GLOW_EXPONENT)
}

/// Linear light from the sky. Below the horizon there is only haze.
fn sky_colour(look: &Look, dir: Vec3) -> Vec3 {
    let haze = haze_colour(look, dir);
    if dir.y <= 0.0 {
        return haze;
    }
    // Hills reach a few degrees above the horizon, so the sky behind them is still haze.
    let clear = 1.0 - (-(dir.y * look.clearing).powf(1.4)).exp();
    let to_sun = look.to_sun.normalize();
    let near_sun = dir.dot(to_sun).max(0.0);
    let glow = look.glow * (near_sun.powf(GLOW_EXPONENT) * 0.5 + near_sun.powf(60.0));
    let mut sky = haze.lerp(look.zenith + glow, clear);
    if look.stars > 0.0 {
        sky += Vec3::splat(look.stars * star(dir) * clear);
    }
    sky += look.disc * smoothstep(0.99985, 0.99996, near_sun);

    // The layer curves down to the horizon, where the clouds sink into the haze.
    let at = dir.xz() / (dir.y + 0.12) * 1.5;
    let thick = cloud(look, at);
    if thick > 0.0 {
        // Lit where there is less cloud on the side of the sun.
        let sunward = cloud(look, at + to_sun.xz().normalize() * 0.22);
        let lit = (0.75 + 0.6 * (thick - sunward) - 0.35 * thick).clamp(0.0, 1.0);
        let colour = look.cloud_shade.lerp(look.cloud_lit, lit) + look.glow * near_sun.powf(12.0);
        sky = sky.lerp(colour, thick * 0.92 * smoothstep(0.03, 0.22, dir.y));
    }
    sky
}

/// Bevy's `SomewhatBoringDisplayTransform`, as in `tonemapping.wesl`.
pub fn tone_map(c: Vec3) -> Vec3 {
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
fn reflections(look: &Look) -> Vec<Cube> {
    let mirror = Cube::paint(REFLECTED_SIZE, |d| {
        // The sun is left out: it is a light of its own.
        sky_colour(look, d)
            .min(Vec3::splat(2.0))
            .lerp(look.ground, smoothstep(0.02, -0.06, d.y))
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
fn haze(look: &Look, exposure: f32) -> DistanceFog {
    let sun = look.sun_colour.to_linear().to_vec3() * look.illuminance * exposure;
    let linear = |c: Vec3| Color::linear_rgb(c.x, c.y, c.z);
    DistanceFog {
        color: linear(look.haze),
        directional_light_color: linear(look.glow / sun),
        directional_light_exponent: GLOW_EXPONENT,
        falloff: FogFalloff::Linear {
            start: look.haze_start,
            end: look.reach,
        },
    }
}

/// The cube maps of one sky.
pub struct Painted {
    visible: Image,
    diffuse: Image,
    reflected: Image,
}

fn paint(look: &Look) -> Painted {
    let reflected = reflections(look);
    let diffuse = reflected[2].blurred(DIFFUSE_SIZE, |cos| cos);
    let visible = Cube::paint(SKY_SIZE, |d| tone_map(sky_colour(look, d)));
    Painted {
        visible: cube_image(&[visible]),
        diffuse: cube_image(&[diffuse]),
        reflected: cube_image(&reflected),
    }
}

fn casts_shadows(look: &Look, picture: Picture) -> bool {
    look.shadows && picture == Picture::High
}

fn sun(look: &Look, picture: Picture) -> (DirectionalLight, Transform) {
    (
        DirectionalLight {
            shadow_maps_enabled: casts_shadows(look, picture),
            color: look.sun_colour,
            illuminance: look.illuminance,
            ..default()
        },
        Transform::from_translation(look.to_sun).looking_at(Vec3::ZERO, Vec3::Y),
    )
}

/// What the camera needs to show the sky and be lit by it.
fn seen(look: &Look, painted: Painted, images: &mut Assets<Image>) -> impl Bundle + use<> {
    let exposure = Exposure::default();
    (
        exposure,
        Tonemapping::SomewhatBoringDisplayTransform,
        haze(look, exposure.exposure()),
        Skybox {
            image: Some(images.add(painted.visible)),
            brightness: 1.0 / exposure.exposure(),
            ..default()
        },
        EnvironmentMapLight {
            diffuse_map: images.add(painted.diffuse),
            specular_map: images.add(painted.reflected),
            intensity: SKY_LIGHT / exposure.exposure(),
            ..default()
        },
    )
}

/// How far the camera has to draw (m).
pub fn draw_distance(look: &Look) -> f32 {
    look.reach + BEYOND_HAZE
}

/// How far away a mesh that stays where it is still has to be drawn. Bevy leaves out what
/// is beside the view, but not what is beyond the `far` of the camera, so without this the whole
/// line ahead would be drawn in the colour of the haze.
pub fn within_haze(mesh: &MeshData) -> VisibilityRange {
    let (lo, hi) = mesh.bounds();
    let radius = lo.distance(hi) / 2.0;
    // In steps, as Bevy keeps a list of all the different ranges.
    let steps = ((OUT_OF_SIGHT + radius) / RANGE_STEP).ceil();
    VisibilityRange {
        use_aabb: true,
        ..VisibilityRange::abrupt(0.0, steps * RANGE_STEP)
    }
}

/// Spawns the sun and returns what the camera needs to show the sky and be lit by it.
pub fn spawn_sky(
    commands: &mut Commands,
    images: &mut Assets<Image>,
    look: &Look,
) -> impl Bundle + use<> {
    // `draw_as_set` takes the shadows away if they are not wanted.
    commands.spawn((sun(look, Picture::High), sun_layers()));
    // The sky map lights everything, from the right side.
    commands.insert_resource(GlobalAmbientLight::NONE);
    seen(look, paint(look), images)
}

/// The conditions of the sky that is seen, while the next one may still be painted.
#[derive(Resource, Default)]
pub struct Shown(Option<Conditions>);

/// Draws the picture as the settings say.
pub fn draw_as_set(
    settings: Res<Settings>,
    (conditions, shown): (Res<Conditions>, Res<Shown>),
    mut camera: Single<&mut Msaa, With<Camera3d>>,
    mut suns: Query<&mut DirectionalLight>,
) {
    camera.set_if_neq(match settings.picture() {
        Picture::High => Msaa::default(),
        Picture::Fast => Msaa::Off,
    });
    let look = shown.0.unwrap_or(*conditions).look();
    for mut sun in &mut suns {
        let casts = casts_shadows(&look, settings.picture());
        if sun.shadow_maps_enabled != casts {
            sun.shadow_maps_enabled = casts;
        }
    }
}

/// Paints the sky anew in the background when the conditions change, and then swaps the sky, its
/// light and the haze in one frame. A newer choice replaces one that is not ready yet.
pub fn repaint(
    mut commands: Commands,
    (conditions, settings): (Res<Conditions>, Res<Settings>),
    mut shown: ResMut<Shown>,
    mut painting: Local<Option<(Conditions, Task<Painted>)>>,
    mut images: ResMut<Assets<Image>>,
    mut camera: Single<(Entity, &mut Projection), With<Camera3d>>,
    suns: Query<Entity, With<DirectionalLight>>,
) {
    // The first sky was painted at the start.
    let now = *shown.0.get_or_insert(*conditions);
    let wanted = painting.as_ref().map_or(now, |p| p.0);
    if wanted != *conditions {
        let look = conditions.look();
        *painting = (now != *conditions).then(|| {
            let task = AsyncComputeTaskPool::get().spawn(async move { paint(&look) });
            (*conditions, task)
        });
    }
    let Some((ready, task)) = &mut *painting else {
        return;
    };
    let Some(painted) = block_on(poll_once(task)) else {
        return;
    };
    let look = ready.look();
    shown.0 = Some(*ready);
    *painting = None;
    let (camera, projection) = &mut *camera;
    commands
        .entity(*camera)
        .insert(seen(&look, painted, &mut images));
    if let Projection::Perspective(p) = &mut **projection {
        p.far = draw_distance(&look);
    }
    for id in &suns {
        commands.entity(id).insert(sun(&look, settings.picture()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;

    /// Directions, and the colours that were there before there was any other weather.
    const DAY_SKY: [([f32; 3], [f32; 3]); 7] = [
        ([0.3, 0.9, 0.1], [0.5921613, 0.71887815, 1.0001948]),
        ([-0.5, 0.5, 0.4], [0.58052194, 0.68809414, 0.97876096]),
        ([0.7, 0.15, -0.6], [0.6248067, 0.7793013, 1.0130078]),
        ([-0.86, 0.51, 0.36], [10.042879, 9.229324, 7.645825]),
        ([0.1, 0.4, -0.9], [0.34604838, 0.5320736, 0.8958993]),
        ([-0.9, 0.05, 0.3], [1.0276108, 1.0934924, 1.1676446]),
        ([0.4, -0.2, 0.8], [0.78, 0.92, 1.08]),
    ];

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
        for c in Conditions::all() {
            let look = c.look();
            for k in 0..36 {
                let (sin, cos) = (k as f32 * PI / 18.0).sin_cos();
                let at = |up: f32| Vec3::new(sin, up, cos).normalize();
                let sky = tone_map(sky_colour(&look, at(0.02)));
                let gap = sky - tone_map(haze_colour(&look, at(-0.01)));
                assert!(gap.abs().max_element() < 0.03, "{c:?} {k}: {gap}");
            }
        }
    }

    #[test]
    fn haze_adds_up_with_the_light_of_the_sun() {
        let exposure = Exposure::default().exposure();
        for c in Conditions::all() {
            let look = c.look();
            let fog = haze(&look, exposure);
            // As in `fog.wesl`, looking straight at the sun.
            let sun = look.sun_colour.to_linear().to_vec3() * look.illuminance * exposure;
            let seen = fog.color.to_linear().to_vec3()
                + sun * fog.directional_light_color.to_linear().to_vec3();
            let wanted = haze_colour(&look, look.to_sun.normalize());
            assert!(seen.distance(wanted) < 1e-4, "{c:?}");
        }
    }

    #[test]
    fn a_clear_day_looks_as_it_always_did() {
        let look = Conditions::default().look();
        for (dir, colour) in DAY_SKY {
            let now = sky_colour(&look, Vec3::from_array(dir).normalize());
            assert!(
                now.distance(Vec3::from_array(colour)) < 1e-4,
                "{dir:?}: {now:?}"
            );
        }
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
        for c in Conditions::all() {
            let levels = reflections(&c.look());
            let sizes: Vec<_> = levels.iter().map(|c| c.size).collect();
            assert_eq!(sizes, [64, 32, 16, 8, 4, 2, 1]);
            let light = levels[2].blurred(1, |cos| cos).pixels;
            let (above, below) = (light[2].element_sum(), light[3].element_sum());
            assert!(above > 1.5 * below, "{c:?}: {above} {below}");
            assert!(light.iter().all(|c| c.is_finite()));
        }
    }

    #[test]
    fn clouds_leave_blue_sky_between_them() {
        let look = Conditions::default().look();
        let all = 10_000;
        let clear = (0..all)
            .filter(|i| cloud(&look, Vec2::new((i % 100) as f32, (i / 100) as f32) * 0.21) == 0.0)
            .count();
        assert!((all / 4..all * 9 / 10).contains(&clear), "{clear} clear");
    }

    #[test]
    fn stars_are_few_but_there() {
        let sky = Cube::paint(128, |d| Vec3::splat(star(d)));
        let lit = sky.pixels.iter().filter(|p| p.x > 0.0).count();
        assert!((20..1000).contains(&lit), "{lit}");
    }

    #[test]
    fn a_fast_picture_has_no_shadows_and_high_is_as_ever() {
        let mut world = World::new();
        world.init_resource::<Conditions>();
        world.init_resource::<Shown>();
        let camera = world.spawn((Camera3d::default(), Msaa::default())).id();
        let day = Conditions::default().look();
        let light = world.spawn(sun(&day, Picture::High)).id();
        for (picture, weather, shadows) in [
            (Picture::High, "clear", true),
            (Picture::Fast, "clear", false),
            (Picture::High, "rain", false),
            (Picture::High, "clear", true),
        ] {
            let conditions = Conditions::parse(None, Some(weather));
            world.insert_resource(conditions);
            world.insert_resource(Settings::for_shot(picture, default()));
            world.run_system_once(draw_as_set).unwrap();
            let msaa = *world.get::<Msaa>(camera).unwrap();
            assert_eq!(msaa == Msaa::default(), picture == Picture::High);
            let light = world.get::<DirectionalLight>(light).unwrap();
            assert_eq!(light.shadow_maps_enabled, shadows);
            let new = sun(&conditions.look(), picture).0;
            assert_eq!(new.shadow_maps_enabled, shadows);
        }
        // While the sky of a rainy day is still being painted, the sunny one keeps its shadows.
        world.insert_resource(Shown(Some(Conditions::default())));
        world.insert_resource(Conditions::parse(None, Some("rain")));
        world.run_system_once(draw_as_set).unwrap();
        let light = world.get::<DirectionalLight>(light).unwrap();
        assert!(light.shadow_maps_enabled);
    }

    #[test]
    fn the_last_of_several_choices_is_shown() {
        let mut app = App::new();
        app.add_plugins(TaskPoolPlugin::default())
            .init_resource::<Assets<Image>>()
            .init_resource::<Conditions>()
            .init_resource::<Settings>()
            .init_resource::<Shown>()
            .add_systems(Update, repaint);
        let camera = app
            .world_mut()
            .spawn((
                Camera3d::default(),
                Projection::Perspective(PerspectiveProjection::default()),
            ))
            .id();
        let light = app
            .world_mut()
            .spawn(sun(&Conditions::default().look(), Picture::High))
            .id();
        app.update();
        assert!(app.world().get::<Skybox>(camera).is_none(), "painted twice");
        let wanted = Conditions::parse(Some("night"), Some("fog"));
        for c in [Conditions::parse(Some("dusk"), None), wanted] {
            app.insert_resource(c);
            app.update();
        }
        let since = std::time::Instant::now();
        while app.world().get::<Skybox>(camera).is_none() && since.elapsed().as_secs() < 60 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            app.update();
        }
        let look = wanted.look();
        let world = app.world();
        assert!(world.get::<EnvironmentMapLight>(camera).is_some());
        let light = world.get::<DirectionalLight>(light).unwrap();
        assert_eq!(light.illuminance, look.illuminance);
        let Some(Projection::Perspective(p)) = world.get::<Projection>(camera) else {
            panic!("no projection")
        };
        assert_eq!(p.far, draw_distance(&look));
    }

    #[test]
    fn meshes_are_drawn_until_the_haze_hides_all_of_them() {
        let furthest = Conditions::all().map(|c| c.look().reach);
        assert!(furthest.fold(0.0, f32::max) < OUT_OF_SIGHT);
        for (at, half) in [
            (Vec3::ZERO, Vec3::splat(0.5)),
            (
                Vec3::new(4000.0, 20.0, -9000.0),
                Vec3::new(128.0, 40.0, 128.0),
            ),
            (Vec3::new(-700.0, 0.0, 300.0), Vec3::new(1500.0, 0.0, 20.0)),
        ] {
            let mut mesh = MeshData::default();
            mesh.push_oriented_box(at, [Vec3::X, Vec3::Y, Vec3::Z], half);
            let range = within_haze(&mesh);
            // Bevy measures to the middle, and only fades meshes in and out by their origin.
            assert!(range.use_aabb && range.is_abrupt());
            assert!(range.is_visible_at_all(0.0));
            // Seen in the direction of a corner, which is then the nearest part.
            assert!(range.is_visible_at_all(OUT_OF_SIGHT + half.length() - 0.1));
            assert!(!range.is_visible_at_all(OUT_OF_SIGHT + half.length() + RANGE_STEP + 0.1));
        }
    }
}
