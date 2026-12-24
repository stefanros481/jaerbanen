//! CPU-side mesh construction helpers shared by the track and train builders.
//! Keeping geometry as plain data (not `Mesh`) lets it be unit tested without a GPU.

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

#[derive(Clone, Default, Debug)]
pub struct MeshData {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    /// Optional per-vertex linear RGBA colours; either empty or one per position.
    pub colors: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
}

/// Deterministic hash of two integers and a seed to `[0, 1]`.
pub fn hash01(x: u32, y: u32, seed: u32) -> f32 {
    let mut h = x.wrapping_mul(374_761_393)
        ^ y.wrapping_mul(668_265_263)
        ^ seed.wrapping_mul(2_246_822_519);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xffff) as f32 / 65535.0
}

impl MeshData {
    /// Cuts the mesh into square cells of the ground, by the first corner of each triangle,
    /// so that what is out of view is not drawn.
    pub fn split(&self, cell: f32) -> Vec<MeshData> {
        let mut parts: Vec<MeshData> = Vec::new();
        let mut cells: HashMap<(i32, i32), usize> = HashMap::new();
        // Where each vertex went last: in which part, and as which vertex.
        let mut moved = vec![(usize::MAX, 0); self.positions.len()];
        for t in self.indices.as_chunks::<3>().0 {
            let [x, _, z] = self.positions[t[0] as usize];
            let key = ((x / cell).floor() as i32, (z / cell).floor() as i32);
            let k = *cells.entry(key).or_insert_with(|| {
                parts.push(MeshData::default());
                parts.len() - 1
            });
            let part = &mut parts[k];
            for &i in t {
                let i = i as usize;
                if moved[i].0 != k {
                    moved[i] = (k, part.positions.len() as u32);
                    part.positions.push(self.positions[i]);
                    part.normals.push(self.normals[i]);
                    part.uvs.extend(self.uvs.get(i));
                    part.colors.extend(self.colors.get(i));
                }
                part.indices.push(moved[i].1);
            }
        }
        parts
    }

    pub fn push_vertex(&mut self, p: Vec3, n: Vec3, uv: Vec2) -> u32 {
        self.positions.push(p.to_array());
        self.normals.push(n.to_array());
        self.uvs.push(uv.to_array());
        (self.positions.len() - 1) as u32
    }

    /// Adds a triangle of existing vertices, flipping the winding if needed so it faces `outward`.
    pub fn tri(&mut self, i0: u32, i1: u32, i2: u32, outward: Vec3) {
        let p = |i: u32| Vec3::from_array(self.positions[i as usize]);
        let geometric = (p(i1) - p(i0)).cross(p(i2) - p(i0));
        if geometric.dot(outward) >= 0.0 {
            self.indices.extend_from_slice(&[i0, i1, i2]);
        } else {
            self.indices.extend_from_slice(&[i0, i2, i1]);
        }
    }

    /// Adds a quad given corners in any winding; winding is fixed to face `normal`.
    pub fn push_quad(&mut self, c: [Vec3; 4], normal: Vec3) {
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

    /// Like `append`, for parts that get their colour from a later `fill_color`.
    pub fn append_uncoloured(&mut self, other: MeshData) {
        let colors = std::mem::take(&mut self.colors);
        self.append(other);
        self.colors = colors;
    }

    pub fn append(&mut self, other: MeshData) {
        let base = self.positions.len() as u32;
        if base > 0 && !other.positions.is_empty() {
            assert_eq!(
                self.colors.is_empty(),
                other.colors.is_empty(),
                "append: both meshes need vertex colours or neither"
            );
        }
        self.positions.extend(other.positions);
        self.normals.extend(other.normals);
        self.uvs.extend(other.uvs);
        self.colors.extend(other.colors);
        self.indices
            .extend(other.indices.into_iter().map(|i| i + base));
    }

    #[cfg(test)]
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Axis-aligned bounds `(min, max)`; both zero for an empty mesh.
    #[cfg(test)]
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let mut it = self.positions.iter().map(|p| Vec3::from_array(*p));
        let Some(first) = it.next() else {
            return (Vec3::ZERO, Vec3::ZERO);
        };
        it.fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p)))
    }

    pub fn into_mesh(self) -> Mesh {
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs);
        if !self.colors.is_empty() {
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, self.colors);
        }
        mesh.with_inserted_indices(Indices::U32(self.indices))
    }

    /// The triangles that have a corner within `radius` of `p`, seen from above. Only for looking
    /// at them with [`MeshData::crosses`]: normals and the like are left out.
    pub fn near(&self, p: Vec3, radius: f32) -> Self {
        let mut near = Self::default();
        for t in self.indices.chunks(3) {
            let corners = [0, 1, 2].map(|i| self.positions[t[i] as usize]);
            let is_near = |c: &[f32; 3]| Vec3::from_array(*c).xz().distance(p.xz()) < radius;
            if corners.iter().any(is_near) {
                let first = near.positions.len() as u32;
                near.positions.extend(corners);
                near.indices.extend([first, first + 1, first + 2]);
            }
        }
        near
    }

    /// Whether one of the triangles lies between `a` and `b`.
    pub fn crosses(&self, a: Vec3, b: Vec3) -> bool {
        self.indices.chunks(3).any(|t| {
            let p = |i: usize| Vec3::from_array(self.positions[t[i] as usize]);
            // Moeller-Trumbore, along the line from `a` to `b`.
            let (e1, e2, d) = (p(1) - p(0), p(2) - p(0), b - a);
            let h = d.cross(e2);
            let det = e1.dot(h);
            if det.abs() < 1e-9 {
                return false;
            }
            let from = a - p(0);
            let q = from.cross(e1);
            let (u, v, along) = (from.dot(h) / det, d.dot(q) / det, e2.dot(q) / det);
            u >= 0.0 && v >= 0.0 && u + v <= 1.0 && (0.0..0.999).contains(&along)
        })
    }

    /// Paints every vertex added so far that has no colour yet with `c` (linear RGBA).
    pub fn fill_color(&mut self, c: [f32; 4]) {
        self.colors.resize(self.positions.len(), c);
    }

    /// Box with orthonormal `axes` and per-axis half extents.
    pub fn push_oriented_box(&mut self, centre: Vec3, axes: [Vec3; 3], half: Vec3) {
        for i in 0..3 {
            let (j, k) = ((i + 1) % 3, (i + 2) % 3);
            for sign in [-1.0_f32, 1.0] {
                let n = axes[i] * sign;
                let c0 = centre + n * half[i];
                let a = axes[j] * half[j];
                let b = axes[k] * half[k];
                self.push_quad([c0 - a - b, c0 + a - b, c0 + a + b, c0 - a + b], n);
            }
        }
    }

    /// Axis-aligned box between two corners.
    pub fn push_aabb(&mut self, min: Vec3, max: Vec3) {
        self.push_oriented_box(
            (min + max) / 2.0,
            [Vec3::X, Vec3::Y, Vec3::Z],
            (max - min) / 2.0,
        );
    }

    /// Thin box running from `a` to `b` with a `width` x `depth` cross-section
    /// (width is horizontal where possible).
    pub fn push_beam(&mut self, a: Vec3, b: Vec3, width: f32, depth: f32) {
        let d = b - a;
        let len = d.length();
        let z = d / len;
        let hint = if z.dot(Vec3::Y).abs() > 0.99 {
            Vec3::X
        } else {
            Vec3::Y
        };
        let x = hint.cross(z).normalize();
        let y = z.cross(x);
        self.push_oriented_box(
            (a + b) / 2.0,
            [x, y, z],
            Vec3::new(width / 2.0, depth / 2.0, len / 2.0),
        );
    }

    /// Extrudes a **convex** 2D `profile` (mapped into 3D by axes `u`, `v`) along `along`,
    /// from `w_min` to `w_max`. Side faces are flat shaded; caps are fan triangulated.
    pub fn push_prism(
        &mut self,
        profile: &[Vec2],
        u: Vec3,
        v: Vec3,
        along: Vec3,
        w_min: f32,
        w_max: f32,
    ) {
        let n = profile.len();
        let centroid = profile.iter().copied().sum::<Vec2>() / n as f32;
        let map = |q: Vec2, w: f32| u * q.x + v * q.y + along * w;

        for e in 0..n {
            let (a, b) = (profile[e], profile[(e + 1) % n]);
            let d = (b - a).normalize();
            let mut n2 = Vec2::new(d.y, -d.x);
            if n2.dot((a + b) * 0.5 - centroid) < 0.0 {
                n2 = -n2;
            }
            let normal = u * n2.x + v * n2.y;
            self.push_quad(
                [map(a, w_min), map(b, w_min), map(b, w_max), map(a, w_max)],
                normal,
            );
        }

        for (w, sign) in [(w_min, -1.0_f32), (w_max, 1.0)] {
            let normal = along * sign;
            let base = self.positions.len() as u32;
            for &q in profile {
                self.push_vertex(map(q, w), normal, q);
            }
            for i in 1..(n as u32 - 1) {
                self.tri(base, base + i, base + i + 1, normal);
            }
        }
    }

    /// Cylinder along `axis` with smooth side normals and flat caps.
    pub fn push_cylinder(
        &mut self,
        centre: Vec3,
        axis: Vec3,
        radius: f32,
        length: f32,
        segments: u32,
    ) {
        let axis = axis.normalize();
        let helper = if axis.dot(Vec3::Y).abs() < 0.9 {
            Vec3::Y
        } else {
            Vec3::X
        };
        let u = axis.cross(helper).normalize();
        let v = axis.cross(u);
        let half = length / 2.0;
        let radial = |i: u32| {
            let a = std::f32::consts::TAU * i as f32 / segments as f32;
            u * a.cos() + v * a.sin()
        };

        let base = self.positions.len() as u32;
        for i in 0..=segments {
            let n = radial(i);
            for (k, off) in [-half, half].into_iter().enumerate() {
                self.push_vertex(
                    centre + n * radius + axis * off,
                    n,
                    Vec2::new(i as f32 / segments as f32, k as f32),
                );
            }
        }
        for i in 0..segments {
            let a0 = base + 2 * i;
            let outward = radial(i) + radial(i + 1);
            self.tri(a0, a0 + 2, a0 + 3, outward);
            self.tri(a0, a0 + 3, a0 + 1, outward);
        }

        for (off, sign) in [(-half, -1.0_f32), (half, 1.0)] {
            let normal = axis * sign;
            let c = self.push_vertex(centre + axis * off, normal, Vec2::splat(0.5));
            let ring = self.positions.len() as u32;
            for i in 0..segments {
                self.push_vertex(
                    centre + radial(i) * radius + axis * off,
                    normal,
                    Vec2::splat(0.5),
                );
            }
            for i in 0..segments {
                self.tri(c, ring + i, ring + (i + 1) % segments, normal);
            }
        }
    }
}

#[cfg(test)]
pub mod test_util {
    use super::*;

    /// Asserts every triangle faces the same way as its stored normal and
    /// every normal is unit length.
    pub fn assert_valid(m: &MeshData, what: &str) {
        assert!(!m.indices.is_empty(), "{what}: empty mesh");
        assert_eq!(m.indices.len() % 3, 0, "{what}: bad index count");
        assert!(
            m.indices.iter().all(|&i| (i as usize) < m.positions.len()),
            "{what}: index out of range"
        );
        for n in &m.normals {
            let l = Vec3::from_array(*n).length();
            assert!((l - 1.0).abs() < 1e-3, "{what}: non-unit normal {l}");
        }
        for tri in m.indices.chunks(3) {
            let p: Vec<Vec3> = tri
                .iter()
                .map(|&i| Vec3::from_array(m.positions[i as usize]))
                .collect();
            let n = Vec3::from_array(m.normals[tri[0] as usize]);
            let g = (p[1] - p[0]).cross(p[2] - p[0]);
            assert!(g.dot(n) > 0.0, "{what}: triangle faces inward");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_util::assert_valid;
    use super::*;

    #[test]
    fn aabb_is_valid_and_has_right_bounds() {
        let mut m = MeshData::default();
        m.push_aabb(Vec3::new(-1.0, 0.0, -2.0), Vec3::new(1.0, 3.0, 2.0));
        assert_valid(&m, "aabb");
        assert_eq!(m.triangle_count(), 12);
        let (lo, hi) = m.bounds();
        assert!(lo.distance(Vec3::new(-1.0, 0.0, -2.0)) < 1e-5);
        assert!(hi.distance(Vec3::new(1.0, 3.0, 2.0)) < 1e-5);
    }

    #[test]
    fn rotated_box_and_beam_are_valid() {
        let mut m = MeshData::default();
        m.push_beam(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 2.0),
            0.1,
            0.05,
        );
        m.push_beam(Vec3::ZERO, Vec3::Y * 2.0, 0.1, 0.1); // vertical beam
        assert_valid(&m, "beams");
        // Beam length: bounds span of the first beam's far end.
        let (_, hi) = m.bounds();
        assert!(hi.y >= 2.0 - 1e-4);
    }

    #[test]
    fn prism_is_valid_for_both_profile_orientations() {
        let ccw = [
            Vec2::new(-2.0, 0.0),
            Vec2::new(2.0, 0.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(-1.0, 1.0),
        ];
        let cw: Vec<Vec2> = ccw.iter().rev().copied().collect();
        for (name, profile) in [("ccw", ccw.to_vec()), ("cw", cw)] {
            let mut m = MeshData::default();
            m.push_prism(&profile, Vec3::Z, Vec3::Y, Vec3::X, -1.5, 1.5);
            assert_valid(&m, name);
            // 4 side quads (8 tris) + 2 caps of 2 tris each.
            assert_eq!(m.triangle_count(), 12);
            let (lo, hi) = m.bounds();
            assert!((hi.x - lo.x - 3.0).abs() < 1e-5);
        }
    }

    #[test]
    fn cylinder_is_valid_with_correct_radius_and_length() {
        let mut m = MeshData::default();
        m.push_cylinder(Vec3::new(0.0, 1.0, 0.0), Vec3::X, 0.5, 2.0, 24);
        assert_valid(&m, "cylinder");
        for p in &m.positions {
            let p = Vec3::from_array(*p);
            let radial = Vec2::new(p.y - 1.0, p.z).length();
            assert!(radial <= 0.5 + 1e-4);
            assert!(p.x.abs() <= 1.0 + 1e-5);
        }
        let (lo, hi) = m.bounds();
        assert!((hi.x - lo.x - 2.0).abs() < 1e-5);
        assert!((hi.y - lo.y - 1.0).abs() < 1e-2);
    }

    #[test]
    fn append_offsets_indices() {
        let mut a = MeshData::default();
        a.push_aabb(Vec3::ZERO, Vec3::ONE);
        let n = a.positions.len();
        let mut b = MeshData::default();
        b.push_aabb(Vec3::ZERO, Vec3::ONE);
        a.append(b);
        assert_eq!(a.positions.len(), n * 2);
        assert!(a.indices.iter().all(|&i| (i as usize) < a.positions.len()));
        assert_valid(&a, "appended");
    }
}
