//! Terrain heightmap from `terrain.bin` / `terrain.json`, height queries and chunked meshes.

use std::path::Path;

use bevy::prelude::*;
use serde::Deserialize;

use crate::ground_textures::{GroundMaterial, ground_material};
use crate::mesh_data::{MeshData, hash01};
use crate::rain::{Soaks, WET_GROUND};
use crate::track::Track;

/// Cells per side of one terrain mesh chunk.
const CHUNK_CELLS: usize = 64;
/// Chunks further from the line than this are drawn with fewer triangles (m). Roads and
/// buildings, which would show the difference, end 600 m from it.
const DETAIL_DISTANCE: f32 = 700.0;
/// Cells per side of the triangles in those chunks.
const COARSE: usize = 4;
/// How far the edges of those chunks reach down, to close gaps to finer neighbours (m).
const SKIRT: f32 = 6.0;

#[derive(Deserialize)]
struct TerrainMeta {
    cols: usize,
    rows: usize,
    cell: f32,
    x0: f32,
    z0: f32,
    offset: f32,
    scale: f32,
}

/// Heights on a regular grid: sample (r, c) sits at x = x0 + c * cell, z = z0 + r * cell.
#[derive(Resource, Debug, Clone)]
pub struct Terrain {
    pub cols: usize,
    pub rows: usize,
    pub cell: f32,
    pub x0: f32,
    pub z0: f32,
    heights: Vec<f32>,
}

impl Terrain {
    pub fn new(cols: usize, rows: usize, cell: f32, x0: f32, z0: f32, heights: Vec<f32>) -> Self {
        assert!(cols >= 2 && rows >= 2 && heights.len() == cols * rows);
        Self {
            cols,
            rows,
            cell,
            x0,
            z0,
            heights,
        }
    }

    pub fn load(dir: &Path) -> Result<Self, String> {
        let meta_path = dir.join("terrain.json");
        let meta: TerrainMeta = serde_json::from_str(
            &std::fs::read_to_string(&meta_path)
                .map_err(|e| format!("{}: {e}", meta_path.display()))?,
        )
        .map_err(|e| format!("terrain.json: {e}"))?;
        let bin_path = dir.join("terrain.bin");
        let bytes = std::fs::read(&bin_path).map_err(|e| format!("{}: {e}", bin_path.display()))?;
        if bytes.len() != meta.cols * meta.rows * 2 {
            return Err(format!(
                "terrain.bin has {} bytes, expected {}",
                bytes.len(),
                meta.cols * meta.rows * 2
            ));
        }
        let heights = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes(*b) as f32 * meta.scale + meta.offset)
            .collect();
        Ok(Self::new(
            meta.cols, meta.rows, meta.cell, meta.x0, meta.z0, heights,
        ))
    }

    fn at(&self, r: usize, c: usize) -> f32 {
        self.heights[r * self.cols + c]
    }

    /// Height of the drawn surface at world (x, z), i.e. on the triangles that
    /// [`Terrain::chunk_data`] makes; clamped to the edge outside the grid.
    pub fn height_at(&self, x: f32, z: f32) -> f32 {
        let fc = ((x - self.x0) / self.cell).clamp(0.0, (self.cols - 1) as f32 - 1e-4);
        let fr = ((z - self.z0) / self.cell).clamp(0.0, (self.rows - 1) as f32 - 1e-4);
        let (c, r) = (fc as usize, fr as usize);
        let (tc, tr) = (fc - c as f32, fr - r as f32);
        // Each cell is split along the diagonal from (r, c + 1) to (r + 1, c).
        let (b, d) = (self.at(r, c + 1), self.at(r + 1, c));
        if tc + tr <= 1.0 {
            let a = self.at(r, c);
            a + (b - a) * tc + (d - a) * tr
        } else {
            let e = self.at(r + 1, c + 1);
            e + (d - e) * (1.0 - tc) + (b - e) * (1.0 - tr)
        }
    }

    /// World-space corners of the grid: (min x, min z), (max x, max z).
    pub fn extent(&self) -> (Vec2, Vec2) {
        let min = Vec2::new(self.x0, self.z0);
        let max = min + Vec2::new((self.cols - 1) as f32, (self.rows - 1) as f32) * self.cell;
        (min, max)
    }

    fn normal(&self, r: usize, c: usize) -> Vec3 {
        let h = |r: isize, c: isize| {
            self.at(
                r.clamp(0, self.rows as isize - 1) as usize,
                c.clamp(0, self.cols as isize - 1) as usize,
            )
        };
        let (r, c) = (r as isize, c as isize);
        let dx = (h(r, c + 1) - h(r, c - 1)) / (2.0 * self.cell);
        let dz = (h(r + 1, c) - h(r - 1, c)) / (2.0 * self.cell);
        Vec3::new(-dx, 1.0, -dz).normalize()
    }

    /// The corners of the chunk of cells starting at (r0, c0), as rows and columns.
    fn chunk_end(&self, r0: usize, c0: usize) -> (usize, usize) {
        let end = |from: usize, n: usize| (from + CHUNK_CELLS).min(n - 1);
        (end(r0, self.rows), end(c0, self.cols))
    }

    /// Mesh of the cells starting at (r0, c0), up to `CHUNK_CELLS` per side, with
    /// vertex colours from height and slope. Each quad covers `step` cells per side.
    pub fn chunk_data(&self, r0: usize, c0: usize, step: usize) -> MeshData {
        let (r1, c1) = self.chunk_end(r0, c0);
        let places = |from: usize, to: usize| (from..to).step_by(step).chain([to]);
        let (h, w) = (places(r0, r1).count() as u32, places(c0, c1).count() as u32);
        let mut mesh = MeshData::default();
        for r in places(r0, r1) {
            for c in places(c0, c1) {
                let p = Vec3::new(
                    self.x0 + c as f32 * self.cell,
                    self.at(r, c),
                    self.z0 + r as f32 * self.cell,
                );
                let n = self.normal(r, c);
                mesh.push_vertex(p, n, Vec2::new(p.x, p.z) / 8.0);
                mesh.colors
                    .push(ground_colour(p.y, n.y, hash01(c as u32, r as u32, 11)));
            }
        }
        for r in 0..h - 1 {
            for c in 0..w - 1 {
                let a = r * w + c;
                let (b, d, e) = (a + 1, a + w, a + w + 1);
                // Counter-clockwise seen from above (+Y), with +Z towards the viewer's bottom.
                mesh.indices.extend_from_slice(&[a, d, b, b, d, e]);
            }
        }
        if step > 1 {
            let last = (h - 1) * w;
            self.push_skirt(&mut mesh, (0..w).rev().collect());
            self.push_skirt(&mut mesh, (0..w).map(|c| last + c).collect());
            self.push_skirt(&mut mesh, (0..h).map(|r| r * w).collect());
            self.push_skirt(&mut mesh, (0..h).rev().map(|r| r * w + w - 1).collect());
        }
        mesh
    }

    /// A wall down from the vertices in `edge`, seen from their right. It is lit like the
    /// ground above it.
    fn push_skirt(&self, mesh: &mut MeshData, edge: Vec<u32>) {
        let first = mesh.positions.len() as u32;
        for &i in &edge {
            let i = i as usize;
            let [x, y, z] = mesh.positions[i];
            mesh.positions.push([x, y - SKIRT, z]);
            mesh.normals.push(mesh.normals[i]);
            mesh.uvs.push(mesh.uvs[i]);
            mesh.colors.push(mesh.colors[i]);
        }
        for (k, w) in edge.windows(2).enumerate() {
            let (a, b, d) = (w[0], w[1], first + k as u32);
            mesh.indices.extend_from_slice(&[a, d, b, b, d, d + 1]);
        }
    }

    /// Cells per side of the triangles for the chunk at (r0, c0), given places all along the
    /// line.
    fn detail(&self, r0: usize, c0: usize, line: &[Vec2]) -> usize {
        let (r1, c1) = self.chunk_end(r0, c0);
        let at = |r: usize, c: usize| {
            Vec2::new(self.x0, self.z0) + Vec2::new(c as f32, r as f32) * self.cell
        };
        let (lo, hi) = (at(r0, c0), at(r1, c1));
        let near = |p: &Vec2| p.clamp(lo, hi).distance(*p) < DETAIL_DISTANCE;
        if line.iter().any(near) { 1 } else { COARSE }
    }

    /// Starting (row, col) of every chunk.
    pub fn chunks(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        (0..self.rows - 1)
            .step_by(CHUNK_CELLS)
            .flat_map(move |r| (0..self.cols - 1).step_by(CHUNK_CELLS).map(move |c| (r, c)))
    }
}

/// Linear RGB ground colour from height (m above sea), the normal's up component and noise,
/// followed by how much of it is grass.
fn ground_colour(y: f32, up: f32, noise: f32) -> [f32; 4] {
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| {
        let t = t.clamp(0.0, 1.0);
        [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ]
    };
    let grass = mix([0.10, 0.22, 0.05], [0.16, 0.28, 0.07], noise);
    let rock = [0.28, 0.27, 0.25];
    let sand = [0.45, 0.40, 0.30];
    let seabed = [0.12, 0.13, 0.11];
    // Steepness 0 on flat ground, 1 at about 40 degrees.
    let steep = ((1.0 - up) / 0.23).clamp(0.0, 1.0);
    let mut c = mix(grass, rock, steep * steep);
    c = mix(c, sand, (1.2 - y) / 0.8);
    c = mix(c, seabed, -y / 1.5);
    let bare = (steep * steep).max(((1.2 - y) / 0.8).clamp(0.0, 1.0));
    [c[0], c[1], c[2], 1.0 - bare]
}

pub fn spawn_terrain(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<GroundMaterial>,
    images: &mut Assets<Image>,
    terrain: &Terrain,
    track: &Track,
) {
    let line: Vec<Vec2> = (0..=(track.length() / 20.0) as usize)
        .map(|i| track.position(i as f32 * 20.0).xz())
        .collect();
    let material = materials.add(ground_material(images));
    commands.spawn(Soaks::new(&material, WET_GROUND));
    for (r, c) in terrain.chunks() {
        commands.spawn((
            Mesh3d(
                meshes.add(
                    terrain
                        .chunk_data(r, c, terrain.detail(r, c, &line))
                        .into_mesh(),
                ),
            ),
            MeshMaterial3d(material.clone()),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh_data::test_util::assert_valid;

    /// A plane tilted so that height = 0.1 * x + 0.05 * z.
    fn slope() -> Terrain {
        let (cols, rows, cell) = (100, 80, 4.0);
        let mut h = Vec::new();
        for r in 0..rows {
            for c in 0..cols {
                let (x, z) = (-50.0 + c as f32 * cell, -20.0 + r as f32 * cell);
                h.push(0.1 * x + 0.05 * z);
            }
        }
        Terrain::new(cols, rows, cell, -50.0, -20.0, h)
    }

    #[test]
    fn height_is_interpolated_and_clamped() {
        let t = slope();
        for (x, z) in [(0.0, 0.0), (13.3, 41.7), (101.9, 7.1)] {
            assert!((t.height_at(x, z) - (0.1 * x + 0.05 * z)).abs() < 1e-3);
        }
        // Outside the grid the edge value is used.
        assert!((t.height_at(-1000.0, 0.0) - t.height_at(-50.0, 0.0)).abs() < 1e-4);
    }

    #[test]
    fn height_lies_on_the_drawn_triangles() {
        // One raised corner: only the triangle that has it is tilted.
        let t = Terrain::new(2, 2, 4.0, 0.0, 0.0, vec![0.0, 0.0, 0.0, 8.0]);
        assert_eq!(t.height_at(1.0, 1.0), 0.0);
        assert_eq!(t.height_at(2.0, 2.0), 0.0);
        assert!((t.height_at(3.0, 3.0) - 4.0).abs() < 1e-3);
    }

    #[test]
    fn chunks_cover_the_grid_and_are_valid() {
        let t = slope();
        let mut cells = 0;
        for (r, c) in t.chunks() {
            let m = t.chunk_data(r, c, 1);
            assert_valid(&m, "terrain chunk");
            assert_eq!(m.colors.len(), m.positions.len());
            cells += m.triangle_count() / 2;
        }
        assert_eq!(cells, (t.cols - 1) * (t.rows - 1));
    }

    fn normal(m: &MeshData, triangle: &[u32; 3]) -> Vec3 {
        let [p, q, s] = triangle.map(|i| Vec3::from_array(m.positions[i as usize]));
        (q - p).cross(s - p).normalize()
    }

    #[test]
    fn coarse_chunks_have_the_same_outline_and_skirts_facing_out() {
        let t = slope();
        for (r, c) in t.chunks() {
            let (fine, coarse) = (t.chunk_data(r, c, 1), t.chunk_data(r, c, COARSE));
            // The skirts are lit like the ground, not the way they face.
            let mut ground = coarse.clone();
            ground.indices = (coarse.indices.as_chunks::<3>().0.iter())
                .filter(|t| normal(&coarse, t).y > 0.5)
                .flatten()
                .copied()
                .collect();
            assert_valid(&ground, "coarse chunk");
            assert!(coarse.triangle_count() * 5 < fine.triangle_count());
            let ((a, b), (lo, hi)) = (fine.bounds(), coarse.bounds());
            assert_eq!((a.xz(), b), (lo.xz(), hi));
            let middle = (lo + hi) / 2.0;
            for i in coarse.indices.as_chunks::<3>().0 {
                let p = Vec3::from_array(coarse.positions[i[0] as usize]);
                let n = normal(&coarse, i);
                assert!(
                    n.y > 0.9 || n.y.abs() < 1e-3 && n.dot(p - middle) > 0.0,
                    "{n}"
                );
            }
        }
    }

    #[test]
    fn only_chunks_far_from_the_line_are_coarse() {
        let t = Terrain::new(1001, 1001, 4.0, -2000.0, -2000.0, vec![0.0; 1001 * 1001]);
        let line: Vec<Vec2> = (0..200)
            .map(|i| Vec2::new(0.0, -2000.0 + i as f32 * 20.0))
            .collect();
        for (r, c) in t.chunks() {
            let (x0, x1) = (
                -2000.0 + c as f32 * 4.0,
                -2000.0 + (c + CHUNK_CELLS) as f32 * 4.0,
            );
            let near = x0 < DETAIL_DISTANCE && x1 > -DETAIL_DISTANCE;
            assert_eq!(t.detail(r, c, &line) == 1, near, "{x0}..{x1}");
        }
    }

    #[test]
    fn normals_point_up_hill_correctly() {
        let t = slope();
        let n = t.normal(40, 50);
        let expected = Vec3::new(-0.1, 1.0, -0.05).normalize();
        assert!(n.dot(expected) > 0.9999);
    }
}
