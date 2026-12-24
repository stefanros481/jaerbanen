//! Trees. Close to the camera they have crowns of many small cards with twigs and leaves cut out
//! of them, further away closed shapes, and far from the line only a few triangles each.

use std::f32::consts::{GOLDEN_RATIO, TAU};

use bevy::camera::visibility::{RenderLayers, VisibilityRange};
use bevy::light::NotShadowCaster;
use bevy::math::Vec4;
use bevy::prelude::*;

use crate::lineside::{TREE_SPREAD, crown_start};
use crate::mesh_data::{MeshData, hash01};
use crate::scenery::{chunk_key, merge_by_chunk, srgb};
use crate::sky::{OUT_OF_SIGHT, within_haze};
use crate::textures::cut_out_image;
use crate::track::Track;

/// Trees further from the line than this are never seen from close by (m). They are drawn
/// with a few triangles each and merged like the buildings.
const FAR_TREES: f32 = 700.0;
/// Trees are modelled 10 m tall and scaled to their height.
const TREE_MODEL_HEIGHT: f32 = 10.0;
const TREE_KINDS: usize = 3;

/// Cone around +Y from `base` with smooth-ish side normals.
fn push_cone(m: &mut MeshData, base: Vec3, radius: f32, height: f32, segments: u32) {
    let tip = base + Vec3::Y * height;
    let slope = radius / height;
    for i in 0..segments {
        let a0 = std::f32::consts::TAU * i as f32 / segments as f32;
        let a1 = std::f32::consts::TAU * (i + 1) as f32 / segments as f32;
        let (d0, d1) = (
            Vec3::new(a0.cos(), 0.0, a0.sin()),
            Vec3::new(a1.cos(), 0.0, a1.sin()),
        );
        let n0 = (d0 + Vec3::Y * slope).normalize();
        let n1 = (d1 + Vec3::Y * slope).normalize();
        let nm = (n0 + n1).normalize();
        let i0 = m.push_vertex(base + d0 * radius, n0, Vec2::ZERO);
        let i1 = m.push_vertex(base + d1 * radius, n1, Vec2::X);
        let i2 = m.push_vertex(tip, nm, Vec2::Y);
        m.tri(i0, i1, i2, nm);
        // Underside.
        let j0 = m.push_vertex(base + d0 * radius, Vec3::NEG_Y, Vec2::ZERO);
        let j1 = m.push_vertex(base + d1 * radius, Vec3::NEG_Y, Vec2::X);
        let j2 = m.push_vertex(base, Vec3::NEG_Y, Vec2::Y);
        m.tri(j0, j1, j2, Vec3::NEG_Y);
    }
}

/// Closed tree model `kind` (0 conifer, 1 broadleaf, 2 round), 10 m tall, base at the origin.
fn tree_data(kind: usize) -> MeshData {
    let mut m = MeshData::default();
    let trunk_h = if kind == 0 { 2.0 } else { 3.5 };
    m.push_cylinder(
        Vec3::Y * ((trunk_h + 0.6) / 2.0 - 0.3),
        Vec3::Y,
        0.22,
        trunk_h + 0.6,
        8,
    );
    m.fill_color(srgb(0.30, 0.22, 0.15));
    match kind {
        0 => {
            for (y, r, h) in [(1.5, 2.6, 4.5), (4.0, 2.0, 4.0), (6.3, 1.3, 3.7)] {
                push_cone(&mut m, Vec3::Y * y, r, h, 10);
            }
            m.fill_color(srgb(0.13, 0.27, 0.12));
        }
        1 => {
            // Two stacked spindles make a rough oval crown.
            push_cone(&mut m, Vec3::Y * 5.5, 3.2, 4.5, 9);
            push_cone(&mut m, Vec3::Y * 5.5, 3.2, -3.0, 9);
            m.fill_color(srgb(0.16, 0.32, 0.09));
        }
        _ => {
            push_cone(&mut m, Vec3::Y * 6.0, 3.6, 4.0, 9);
            push_cone(&mut m, Vec3::Y * 6.0, 3.6, -3.2, 9);
            m.fill_color(srgb(0.20, 0.36, 0.12));
        }
    }
    m
}

/// A few triangles in the shape and colour of a tree of [`tree_data`], for seeing from afar.
fn far_tree_data(t: &[f32; 5]) -> MeshData {
    let [x, z, y, h, kind] = *t;
    let mut m = MeshData::default();
    // Radius, lowest, widest and highest point of the crown.
    let (r, low, wide, colour) = match kind as usize {
        0 => (2.3, 1.5, 1.5, srgb(0.13, 0.27, 0.12)),
        1 => (2.9, 2.5, 5.5, srgb(0.16, 0.32, 0.09)),
        _ => (3.3, 2.8, 6.0, srgb(0.20, 0.36, 0.12)),
    };
    let scale = h / TREE_MODEL_HEIGHT;
    let base = Vec3::new(x, y - 0.2, z);
    let mut point = |out: Vec3, up: f32, n: Vec3| {
        m.push_vertex(
            base + (out + Vec3::Y * up) * scale,
            n.normalize(),
            Vec2::ZERO,
        )
    };
    let sides = [Vec3::X, Vec3::NEG_Z, Vec3::NEG_X, Vec3::Z];
    let ring = sides.map(|d| point(d * r, wide, d + Vec3::Y * 0.4));
    let top = point(Vec3::ZERO, TREE_MODEL_HEIGHT, Vec3::Y);
    let bottom = (low < wide).then(|| point(Vec3::ZERO, low, Vec3::NEG_Y));
    for i in 0..4 {
        let (a, b) = (ring[i], ring[(i + 1) % 4]);
        let out = sides[i] + sides[(i + 1) % 4];
        m.tri(a, b, top, out);
        if let Some(bottom) = bottom {
            m.tri(b, a, bottom, out);
        }
    }
    m.fill_color(colour);
    m
}

/// Distance from the camera over which leafy trees give way to closed ones (m).
const LEAFY_REACH: std::ops::Range<f32> = 130.0..155.0;
/// Different leafy models of each kind.
const SHAPES: usize = 3;
/// Side of the texture for leafy trees in pixels, and of each of its four parts: twigs of a
/// conifer and leaves above, other leaves and bark below.
const SIDE: usize = 1024;
const PART: usize = SIDE / 2;
/// Kept clear around each part, so that the smaller versions do not mix them at once.
const MARGIN: f32 = 0.05;
/// Cards leave out this much of the part at each side, as a share.
const INSET: f32 = 0.025;
const BARK: Vec2 = Vec2::new(0.5, 0.5);

/// Part of the texture, painted in strokes: brightness, and whether there is anything.
struct Canvas {
    pixels: Vec<(f32, f32)>,
}

impl Canvas {
    fn new(background: f32) -> Self {
        Self {
            pixels: vec![(background, 0.0); PART * PART],
        }
    }

    /// A stroke from `a` to `b`, thickest in the middle by `bulge` more than at its ends.
    /// Places and sizes are shares of the part, with y downwards.
    fn stroke(&mut self, a: Vec2, b: Vec2, half: f32, bulge: f32, shade: f32) {
        let n = PART as f32;
        let reach = half + bulge + 1.0 / n;
        let lo = ((a.min(b) - reach) * n).max(Vec2::ZERO).as_uvec2();
        let hi = ((a.max(b) + reach) * n)
            .min(Vec2::splat(n))
            .ceil()
            .as_uvec2();
        let d = b - a;
        for y in lo.y..hi.y.min(PART as u32) {
            for x in lo.x..hi.x.min(PART as u32) {
                let p = (Vec2::new(x as f32, y as f32) + 0.5) / n;
                let t = ((p - a).dot(d) / d.length_squared()).clamp(0.0, 1.0);
                let width = half + bulge * 4.0 * t * (1.0 - t);
                let inside = (width - p.distance(a + d * t)) * n + 0.5;
                if inside > 0.0 {
                    let pixel = &mut self.pixels[y as usize * PART + x as usize];
                    let cover = inside.min(1.0);
                    pixel.0 = pixel.0.lerp(shade, cover);
                    pixel.1 = pixel.1.max(cover);
                }
            }
        }
    }
}

/// A flat branch of a conifer, from the trunk at the bottom to its tip at the top.
fn needles() -> Canvas {
    let mut c = Canvas::new(0.6);
    let at = |x: f32, up: f32| Vec2::new(x, 1.0 - up);
    let (from, to) = (MARGIN, 1.0 - MARGIN);
    c.stroke(at(0.5, from), at(0.5, to - 0.05), 0.006, 0.0, 0.35);
    let mut needle = 0;
    let mut row = |c: &mut Canvas, a: Vec2, b: Vec2, length: f32| {
        let along = (b - a).normalize();
        let count = (a.distance(b) / 0.0085) as u32;
        for i in 0..=count {
            for side in [-1.0, 1.0] {
                needle += 1;
                let r = |k: u32| hash01(needle, k, 150);
                let p = a.lerp(b, (i as f32 + r(0)) / (count + 1) as f32);
                let out = Vec2::from_angle(side * (0.7 + 0.4 * r(1))).rotate(along);
                let shade = 0.45 + 0.5 * r(2);
                c.stroke(
                    p,
                    p + out * length * (0.7 + 0.5 * r(3)),
                    0.0022,
                    0.0014,
                    shade,
                );
            }
        }
    };
    let twigs = 17;
    for i in 0..twigs {
        let t = i as f32 / twigs as f32;
        let up = 0.07 + 0.82 * t;
        let length = 0.40 * (1.0 - t).powf(0.75) + 0.05;
        for side in [-1.0, 1.0] {
            let r = |k: u32| hash01(i, k, if side > 0.0 { 151 } else { 152 });
            let angle = side * (0.95 + 0.2 * (r(0) - 0.5));
            let out = Vec2::new(angle.sin(), -angle.cos()) * length * (0.8 + 0.25 * r(1));
            let start = at(0.5, up + 0.02 * r(2));
            let mut end = start + out;
            end.y = end.y.max(MARGIN + 0.02);
            c.stroke(start, end, 0.003, 0.0, 0.4);
            row(&mut c, start, end, 0.034);
        }
    }
    row(&mut c, at(0.5, from), at(0.5, to - 0.03), 0.036);
    c
}

/// A loose cluster of leaves; `size` is the length of a leaf.
fn leaves(size: f32, count: u32, seed: u32) -> Canvas {
    let mut c = Canvas::new(0.6);
    for i in 0..count {
        let r = |k: u32| hash01(i, k, seed);
        // Denser towards the middle, with a ragged edge.
        let away = (0.5 - MARGIN - size * 0.6) * r(0).powf(0.62) * (0.8 + 0.2 * r(4));
        let p = Vec2::splat(0.5) + Vec2::from_angle(r(1) * TAU) * away;
        let along = Vec2::from_angle(r(2) * TAU) * size / 2.0;
        // Those painted last lie on top and get the most light.
        let shade = 0.35 + 0.35 * i as f32 / count as f32 + 0.3 * r(3);
        c.stroke(p - along, p + along, size * 0.05, size * 0.22, shade);
    }
    c
}

fn bark() -> Canvas {
    let mut c = Canvas::new(0.55);
    for i in 0..900 {
        let r = |k: u32| hash01(i, k, 160);
        let a = Vec2::new(r(0), r(1) * 1.2 - 0.2);
        let b = a + Vec2::new(0.03 * (r(2) - 0.5), 0.08 + 0.14 * r(3));
        c.stroke(a, b, 0.001, 0.005 * r(4), 0.3 + 0.55 * r(5));
    }
    // Solid, but clear of the leaves next to it.
    for (i, p) in c.pixels.iter_mut().enumerate() {
        let at = Vec2::new((i % PART) as f32, (i / PART) as f32) / PART as f32;
        let inside = (at - 0.5).abs().max_element() < 0.5 - MARGIN;
        p.1 = f32::from(inside);
    }
    c
}

/// All four parts in one picture. Between twigs and leaves the colour goes on, so that their
/// edges do not get dark or light seams.
fn leaf_pixels() -> Vec<Vec4> {
    let parts = [
        needles(),
        leaves(0.105, 230, 161),
        leaves(0.085, 330, 162),
        bark(),
    ];
    (0..SIDE * SIDE)
        .map(|i| {
            let (x, y) = (i % SIDE, i / SIDE);
            let part = &parts[y / PART * 2 + x / PART];
            let (shade, cover) = part.pixels[y % PART * PART + x % PART];
            Vec3::splat(shade).extend(cover)
        })
        .collect()
}

/// Where the parts of the texture for each kind of tree start.
fn foliage_part(kind: usize) -> Vec2 {
    [Vec2::ZERO, Vec2::new(0.5, 0.0), Vec2::new(0.0, 0.5)][kind]
}

/// A leafy tree while it is put together, 10 m tall with its base at the origin.
struct Leafy {
    m: MeshData,
    /// Roughly the same without anything cut out, to cast the shadow: cutting out twigs and
    /// leaves in the shadow maps as well takes longer than drawing the trees.
    shadow: MeshData,
    kind: usize,
    seed: u32,
    /// Middle of the crown, from where the light on it is reckoned.
    middle: Vec3,
    colour: Vec3,
    /// Nothing reaches further from the trunk (m).
    reach: f32,
    /// No branch hangs lower than this (m).
    lowest: f32,
}

impl Leafy {
    fn random(&self, i: usize, k: u32) -> f32 {
        hash01(i as u32, k, self.seed)
    }

    /// Brightness and hue of a card.
    fn tint(&self, i: usize, light: f32) -> [f32; 4] {
        let warm = 0.16 * (self.random(i, 20) - 0.5);
        let c = self.colour * light * (0.88 + 0.24 * self.random(i, 21));
        [c.x * (1.0 + warm), c.y, c.z * (1.0 - warm), 1.0]
    }

    /// A card with the foliage on it. `corners` go around from its lower left; `light` is the
    /// brightness at the lower and upper edge: it is darker inside the crown.
    fn card(&mut self, i: usize, mut corners: [Vec3; 4], light: [f32; 2]) {
        for p in &mut corners {
            let out = p.xz().length();
            if out > self.reach {
                (p.x, p.z) = (p.x * self.reach / out, p.z * self.reach / out);
            }
            p.y = p.y.clamp(self.lowest, TREE_MODEL_HEIGHT);
        }
        self.cast(i, corners);
        let part = foliage_part(self.kind);
        let uvs = [Vec2::Y, Vec2::ONE, Vec2::X, Vec2::ZERO];
        let index = [0, 1, 2, 3].map(|k| {
            let p = corners[k];
            let n = (p - self.middle).normalize_or(Vec3::Y) + Vec3::Y * 0.35;
            let v = self.m.push_vertex(
                p,
                n.normalize(),
                part + (INSET + uvs[k] * (1.0 - 2.0 * INSET)) / 2.0,
            );
            self.m.colors.push(self.tint(i, light[usize::from(k > 1)]));
            v
        });
        let normal = (corners[1] - corners[0]).cross(corners[3] - corners[0]);
        self.m.tri(index[0], index[1], index[2], normal);
        self.m.tri(index[0], index[2], index[3], normal);
    }

    /// The shadow of a card: the outline of a branch, or an uneven patch of leaves.
    fn cast(&mut self, i: usize, [a, b, c, d]: [Vec3; 4]) {
        let at = |x: f32, y: f32| a.lerp(b, x).lerp(d.lerp(c, x), y);
        let outline: Vec<Vec3> = if self.kind == 0 {
            [
                (0.5, 0.05),
                (0.88, 0.25),
                (0.72, 0.62),
                (0.5, 0.95),
                (0.28, 0.62),
                (0.12, 0.25),
            ]
            .map(|(x, y)| at(x, y))
            .to_vec()
        } else {
            (0..7)
                .map(|k| {
                    let r = 0.3 + 0.17 * self.random(i, 30 + k);
                    let p = Vec2::from_angle(k as f32 / 7.0 * TAU) * r + 0.5;
                    at(p.x, p.y)
                })
                .collect()
        };
        let normal = (b - a).cross(d - a).normalize_or(Vec3::Y);
        let first = self.shadow.positions.len() as u32;
        for p in &outline {
            self.shadow.push_vertex(*p, normal, Vec2::ZERO);
        }
        for k in 1..outline.len() as u32 - 1 {
            self.shadow.tri(first, first + k, first + k + 1, normal);
        }
    }

    /// Gives what was added since `first` bark, or its even part, and a colour.
    fn solid(&mut self, first: usize, colour: Vec3) {
        for uv in &mut self.m.uvs[first..] {
            let within = Vec2::from_array(*uv).clamp(Vec2::ZERO, Vec2::ONE) * 0.4 + 0.05;
            *uv = (BARK + within).to_array();
        }
        self.m.fill_color(colour.extend(1.0).to_array());
    }
}

fn linear(r: f32, g: f32, b: f32) -> Vec3 {
    Color::srgb(r, g, b).to_linear().to_vec3()
}

/// Whorls of branches that get shorter upwards, around a dark core.
fn push_conifer(t: &mut Leafy) {
    let core = t.m.positions.len();
    push_cone(&mut t.m, Vec3::Y * 1.7, 0.7, 6.6, 7);
    t.solid(core, t.colour * 0.8);
    let (low, high) = (1.3, 9.35);
    let whorls = 17;
    let mut i = 0;
    for w in 0..whorls {
        let up = w as f32 / (whorls - 1) as f32;
        let y = low + (high - low) * up;
        let radius = 2.95 * (1.0 - up).powf(0.85) + 0.42;
        let count = (8.0 - 3.5 * up).round() as usize;
        for k in 0..count {
            i += 1;
            let turn = (k as f32 + 0.5 * t.random(i, 1)) / count as f32 + w as f32 * 0.37;
            let level = Vec2::from_angle(turn * TAU);
            let out = Vec3::new(level.x, 0.0, level.y);
            let length = radius * (0.82 + 0.3 * t.random(i, 2));
            // Lower branches hang, the topmost ones point up.
            let rise = -0.42 + 0.95 * up.powi(2) + 0.2 * (t.random(i, 3) - 0.5);
            let along = (out + Vec3::Y * rise).normalize();
            // Rolled to one side or the other, so that they are seen from the side as well.
            let roll = if k % 2 == 0 { 0.65 } else { -0.65 };
            let flat = Vec3::Y.cross(out);
            let side = Quat::from_axis_angle(along, roll) * flat * length * 0.42;
            let a = Vec3::Y * (y + 0.15 * t.random(i, 4));
            let b = a + along * length;
            t.card(i, [a - side, a + side, b + side, b - side], [0.72, 1.2]);
        }
    }
    // The leader.
    for k in 0..3 {
        let side = Vec2::from_angle(k as f32 * TAU / 6.0) * 0.42;
        let side = Vec3::new(side.x, 0.0, side.y);
        let (a, b) = (Vec3::Y * 8.5, Vec3::Y * TREE_MODEL_HEIGHT);
        t.card(i + k, [a - side, a + side, b + side, b - side], [1.0, 1.2]);
    }
}

/// Clusters of leaves all over an egg-shaped crown, around a dark core.
fn push_broadleaf(t: &mut Leafy, half: Vec3, count: usize) {
    let core = t.m.positions.len();
    let (segments, r) = (7, half * 0.45);
    push_cone(&mut t.m, t.middle, r.x, r.y, segments);
    push_cone(&mut t.m, t.middle, r.x, -r.y, segments);
    t.solid(core, t.colour * 0.5);
    for i in 0..count {
        // Evenly spread over a sphere, then moved about.
        let y = 1.0 - 2.0 * (i as f32 + 0.5) / count as f32;
        let level = Vec2::from_angle(TAU * i as f32 / GOLDEN_RATIO + 0.8 * t.random(i, 1));
        let round = (1.0 - y * y).sqrt();
        let d = Vec3::new(level.x * round, y, level.y * round);
        let depth = 0.58 + 0.32 * t.random(i, 2);
        let p = t.middle + d * half * depth;
        // Facing outwards, more or less.
        let lean = Vec3::new(t.random(i, 3), t.random(i, 4), t.random(i, 5)) - 0.5;
        let face = (d + lean * 1.5).normalize_or(Vec3::Y);
        let (a, b) = face.any_orthonormal_pair();
        let size = 0.95 + 0.4 * t.random(i, 6);
        let (a, b) = (a * size, b * size);
        let light = (0.42 + 0.62 * depth) * (0.88 + 0.22 * y);
        t.card(i, [p - a - b, p + a - b, p + a + b, p - a + b], [light; 2]);
    }
}

/// Leafy model `shape` of a `kind` as in [`tree_data`], and what casts its shadow.
fn leafy_tree_data(kind: usize, shape: usize) -> [MeshData; 2] {
    let closed = tree_data(kind);
    let [r, g, b, _] = *closed.colors.last().unwrap();
    // The texture is darker than white, and the shapes differ a little.
    let shade = [1.0, 0.86, 1.14][shape % 3] * SELF_SHADE / LEAF_SHADE;
    let middle = [4.0, 6.2, 6.3][kind];
    let mut t = Leafy {
        m: MeshData::default(),
        shadow: MeshData::default(),
        kind,
        seed: 170 + (kind * SHAPES + shape) as u32,
        middle: Vec3::Y * middle,
        colour: Vec3::new(r, g, b) * shade,
        reach: TREE_SPREAD * TREE_MODEL_HEIGHT - 0.02,
        lowest: crown_start(kind) * TREE_MODEL_HEIGHT,
    };
    let height = if kind == 0 { 5.5 } else { 5.8 };
    t.m.push_cylinder(
        Vec3::Y * (height / 2.0 - 0.3),
        Vec3::Y,
        0.19,
        height + 0.6,
        8,
    );
    t.solid(0, linear(0.40, 0.31, 0.23));
    match kind {
        0 => push_conifer(&mut t),
        1 => push_broadleaf(&mut t, Vec3::new(3.2, 3.8, 3.2), 80),
        _ => push_broadleaf(&mut t, Vec3::new(3.6, 3.6, 3.6), 90),
    }
    let mut trunk = MeshData::default();
    trunk.push_cylinder(
        Vec3::Y * (height / 2.0 - 0.3),
        Vec3::Y,
        0.19,
        height + 0.6,
        6,
    );
    t.shadow.append(trunk);
    [t.m, t.shadow]
}

/// Makes up for the shade that cards cast on each other, for the colour of the closed trees.
/// [`shade_leaves`] takes it back when no shadows are drawn.
const SELF_SHADE: f32 = 1.4;
/// Only the sun sees what is on this layer.
const SHADOW_LAYER: usize = 1;

/// What the sun has to light and cast shadows of.
pub fn sun_layers() -> RenderLayers {
    RenderLayers::from_layers(&[0, SHADOW_LAYER])
}

/// About the mean brightness of twigs and leaves in the texture.
const LEAF_SHADE: f32 = 0.62;

/// Leaves are matt: with more, the warm sun turns dark ones brown.
const REFLECTANCE: f32 = 0.2;

fn leafy_material(images: &mut Assets<Image>) -> StandardMaterial {
    StandardMaterial {
        base_color: Color::linear_rgb(1.0, 1.0, 1.0),
        base_color_texture: Some(images.add(cut_out_image(leaf_pixels(), SIDE))),
        perceptual_roughness: 0.9,
        reflectance: REFLECTANCE,
        // Smooth edges by the samples of a pixel, or a plain cut without them.
        alpha_mode: AlphaMode::AlphaToCoverage,
        // Both sides are seen, but lit by the place in the crown, not by the way they face.
        cull_mode: None,
        double_sided: false,
        ..default()
    }
}

/// The material of all leafy trees.
#[derive(Resource)]
pub struct LeafyMaterial(Handle<StandardMaterial>);

/// Keeps leafy trees as bright as closed ones, with and without shadows of the sun.
pub fn shade_leaves(
    suns: Query<&DirectionalLight, Changed<DirectionalLight>>,
    leafy: Option<Res<LeafyMaterial>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let (Some(sun), Some(leafy)) = (suns.iter().next(), leafy) else {
        return;
    };
    let light = if sun.shadow_maps_enabled {
        1.0
    } else {
        1.0 / SELF_SHADE
    };
    let colour = Color::linear_rgb(light, light, light);
    // Touching the material uploads it again.
    if (materials.get(&leafy.0)).is_some_and(|m| m.base_color != colour)
        && let Some(mut material) = materials.get_mut(&leafy.0)
    {
        material.base_color = colour;
    }
}

pub fn spawn_trees(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    trees: &[[f32; 5]],
    track: &Track,
) {
    let leafy_mat = materials.add(leafy_material(images));
    commands.insert_resource(LeafyMaterial(leafy_mat.clone()));
    let shadow_mat = materials.add(StandardMaterial {
        cull_mode: None,
        ..default()
    });
    let closed_mat = materials.add(StandardMaterial {
        perceptual_roughness: 0.9,
        reflectance: REFLECTANCE,
        ..default()
    });
    let mut add = |m: MeshData| meshes.add(m.into_mesh());
    let closed: Vec<Handle<Mesh>> = (0..TREE_KINDS).map(|k| add(tree_data(k))).collect();
    let leafy: Vec<[Handle<Mesh>; 2]> = (0..TREE_KINDS * SHAPES)
        .map(|i| leafy_tree_data(i / SHAPES, i % SHAPES).map(&mut add))
        .collect();
    let near_range = VisibilityRange {
        start_margin: 0.0..0.0,
        end_margin: LEAFY_REACH,
        use_aabb: false,
    };
    let beyond_range = VisibilityRange {
        start_margin: LEAFY_REACH,
        end_margin: OUT_OF_SIGHT..OUT_OF_SIGHT,
        use_aabb: false,
    };
    let by_line = |t: &[f32; 5]| {
        let p = Vec3::new(t[0], 0.0, t[1]);
        let nearest = track.position(track.nearest(p).0);
        nearest.xz().distance(p.xz()) < FAR_TREES
    };
    let (near, far): (Vec<_>, Vec<_>) = (trees.iter().enumerate()).partition(|(_, t)| by_line(t));
    let key = |t: &[f32; 5]| chunk_key(t[0], t[1]);
    for chunk in merge_by_chunk(far.into_iter(), key, |_, t| far_tree_data(t)) {
        commands.spawn((
            within_haze(&chunk),
            Mesh3d(meshes.add(chunk.into_mesh())),
            MeshMaterial3d(closed_mat.clone()),
        ));
    }
    for (i, t) in near {
        let [x, z, y, h, kind] = *t;
        let yaw = hash01(i as u32, 5, 9) * std::f32::consts::TAU;
        let kind = (kind as usize).min(TREE_KINDS - 1);
        let shape = (hash01(i as u32, 6, 9) * SHAPES as f32) as usize % SHAPES;
        let place = Transform::from_xyz(x, y - 0.2, z)
            .with_rotation(Quat::from_rotation_y(yaw))
            .with_scale(Vec3::splat(h / TREE_MODEL_HEIGHT));
        let [seen, shadow] = &leafy[kind * SHAPES + shape];
        commands.spawn((
            Mesh3d(seen.clone()),
            MeshMaterial3d(leafy_mat.clone()),
            place,
            near_range.clone(),
            NotShadowCaster,
        ));
        commands.spawn((
            Mesh3d(shadow.clone()),
            MeshMaterial3d(shadow_mat.clone()),
            place,
            near_range.clone(),
            RenderLayers::layer(SHADOW_LAYER),
        ));
        commands.spawn((
            Mesh3d(closed[kind].clone()),
            MeshMaterial3d(closed_mat.clone()),
            place,
            beyond_range.clone(),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh_data::test_util::assert_valid;

    #[test]
    fn far_trees_have_the_size_of_near_ones() {
        for kind in 0..TREE_KINDS {
            let far = far_tree_data(&[0.0, 0.0, 0.2, TREE_MODEL_HEIGHT, kind as f32]);
            assert_valid(&far, "far tree");
            assert!(far.triangle_count() <= 8);
            let ((lo, hi), (near_lo, near_hi)) = (far.bounds(), tree_data(kind).bounds());
            assert!(
                (hi.y - near_hi.y).abs() < 0.1,
                "kind {kind}: {hi} {near_hi}"
            );
            assert!((hi.x - lo.x) / (near_hi.x - near_lo.x) > 0.8);
            assert_eq!(far.colors[0], *tree_data(kind).colors.last().unwrap());
        }
    }

    #[test]
    fn closed_trees_are_valid() {
        for k in 0..TREE_KINDS {
            let t = tree_data(k);
            assert_valid(&t, "tree");
            let (lo, hi) = t.bounds();
            assert!(
                hi.y > 8.0 && hi.y <= TREE_MODEL_HEIGHT + 0.5 && lo.y > -0.5,
                "kind {k}"
            );
        }
    }

    #[test]
    fn leafy_trees_stay_within_the_room_that_trees_have() {
        for kind in 0..TREE_KINDS {
            for shape in 0..SHAPES {
                let [m, shadow] = leafy_tree_data(kind, shape);
                let ((lo, hi), (low, high)) = (m.bounds(), shadow.bounds());
                assert!(low.cmpge(lo - 1e-3).all() && high.cmple(hi + 1e-3).all());
                // `tree_hides` counts on nothing but the trunk being below this.
                let crown = crown_start(kind) * TREE_MODEL_HEIGHT - 1e-3;
                let branches = m.positions.iter().chain(&shadow.positions);
                assert!(
                    branches
                        .filter(|p| p[0].hypot(p[2]) > 0.3)
                        .all(|p| p[1] >= crown),
                    "{kind} {shape}"
                );
                assert!(high.y > 8.5 && shadow.triangle_count() < 700);
                let count = m.positions.len();
                assert!(m.normals.len() == count && m.colors.len() == count);
                assert!(m.indices.iter().all(|&i| (i as usize) < count));
                for (p, n) in m.positions.iter().zip(&m.normals) {
                    let p = Vec3::from_array(*p);
                    assert!((Vec3::from_array(*n).length() - 1.0).abs() < 1e-3);
                    assert!(p.xz().length() < TREE_SPREAD * TREE_MODEL_HEIGHT, "{p}");
                    assert!((-0.7..=TREE_MODEL_HEIGHT).contains(&p.y), "{p}");
                }
                assert!(hi.y > 9.0 && hi.x - lo.x > 5.0, "{kind} {shape}: {lo} {hi}");
                assert!(m.triangle_count() < 400);
            }
        }
    }

    #[test]
    fn leaves_are_only_brighter_to_make_up_for_shadows() {
        let mut app = App::new();
        app.init_resource::<Assets<StandardMaterial>>()
            .add_systems(Update, shade_leaves);
        let mut materials = app.world_mut().resource_mut::<Assets<StandardMaterial>>();
        let leafy = materials.add(StandardMaterial::default());
        app.insert_resource(LeafyMaterial(leafy.clone()));
        let sun = app.world_mut().spawn(DirectionalLight::default()).id();
        for (shadows, light) in [(true, 1.0), (false, 1.0 / SELF_SHADE), (true, 1.0)] {
            let mut sun = app.world_mut().get_mut::<DirectionalLight>(sun).unwrap();
            sun.shadow_maps_enabled = shadows;
            app.update();
            let materials = app.world().resource::<Assets<StandardMaterial>>();
            let colour = materials.get(&leafy).unwrap().base_color.to_linear();
            assert!((colour.green - light).abs() < 1e-5, "{shadows}: {colour:?}");
        }
    }

    #[test]
    fn leaves_cover_as_much_in_every_smaller_version() {
        let pixels = leaf_pixels();
        let image = cut_out_image(pixels.clone(), SIDE);
        let data = image.data.unwrap();
        let share = |level: &[u8]| {
            let seen = level.chunks(4).filter(|p| p[3] >= 128).count();
            seen as f32 / (level.len() / 4) as f32
        };
        let (mut start, mut size) = (0, SIDE);
        let full = share(&data[..SIDE * SIDE * 4]);
        assert!((0.4..0.85).contains(&full), "{full}");
        // Below this the parts run into each other, and no tree is seen that small.
        while size >= 32 {
            let level = &data[start..start + size * size * 4];
            assert!((share(level) - full).abs() < 0.02, "{size}: {full}");
            (start, size) = (start + level.len(), size / 2);
        }
        let seen: Vec<_> = pixels.iter().filter(|p| p.w > 0.5).collect();
        let mean = seen.iter().map(|p| p.x).sum::<f32>() / seen.len() as f32;
        assert!((mean - LEAF_SHADE).abs() < 0.06, "{mean}");
    }
}
