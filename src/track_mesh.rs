//! Procedural railway geometry (ballast, sleepers, rails) swept along a [`Track`].
//! Units are metres, Y is up.

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::track::Track;

pub const GAUGE: f32 = 1.435;
const BALLAST_TOP: f32 = 0.30;
const BALLAST_BASE: f32 = -0.05;
const SLEEPER_HEIGHT: f32 = 0.20;
const SLEEPER_WIDTH: f32 = 2.6;
const SLEEPER_LENGTH: f32 = 0.25;
const SLEEPER_SPACING: f32 = 0.6;
const RING_STEP: f32 = 0.5;
const TEXTURE_TILE: f32 = 2.0;

/// CPU-side mesh data, kept separate from `Mesh` so it can be unit tested.
#[derive(Default, Debug)]
pub struct MeshData {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

impl MeshData {
    fn push_vertex(&mut self, p: Vec3, n: Vec3, uv: Vec2) -> u32 {
        self.positions.push(p.to_array());
        self.normals.push(n.to_array());
        self.uvs.push(uv.to_array());
        (self.positions.len() - 1) as u32
    }

    /// Adds a quad given corners in any winding; winding is fixed to face `normal`.
    fn push_quad(&mut self, c: [Vec3; 4], normal: Vec3) {
        let geometric = (c[1] - c[0]).cross(c[2] - c[0]);
        let c = if geometric.dot(normal) >= 0.0 {
            c
        } else {
            [c[0], c[3], c[2], c[1]]
        };
        let uvs = [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y];
        let i: Vec<u32> = (0..4)
            .map(|k| self.push_vertex(c[k], normal, uvs[k]))
            .collect();
        self.indices
            .extend_from_slice(&[i[0], i[1], i[2], i[0], i[2], i[3]]);
    }

    fn append(&mut self, other: MeshData) {
        let base = self.positions.len() as u32;
        self.positions.extend(other.positions);
        self.normals.extend(other.normals);
        self.uvs.extend(other.uvs);
        self.indices
            .extend(other.indices.into_iter().map(|i| i + base));
    }

    #[cfg(test)]
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn into_mesh(self) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs)
        .with_inserted_indices(Indices::U32(self.indices))
    }
}

/// Number of extrusion rings (excluding the duplicated closing ring) and their spacing.
fn ring_layout(track: &Track, step: f32) -> (usize, f32) {
    let n = (track.length() / step).ceil().max(3.0) as usize;
    (n, track.length() / n as f32)
}

/// Sweeps a closed counter-clockwise 2D profile (x = right, y = up) along the loop.
/// Rings `0..=n` are generated; ring `n` duplicates ring `0` so UVs stay continuous.
fn extrude(profile: &[Vec2], track: &Track, step: f32) -> MeshData {
    let edges = profile.len();
    let (n, ds) = ring_layout(track, step);
    let mut mesh = MeshData::default();

    for ring in 0..=n {
        let s = ring as f32 * ds;
        let p = track.position(s);
        let r = track.right(s);
        let to_world = |v: Vec2| p + r * v.x + Vec3::Y * v.y;
        for e in 0..edges {
            let (a, b) = (profile[e], profile[(e + 1) % edges]);
            let d = (b - a).normalize();
            let n2 = Vec2::new(d.y, -d.x); // outward for CCW profiles
            let normal = r * n2.x + Vec3::Y * n2.y;
            let v = s / TEXTURE_TILE;
            mesh.push_vertex(to_world(a), normal, Vec2::new(a.x / TEXTURE_TILE, v));
            mesh.push_vertex(to_world(b), normal, Vec2::new(b.x / TEXTURE_TILE, v));
        }
    }

    let ring_verts = (edges * 2) as u32;
    for ring in 0..n as u32 {
        for e in 0..edges as u32 {
            let a0 = ring * ring_verts + e * 2;
            let b0 = a0 + 1;
            let a1 = a0 + ring_verts;
            let b1 = b0 + ring_verts;
            mesh.indices.extend_from_slice(&[a0, a1, b1, a0, b1, b0]);
        }
    }
    mesh
}

pub fn ballast_data(track: &Track) -> MeshData {
    let profile = [
        Vec2::new(-1.8, BALLAST_BASE),
        Vec2::new(1.8, BALLAST_BASE),
        Vec2::new(1.2, BALLAST_TOP),
        Vec2::new(-1.2, BALLAST_TOP),
    ];
    extrude(&profile, track, RING_STEP)
}

/// Simplified I-beam rail profile, symmetric about x = 0, base at y = 0.
fn rail_profile(x_offset: f32, y_offset: f32) -> Vec<Vec2> {
    [
        (-0.075, 0.0),
        (0.075, 0.0),
        (0.075, 0.02),
        (0.01, 0.03),
        (0.01, 0.13),
        (0.035, 0.13),
        (0.035, 0.17),
        (-0.035, 0.17),
        (-0.035, 0.13),
        (-0.01, 0.13),
        (-0.01, 0.03),
        (-0.075, 0.02),
    ]
    .iter()
    .map(|&(x, y)| Vec2::new(x + x_offset, y + y_offset))
    .collect()
}

/// Returns (left rail, right rail) relative to the direction of travel.
pub fn rails_data(track: &Track) -> (MeshData, MeshData) {
    let y = BALLAST_TOP + SLEEPER_HEIGHT;
    let half = GAUGE / 2.0;
    (
        extrude(&rail_profile(-half, y), track, RING_STEP),
        extrude(&rail_profile(half, y), track, RING_STEP),
    )
}

/// All sleepers merged into one mesh. Returns the mesh data and sleeper count.
pub fn sleepers_data(track: &Track) -> (MeshData, usize) {
    let count = (track.length() / SLEEPER_SPACING).round().max(1.0) as usize;
    let spacing = track.length() / count as f32;
    let mut mesh = MeshData::default();
    let (hw, hh, hl) = (
        SLEEPER_WIDTH / 2.0,
        SLEEPER_HEIGHT / 2.0,
        SLEEPER_LENGTH / 2.0,
    );

    for i in 0..count {
        let s = i as f32 * spacing;
        let t = track.tangent(s);
        let r = track.right(s);
        let centre = track.position(s) + Vec3::Y * (BALLAST_TOP + hh);
        let corner = |sx: f32, sy: f32, sz: f32| {
            centre + r * (sx * hw) + Vec3::Y * (sy * hh) + t * (sz * hl)
        };
        let faces: [([Vec3; 4], Vec3); 6] = [
            (
                [
                    corner(-1., 1., -1.),
                    corner(1., 1., -1.),
                    corner(1., 1., 1.),
                    corner(-1., 1., 1.),
                ],
                Vec3::Y,
            ),
            (
                [
                    corner(-1., -1., -1.),
                    corner(1., -1., -1.),
                    corner(1., -1., 1.),
                    corner(-1., -1., 1.),
                ],
                -Vec3::Y,
            ),
            (
                [
                    corner(1., -1., -1.),
                    corner(1., 1., -1.),
                    corner(1., 1., 1.),
                    corner(1., -1., 1.),
                ],
                r,
            ),
            (
                [
                    corner(-1., -1., -1.),
                    corner(-1., 1., -1.),
                    corner(-1., 1., 1.),
                    corner(-1., -1., 1.),
                ],
                -r,
            ),
            (
                [
                    corner(-1., -1., 1.),
                    corner(1., -1., 1.),
                    corner(1., 1., 1.),
                    corner(-1., 1., 1.),
                ],
                t,
            ),
            (
                [
                    corner(-1., -1., -1.),
                    corner(1., -1., -1.),
                    corner(1., 1., -1.),
                    corner(-1., 1., -1.),
                ],
                -t,
            ),
        ];
        for (corners, normal) in faces {
            mesh.push_quad(corners, normal);
        }
    }
    (mesh, count)
}

/// Tileable greyscale noise used as the ballast colour texture.
fn ballast_texture() -> Image {
    const SIZE: u32 = 256;
    const CELL: u32 = 8;
    let hash = |x: u32, y: u32, seed: u32| -> f32 {
        let mut h = x.wrapping_mul(374_761_393)
            ^ y.wrapping_mul(668_265_263)
            ^ seed.wrapping_mul(2_246_822_519);
        h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
        ((h ^ (h >> 16)) & 0xffff) as f32 / 65535.0
    };
    let mut data = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let fine = hash(x, y, 1);
            let coarse = hash(x / CELL, y / CELL, 2); // wraps cleanly: SIZE % CELL == 0
            let v = 0.55 + 0.25 * fine + 0.20 * coarse - 0.1;
            let b = (v.clamp(0.0, 1.0) * 255.0) as u8;
            data.extend_from_slice(&[b, b, b, 255]);
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        ..ImageSamplerDescriptor::linear()
    });
    image
}

pub fn spawn_track(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    track: &Track,
) {
    let ballast_mat = materials.add(StandardMaterial {
        base_color: Color::srgb(0.75, 0.73, 0.70),
        base_color_texture: Some(images.add(ballast_texture())),
        perceptual_roughness: 0.95,
        ..default()
    });
    let sleeper_mat = materials.add(StandardMaterial {
        base_color: Color::srgb(0.30, 0.20, 0.13),
        perceptual_roughness: 0.9,
        ..default()
    });
    let rail_mat = materials.add(StandardMaterial {
        base_color: Color::srgb(0.35, 0.36, 0.38),
        metallic: 0.9,
        perceptual_roughness: 0.35,
        ..default()
    });

    commands.spawn((
        Mesh3d(meshes.add(ballast_data(track).into_mesh())),
        MeshMaterial3d(ballast_mat),
    ));

    let (sleepers, _) = sleepers_data(track);
    commands.spawn((
        Mesh3d(meshes.add(sleepers.into_mesh())),
        MeshMaterial3d(sleeper_mat),
    ));

    let (mut rails, right) = rails_data(track);
    rails.append(right);
    commands.spawn((
        Mesh3d(meshes.add(rails.into_mesh())),
        MeshMaterial3d(rail_mat),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring_centroid(m: &MeshData, ring: usize, verts_per_ring: usize) -> Vec3 {
        let slice = &m.positions[ring * verts_per_ring..(ring + 1) * verts_per_ring];
        slice.iter().map(|p| Vec3::from_array(*p)).sum::<Vec3>() / verts_per_ring as f32
    }

    #[test]
    fn extrude_indices_and_counts() {
        let track = Track::demo_loop();
        let m = ballast_data(&track);
        let (n, _) = ring_layout(&track, RING_STEP);
        assert_eq!(m.positions.len(), (n + 1) * 4 * 2);
        assert_eq!(m.triangle_count(), n * 4 * 2);
        assert!(m.indices.iter().all(|&i| (i as usize) < m.positions.len()));
    }

    #[test]
    fn winding_matches_normals_everywhere() {
        let track = Track::demo_loop();
        let (sleepers, _) = sleepers_data(&track);
        let (l, r) = rails_data(&track);
        for m in [ballast_data(&track), sleepers, l, r] {
            for tri in m.indices.chunks(3) {
                let p: Vec<Vec3> = tri
                    .iter()
                    .map(|&i| Vec3::from_array(m.positions[i as usize]))
                    .collect();
                let n = Vec3::from_array(m.normals[tri[0] as usize]);
                let g = (p[1] - p[0]).cross(p[2] - p[0]);
                assert!(g.dot(n) > 0.0, "triangle faces inward");
            }
        }
    }

    #[test]
    fn normals_are_unit_length() {
        let track = Track::demo_loop();
        let (sleepers, _) = sleepers_data(&track);
        for m in [ballast_data(&track), sleepers] {
            assert!(
                m.normals
                    .iter()
                    .all(|n| (Vec3::from_array(*n).length() - 1.0).abs() < 1e-3)
            );
        }
    }

    #[test]
    fn closing_ring_matches_first_ring() {
        let track = Track::demo_loop();
        let m = ballast_data(&track);
        let (n, _) = ring_layout(&track, RING_STEP);
        let vpr = 4 * 2;
        for k in 0..vpr {
            let a = Vec3::from_array(m.positions[k]);
            let b = Vec3::from_array(m.positions[n * vpr + k]);
            assert!(a.distance(b) < 1e-3, "seam gap {}", a.distance(b));
        }
    }

    #[test]
    fn rail_gauge_is_1435_mm_including_curves() {
        let track = Track::demo_loop();
        let (l, r) = rails_data(&track);
        let vpr = 12 * 2;
        let (n, _) = ring_layout(&track, RING_STEP);
        for ring in (0..n).step_by(37) {
            let gauge = ring_centroid(&l, ring, vpr).distance(ring_centroid(&r, ring, vpr));
            assert!(
                (gauge - GAUGE).abs() < 0.001,
                "gauge {gauge} at ring {ring}"
            );
        }
    }

    #[test]
    fn sleepers_are_evenly_spaced() {
        let track = Track::demo_loop();
        let (m, count) = sleepers_data(&track);
        assert_eq!(count, (track.length() / SLEEPER_SPACING).round() as usize);
        let vps = 6 * 4;
        let centre = |k: usize| ring_centroid(&m, k % count, vps);
        for k in (0..count).step_by(11) {
            let d = centre(k).distance(centre(k + 1));
            assert!((d - SLEEPER_SPACING).abs() < 0.02, "spacing {d} at {k}");
        }
    }
}
