//! Buildings from the map: walls with a pitched roof, or a flat one with a low edge.

use bevy::prelude::*;

use crate::mesh_data::{MeshData, hash01};
use crate::route::Building;
use crate::scenery::srgb;

/// How far walls reach below the lowest ground point of a footprint (m).
const WALL_FOOTING: f32 = 1.0;
/// Height of the edge around a flat roof (m), and its largest share of the building's height.
const EDGE_HEIGHT: f32 = 0.4;
const EDGE_SHARE: f32 = 0.1;
/// Roof triangles smaller than this are only rounding (m2).
const MIN_TRIANGLE: f32 = 1e-3;

const WALL_COLOURS: [(f32, f32, f32); 6] = [
    (0.92, 0.91, 0.87),
    (0.86, 0.83, 0.74),
    (0.70, 0.70, 0.68),
    (0.55, 0.28, 0.20),
    (0.78, 0.74, 0.62),
    (0.42, 0.44, 0.46),
];
const ROOF_COLOURS: [(f32, f32, f32); 3] =
    [(0.22, 0.22, 0.23), (0.35, 0.18, 0.13), (0.45, 0.45, 0.44)];

/// Signed area of an (x, z) ring; positive when counter-clockwise in (x, z). Measured from
/// its first corner, as single precision is too coarse for products of map coordinates.
fn ring_area(ring: &[[f32; 2]]) -> f32 {
    let from_first = |p: &[f32; 2]| Vec2::from_array(*p) - Vec2::from_array(ring[0]);
    let twice: f32 = (ring.windows(2))
        .map(|w| from_first(&w[0]).perp_dot(from_first(&w[1])))
        .sum();
    twice / 2.0
}

/// One straight wall: its ends, how high it reaches there, and where it crosses the ridge.
struct Wall {
    a: Vec2,
    c: Vec2,
    top_a: f32,
    top_c: f32,
    ridge: Option<Vec3>,
    outward: Vec3,
}

impl Building {
    fn top(&self) -> f32 {
        self.base + self.height
    }

    fn is_pitched(&self) -> bool {
        !self.drop.is_empty()
    }

    /// Height of a flat roof, inside its edge.
    fn deck(&self) -> f32 {
        self.top() - EDGE_HEIGHT.min(self.height * EDGE_SHARE)
    }

    fn walls(&self) -> Vec<Wall> {
        let mut out = Vec::new();
        for (k, ring) in self.rings.iter().enumerate() {
            let ccw = ring_area(ring) > 0.0;
            let is_hole = k > 0;
            let n = ring.len();
            for i in 0..n {
                let j = (i + 1) % n;
                let (a, c) = (Vec2::from_array(ring[i]), Vec2::from_array(ring[j]));
                if a.distance_squared(c) < 1e-6 {
                    continue;
                }
                let d = (c - a).normalize();
                // Right of the edge direction in (x, z); outward for a CCW outer ring.
                let right = Vec3::new(d.y, 0.0, -d.x);
                // Only buildings without courtyards have a pitched roof.
                let top = |i: usize| self.top() - self.drop.get(i).unwrap_or(&0.0);
                let ridge = self.ridge.iter().find(|r| r.0 == i);
                out.push(Wall {
                    a,
                    c,
                    top_a: top(i),
                    top_c: top(j),
                    ridge: ridge.map(|&(_, x, z)| Vec3::new(x, self.top(), z)),
                    outward: if ccw != is_hole { right } else { -right },
                });
            }
        }
        out
    }

    /// Corners of the roof, in the order that `roof` counts them.
    fn roof_points(&self) -> Vec<Vec3> {
        let corners = self.rings.iter().flatten().enumerate().map(|(i, p)| {
            let y = match self.drop.get(i) {
                Some(drop) => self.top() - drop,
                None => self.deck(),
            };
            Vec3::new(p[0], y, p[1])
        });
        let ridge = self.ridge.iter();
        corners
            .chain(ridge.map(|&(_, x, z)| Vec3::new(x, self.top(), z)))
            .collect()
    }
}

/// Adds a convex polygon, leaving out triangles without any area.
fn push_convex(m: &mut MeshData, points: &[Vec3], normal: Vec3) {
    let base = m.positions.len() as u32;
    for p in points {
        m.push_vertex(*p, normal, Vec2::ZERO);
    }
    for i in 1..points.len() - 1 {
        let area = (points[i] - points[0]).cross(points[i + 1] - points[0]);
        if area.length() > 1e-4 {
            m.tri(base, base + i as u32, base + i as u32 + 1, normal);
        }
    }
}

fn push_roof(m: &mut MeshData, b: &Building) {
    let points = b.roof_points();
    let triangles: Vec<([Vec3; 3], Vec3)> = (b.roof.as_chunks::<3>().0.iter())
        .map(|t| {
            let p = t.map(|i| points[i as usize]);
            let n = (p[1] - p[0]).cross(p[2] - p[0]) / 2.0;
            (p, if n.y < 0.0 { -n } else { n })
        })
        .filter(|(_, n)| n.y > MIN_TRIANGLE)
        .collect();
    // The two sides of a pitched roof are flat apart from the rounding of the corners, so
    // each gets one normal: the sum over its triangles, weighted by their area.
    let largest = triangles
        .iter()
        .map(|t| t.1)
        .max_by(|a, b| a.y.total_cmp(&b.y));
    let Some(largest) = largest else {
        return;
    };
    let same_side = |n: Vec3| n.xz().dot(largest.xz()) >= 0.0;
    for side in [true, false] {
        let on_side = || triangles.iter().filter(|t| same_side(t.1) == side);
        let normal = on_side().map(|t| t.1).sum::<Vec3>().normalize_or(Vec3::Y);
        for (p, _) in on_side() {
            push_convex(m, p, normal);
        }
    }
}

/// Walls around every ring plus the roof, vertex coloured by `seed`.
pub fn building_data(b: &Building, seed: u32) -> MeshData {
    let mut m = MeshData::default();
    let pick = |n: usize, k: u32| ((hash01(seed, k, 3) * n as f32) as usize).min(n - 1);
    let (wr, wg, wb) = WALL_COLOURS[pick(WALL_COLOURS.len(), 1)];
    let (rr, rg, rb) = ROOF_COLOURS[pick(ROOF_COLOURS.len(), 2)];

    let bottom = b.base - WALL_FOOTING;
    let at = |p: Vec2, y: f32| Vec3::new(p.x, y, p.y);
    for w in b.walls() {
        let mut outline = vec![at(w.a, bottom), at(w.c, bottom), at(w.c, w.top_c)];
        outline.extend(w.ridge);
        outline.push(at(w.a, w.top_a));
        push_convex(&mut m, &outline, w.outward);
        if !b.is_pitched() {
            // The inside of the edge around the roof.
            let (low, high) = (b.deck(), b.top());
            m.push_quad(
                [at(w.a, low), at(w.c, low), at(w.c, high), at(w.a, high)],
                -w.outward,
            );
        }
    }
    m.fill_color(srgb(wr, wg, wb));
    push_roof(&mut m, b);
    m.fill_color(srgb(rr, rg, rb));
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh_data::test_util::assert_valid;
    use crate::route::{ASSET_DIR, load_features};
    use crate::scenery::Skyline;
    use std::path::Path;

    fn square(cw: bool) -> Vec<[f32; 2]> {
        let mut r = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        if cw {
            r.reverse();
        }
        r
    }

    #[test]
    fn building_walls_face_outwards_for_either_winding() {
        for cw in [false, true] {
            let b = Building {
                rings: vec![square(cw)],
                roof: vec![0, 1, 2, 0, 2, 3],
                base: 3.0,
                height: 9.0,
                ..default()
            };
            let m = building_data(&b, 1);
            assert_valid(&m, "building");
            assert_eq!(m.colors.len(), m.positions.len());
            let centre = Vec3::new(5.0, 0.0, 5.0);
            // Every wall normal points away from the centre, inside the roof's edge towards it.
            for (quad, n) in m.positions.chunks(4).zip(m.normals.chunks(4)) {
                let (p, n) = (Vec3::from_array(quad[0]), Vec3::from_array(n[0]));
                let inside = quad.iter().all(|p| p[1] >= b.deck() - 1e-4);
                let n = if inside { -n } else { n };
                if n.y.abs() < 0.5 {
                    let out = Vec3::new(p.x - centre.x, 0.0, p.z - centre.z);
                    assert!(out.dot(n) > 0.0, "cw={cw} p={p} n={n}");
                }
            }
            let (lo, hi) = m.bounds();
            assert!((lo.y - (3.0 - WALL_FOOTING)).abs() < 1e-4 && (hi.y - 12.0).abs() < 1e-4);
        }
    }

    #[test]
    fn courtyard_walls_face_into_the_hole() {
        let hole = vec![[4.0, 4.0], [6.0, 4.0], [6.0, 6.0], [4.0, 6.0]];
        let b = Building {
            rings: vec![square(false), hole],
            roof: vec![],
            base: 0.0,
            height: 5.0,
            ..default()
        };
        let m = building_data(&b, 2);
        let centre = Vec3::new(5.0, 0.0, 5.0);
        for (quad, n) in m.positions.chunks(4).zip(m.normals.chunks(4)) {
            let (p, n) = (Vec3::from_array(quad[0]), Vec3::from_array(n[0]));
            let inside = quad.iter().all(|p| p[1] >= b.deck() - 1e-4);
            let n = if inside { -n } else { n };
            let to_centre = Vec3::new(centre.x - p.x, 0.0, centre.z - p.z);
            let inner = (p.x - 5.0).abs() <= 1.01 && (p.z - 5.0).abs() <= 1.01;
            if inner && n.y.abs() < 0.5 {
                assert!(to_centre.dot(n) > 0.0, "p={p} n={n}");
            }
        }
    }

    /// 10 x 6 m house with the ridge along x at z = 3, as the data tool writes it.
    fn gabled(cw: bool) -> Building {
        let mut ring = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 6.0], [0.0, 6.0]];
        let mut roof = vec![0, 1, 4, 0, 4, 5, 5, 4, 2, 5, 2, 3];
        if cw {
            ring.reverse();
            // Corner i is now corner 3 - i.
            roof = roof
                .iter()
                .map(|&i| if i < 4 { 3 - i } else { i })
                .collect();
        }
        // The edges 1 and 3 are the short ones for either winding.
        let ridge = vec![(1, 10.0, 3.0), (3, 0.0, 3.0)];
        Building {
            rings: vec![ring],
            roof,
            base: 3.0,
            height: 9.0,
            ridge,
            drop: vec![2.0; 4],
        }
    }

    /// Area of the upward faces seen from above, and of the outline.
    fn areas(b: &Building, m: &MeshData) -> (f32, f32) {
        let seen = (m.indices.chunks(3))
            .map(|t| {
                let p = |k: usize| Vec3::from_array(m.positions[t[k] as usize]);
                ((p(1) - p(0)).cross(p(2) - p(0)).y / 2.0).max(0.0)
            })
            .sum();
        let rings = b.rings.iter().map(|r| ring_area(r).abs());
        let outline = rings.enumerate().map(|(k, a)| if k == 0 { a } else { -a });
        (seen, outline.sum())
    }

    #[test]
    fn gables_reach_the_ridge() {
        for cw in [false, true] {
            let b = gabled(cw);
            let m = building_data(&b, 1);
            assert_valid(&m, "gabled");
            let (lo, hi) = m.bounds();
            assert!((lo.y - (3.0 - WALL_FOOTING)).abs() < 1e-4 && (hi.y - 12.0).abs() < 1e-4);
            let (seen, outline) = areas(&b, &m);
            assert!((seen - 60.0).abs() < 1e-3 && (outline - 60.0).abs() < 1e-3);
            for (p, n) in m.positions.iter().zip(&m.normals) {
                let (p, n) = (Vec3::from_array(*p), Vec3::from_array(*n));
                let out = p - Vec3::new(5.0, p.y, 3.0);
                if n.y == 0.0 {
                    assert!(out.dot(n) > 0.0, "cw={cw} p={p} n={n}");
                    let gable = n.x.abs() > 0.5;
                    assert!(p.y <= if gable { 12.0 } else { 10.0 }, "{p}");
                } else {
                    // Rises 2 m in 3 m towards the ridge.
                    assert!((n.y - 3.0 / 13.0_f32.sqrt()).abs() < 1e-3, "{n}");
                    assert!(out.dot(n) >= -1e-4, "{p} {n}");
                }
            }
        }
    }

    #[test]
    fn skyline_ignores_the_shape_of_the_roof() {
        let sky = Skyline::from_buildings(&[gabled(false)], 1.0);
        for (x, z) in [(0.0, 0.0), (5.0, 1.0), (5.0, 3.0), (9.0, 5.0)] {
            assert_eq!(sky.top_at(x, z), 12.0, "{x} {z}");
        }
    }

    fn real() -> Vec<Building> {
        let features = load_features(Path::new(ASSET_DIR)).expect("features");
        features.buildings
    }

    #[test]
    fn real_buildings_are_covered_up_to_their_height() {
        let buildings = real();
        let pitched = buildings.iter().filter(|b| b.is_pitched()).count();
        assert!(pitched > 4000, "{pitched}");
        for (i, b) in buildings.iter().enumerate() {
            let m = building_data(b, i as u32);
            assert_valid(&m, "real building");
            let (lo, hi) = m.bounds();
            assert!((hi.y - b.base - b.height).abs() < 1e-3, "{i}: {hi}");
            assert!((lo.y - b.base + WALL_FOOTING).abs() < 1e-3, "{i}: {lo}");
            // Written coordinates are rounded to 1 cm, also where the ridge starts.
            let (seen, outline) = areas(b, &m);
            assert!(
                (seen - outline).abs() < 0.12 + outline * 1e-4,
                "{i}: {seen} {outline}"
            );
        }
    }

    #[test]
    fn real_walls_meet_the_roof() {
        for (i, b) in real().iter().enumerate() {
            // Edges of the roof that only one triangle has are its rim.
            let mut rim = std::collections::HashSet::new();
            for t in b.roof.as_chunks::<3>().0 {
                for (p, q) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                    let edge = (p.min(q) as usize, p.max(q) as usize);
                    if !rim.remove(&edge) {
                        rim.insert(edge);
                    }
                }
            }
            let mut start = 0;
            for ring in &b.rings {
                for k in 0..ring.len() {
                    let (p, q) = (start + k, start + (k + 1) % ring.len());
                    let crossing = b.ridge.iter().position(|r| r.0 == p);
                    let corners = b.rings.iter().map(Vec::len).sum::<usize>();
                    let edges = match crossing {
                        Some(r) => vec![(p, corners + r), (q, corners + r)],
                        None => vec![(p, q)],
                    };
                    for (p, q) in edges {
                        let found = rim.remove(&(p.min(q), p.max(q)));
                        assert!(found, "{i}: no roof at the wall {p}-{q}");
                    }
                }
                start += ring.len();
            }
            // What is left can only lie along the ridge, where a corner touches it.
            let points = b.roof_points();
            for (p, q) in rim {
                let low = points[p].y.min(points[q].y);
                assert!(b.is_pitched() && low == b.top(), "{i}: hole at {p}-{q}");
            }
        }
    }
}
