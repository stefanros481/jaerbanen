//! Buildings from the map: walls with a pitched roof, or a flat one with a low edge. The
//! windows are a repeating texture that is multiplied by the colour of the wall.

use bevy::prelude::*;

use crate::facade::{FacadeMaterial, Surface, facade_material};
use crate::lamps::{Glow, Switched};
use crate::mesh_data::{MeshData, hash01};
use crate::route::Building;
use crate::scenery::{chunk_key, merge_by_chunk, srgb};
use crate::sky::within_haze;
use crate::terrain::Terrain;
use crate::textures::{Content, repeating_image, repeating_image_with_alpha};

/// How far walls reach below the lowest ground point of a footprint (m).
const WALL_FOOTING: f32 = 1.0;
/// Height of the edge around a flat roof (m), and its largest share of the building's height.
const EDGE_HEIGHT: f32 = 0.4;
const EDGE_SHARE: f32 = 0.1;
/// Roof triangles smaller than this are only rounding (m2).
const MIN_TRIANGLE: f32 = 1e-3;

/// Width of wall and height of floor per window that is aimed for (m).
const WINDOW_SPACING: f32 = 3.0;
/// Shorter walls have no windows (m).
const MIN_WINDOW_WALL: f32 = 2.5;
/// Where the window lies in its tile, which is one window wide and one floor high.
const WINDOW_LEFT: f32 = 0.28125;
const WINDOW_BOTTOM: f32 = 0.3125;
const WINDOW_TOP: f32 = 0.78125;
/// Ground this far below a window does not touch it (m).
const WINDOW_CLEARANCE: f32 = 0.1;
/// A corner of the tile, which is bare wall: used for everything without windows.
const BARE: Vec2 = Vec2::ZERO;
/// Side of one window tile in pixels, a power of two.
const TILE: usize = 128;
/// Windows per side of the texture, which repeats after them. Each may be lit or not.
const TILES: usize = 8;
/// Share of the windows that are lit when it is dark, and their light at the brightest.
const LIT_SHARE: f32 = 0.34;
const WINDOW_LIGHT: LinearRgba = LinearRgba::rgb(0.95, 0.95, 0.95);

const WALL_COLOURS: [(f32, f32, f32); 6] = [
    (0.92, 0.91, 0.87),
    (0.86, 0.83, 0.74),
    (0.70, 0.70, 0.68),
    (0.55, 0.28, 0.20),
    (0.78, 0.74, 0.62),
    (0.42, 0.44, 0.46),
];
/// The one of them that is brick.
const BRICK_COLOUR: usize = 3;
/// Pitched houses up to this height (m) are mostly made of wood, by this share.
const HOUSE_HEIGHT: f32 = 10.0;
const TIMBER_SHARE: f32 = 0.8;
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

    /// Height that every wall reaches.
    fn eaves(&self) -> f32 {
        if self.is_pitched() {
            self.top() - self.drop.iter().copied().fold(0.0, f32::max)
        } else {
            self.deck()
        }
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

/// Adds a convex polygon of bare wall or roof, leaving out triangles without any area.
fn push_convex(m: &mut MeshData, points: &[Vec3], normal: Vec3) {
    let base = m.positions.len() as u32;
    for p in points {
        m.push_vertex(*p, normal, BARE);
    }
    for i in 1..points.len() - 1 {
        let area = (points[i] - points[0]).cross(points[i + 1] - points[0]);
        if area.length() > 1e-4 {
            m.tri(base, base + i as u32, base + i as u32 + 1, normal);
        }
    }
}

/// The part of a wall that has windows: `columns` x `rows` of them between two heights.
#[derive(Debug, PartialEq)]
struct Windows {
    low: f32,
    high: f32,
    columns: u32,
    rows: u32,
}

/// Divides a wall evenly into whole windows, in the same rows all around the building.
/// Floors with a window that the ground reaches stay bare.
fn windows(b: &Building, w: &Wall, terrain: &Terrain) -> Option<Windows> {
    let length = w.a.distance(w.c);
    let high = b.eaves();
    if b.windowless || length < MIN_WINDOW_WALL {
        return None;
    }
    let floors = ((high - b.base) / WINDOW_SPACING).round().max(1.0);
    let floor = (high - b.base) / floors;
    let steps = length.ceil() as u32;
    let ground = (0..=steps)
        .map(|i| w.a.lerp(w.c, i as f32 / steps as f32))
        .map(|p| terrain.height_at(p.x, p.y))
        .fold(f32::MIN, f32::max);
    let buried = (ground + WINDOW_CLEARANCE - b.base) / floor - WINDOW_BOTTOM;
    let bare = buried.ceil().max(0.0);
    (bare < floors).then(|| Windows {
        low: b.base + floor * bare,
        high,
        columns: (length / WINDOW_SPACING).round().max(1.0) as u32,
        rows: (floors - bare) as u32,
    })
}

/// `start` is the window of the texture that the wall begins with.
fn push_wall(m: &mut MeshData, w: &Wall, bottom: f32, windows: Option<Windows>, start: Vec2) {
    let at = |p: Vec2, y: f32| Vec3::new(p.x, y, p.y);
    let mut low = bottom;
    if let Some(win) = windows {
        let bare = [(w.a, low), (w.c, low), (w.c, win.low), (w.a, win.low)];
        push_convex(m, &bare.map(|(p, y)| at(p, y)), w.outward);
        let (columns, rows) = (win.columns as f32, win.rows as f32);
        let i = [
            (w.a, win.low, Vec2::new(0.0, rows)),
            (w.c, win.low, Vec2::new(columns, rows)),
            (w.c, win.high, Vec2::new(columns, 0.0)),
            (w.a, win.high, Vec2::ZERO),
        ]
        .map(|(p, y, uv)| m.push_vertex(at(p, y), w.outward, (start + uv) / TILES as f32));
        m.tri(i[0], i[1], i[2], w.outward);
        m.tri(i[0], i[2], i[3], w.outward);
        low = win.high;
    }
    // What is left above: a gable, the edge of a flat roof, or the whole wall.
    if w.ridge.is_some() || w.top_a.max(w.top_c) > low + 1e-3 {
        let mut rest = vec![at(w.a, low), at(w.c, low), at(w.c, w.top_c)];
        rest.extend(w.ridge);
        rest.push(at(w.a, w.top_a));
        push_convex(m, &rest, w.outward);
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

/// What the walls and the roof are made of, by the colour of the walls and a `random` number.
fn surfaces(b: &Building, colour: usize, random: f32) -> (Surface, Surface) {
    let house = b.is_pitched() && b.height <= HOUSE_HEIGHT;
    let walls = match colour {
        BRICK_COLOUR => Surface::Brick,
        _ if house && random < TIMBER_SHARE => Surface::Timber,
        _ => Surface::Render,
    };
    let roof = if b.is_pitched() {
        Surface::Tiles
    } else {
        Surface::Felt
    };
    (walls, roof)
}

fn made_of(surface: Surface, [r, g, b, _]: [f32; 4]) -> [f32; 4] {
    [r, g, b, surface.alpha()]
}

/// Walls around every ring plus the roof, vertex coloured by `seed`.
pub fn building_data(b: &Building, seed: u32, terrain: &Terrain) -> MeshData {
    let mut m = MeshData::default();
    let pick = |n: usize, k: u32| ((hash01(seed, k, 3) * n as f32) as usize).min(n - 1);
    let wall = pick(WALL_COLOURS.len(), 1);
    let (wr, wg, wb) = WALL_COLOURS[wall];
    let (walls, roof) = surfaces(b, wall, hash01(seed, 4, 3));
    let (rr, rg, rb) = ROOF_COLOURS[pick(ROOF_COLOURS.len(), 2)];

    let bottom = b.base - WALL_FOOTING;
    let at = |p: Vec2, y: f32| Vec3::new(p.x, y, p.y);
    for (i, w) in b.walls().into_iter().enumerate() {
        let random = |k: u32| {
            (hash01(seed, i as u32, k) * TILES as f32)
                .floor()
                .min(TILES as f32 - 1.0)
        };
        let start = Vec2::new(random(11), random(12));
        push_wall(&mut m, &w, bottom, windows(b, &w, terrain), start);
        if !b.is_pitched() {
            // The inside of the edge around the roof.
            let (low, high) = (b.deck(), b.top());
            let inside = [at(w.a, low), at(w.c, low), at(w.c, high), at(w.a, high)];
            push_convex(&mut m, &inside, -w.outward);
        }
    }
    m.fill_color(made_of(walls, srgb(wr, wg, wb)));
    push_roof(&mut m, b);
    m.fill_color(made_of(roof, srgb(rr, rg, rb)));
    m
}

/// What is seen at a place in the tile of one window; row 0 is the top.
#[derive(Clone, Copy, PartialEq)]
enum Pane {
    Wall,
    Frame,
    Glass,
}

fn pane(x: usize, y: usize) -> Pane {
    let across = ((x as f32 + 0.5) / TILE as f32 - 0.5).abs();
    let up = 1.0 - (y as f32 + 0.5) / TILE as f32;
    let side = 0.5 - WINDOW_LEFT - across;
    let edge = side.min(up - WINDOW_BOTTOM).min(WINDOW_TOP - up);
    // The frame is 2 pixels wide, and so is each half of the bar in the middle.
    let bar = 2.0 / TILE as f32;
    match edge {
        e if e < 0.0 => Pane::Wall,
        e if e < bar || across < bar => Pane::Frame,
        _ => Pane::Glass,
    }
}

/// `TILES` x `TILES` windows in linear light, coloured by pane and number of the window.
fn window_pixels<T>(colour: impl Fn(Pane, u32) -> T) -> Vec<T> {
    let side = TILE * TILES;
    (0..side * side)
        .map(|i| {
            let (x, y) = (i % side, i / side);
            let number = y / TILE * TILES + x / TILE;
            colour(pane(x % TILE, y % TILE), number as u32)
        })
        .collect()
}

/// Windows on a white wall, all alike. The alpha says where there is glass.
fn window_texture() -> Image {
    let glass = Color::srgb(0.13, 0.16, 0.20).to_linear().to_vec4();
    let pixels = window_pixels(|pane, _| match pane {
        Pane::Wall => Vec3::ONE.extend(0.0),
        Pane::Frame => Vec3::splat(0.62).extend(0.0),
        Pane::Glass => glass,
    });
    repeating_image_with_alpha(pixels, TILE * TILES, Content::Colour)
}

/// The light behind a window, if it is lit: more or less yellow, some with the curtains drawn.
fn window_light(number: u32) -> Option<Vec3> {
    let random = |k: u32| hash01(number, k, 13);
    (random(0) < LIT_SHARE).then(|| {
        let warm = Vec3::new(1.0, 0.50, 0.17).lerp(Vec3::new(1.0, 0.76, 0.46), random(1));
        warm * (0.35 + 0.65 * random(2))
    })
}

/// What the windows send out at night.
fn light_texture() -> Image {
    let pixels = window_pixels(|pane, number| match pane {
        Pane::Glass => window_light(number).unwrap_or(Vec3::ZERO),
        _ => Vec3::ZERO,
    });
    repeating_image(pixels, TILE * TILES, Content::Colour)
}

pub fn building_chunks(buildings: &[Building], terrain: &Terrain) -> Vec<MeshData> {
    merge_by_chunk(
        buildings.iter().enumerate(),
        |b| {
            let p = b.rings[0][0];
            chunk_key(p[0], p[1])
        },
        |i, b| building_data(b, i as u32, terrain),
    )
}

pub fn spawn_buildings(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<FacadeMaterial>,
    images: &mut Assets<Image>,
    buildings: &[Building],
    terrain: &Terrain,
) {
    let base = StandardMaterial {
        base_color_texture: Some(images.add(window_texture())),
        emissive_texture: Some(images.add(light_texture())),
        perceptual_roughness: 0.85,
        ..default()
    };
    let material = materials.add(facade_material(images, base));
    commands.spawn(Switched {
        material: material.clone(),
        glow: Glow::Lit(WINDOW_LIGHT),
    });
    for chunk in building_chunks(buildings, terrain) {
        commands.spawn((
            within_haze(&chunk),
            Mesh3d(meshes.add(chunk.into_mesh())),
            MeshMaterial3d(material.clone()),
        ));
    }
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
            let m = building_data(&b, 1, &level(3.0));
            assert_valid(&m, "building");
            assert_eq!(m.colors.len(), m.positions.len());
            let centre = Vec3::new(5.0, 0.0, 5.0);
            // Every wall normal points away from the centre. The edge around the roof has
            // two sides: one facing out and one facing in along each wall.
            let mut edges = (0, 0);
            for (quad, n) in m.positions.chunks(4).zip(m.normals.chunks(4)) {
                let (p, n) = (Vec3::from_array(quad[0]), Vec3::from_array(n[0]));
                if n.y.abs() < 0.5 {
                    let out = Vec3::new(p.x - centre.x, 0.0, p.z - centre.z).dot(n) > 0.0;
                    if quad.iter().all(|p| p[1] >= b.deck() - 1e-4) {
                        edges = (edges.0 + out as u32, edges.1 + !out as u32);
                    } else {
                        assert!(out, "cw={cw} p={p} n={n}");
                    }
                }
            }
            assert_eq!(edges, (4, 4));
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
        let m = building_data(&b, 2, &level(0.0));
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

    fn level(y: f32) -> Terrain {
        Terrain::new(50, 50, 4.0, -100.0, -100.0, vec![y; 2500])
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
            windowless: false,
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
            let m = building_data(&b, 1, &level(3.0));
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
        let terrain = Terrain::load(Path::new(ASSET_DIR)).expect("terrain");
        for (i, b) in buildings.iter().enumerate() {
            let m = building_data(b, i as u32, &terrain);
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

    #[test]
    fn only_pitched_roofs_have_tiles() {
        let flat = Building {
            roof: vec![0, 1, 2, 0, 2, 3],
            ridge: vec![],
            drop: vec![],
            ..gabled(false)
        };
        for (b, roof) in [(gabled(false), Surface::Tiles), (flat, Surface::Felt)] {
            for colour in 0..WALL_COLOURS.len() {
                let (walls, on_top) = surfaces(&b, colour, 0.1);
                assert_eq!(on_top, roof);
                assert_eq!(walls == Surface::Brick, colour == BRICK_COLOUR);
            }
            let m = building_data(&b, 1, &level(3.0));
            assert_eq!(m.colors.last().unwrap()[3], roof.alpha());
        }
    }

    #[test]
    fn walls_are_divided_into_whole_windows() {
        let b = gabled(false);
        let (walls, ground) = (b.walls(), level(3.0));
        // 7 m of wall under the ridge's 2 m: two floors, on 10 m and 6 m of length.
        let expected = |columns| Windows {
            low: 3.0,
            high: 10.0,
            columns,
            rows: 2,
        };
        assert_eq!(windows(&b, &walls[0], &ground), Some(expected(3)));
        assert_eq!(windows(&b, &walls[1], &ground), Some(expected(2)));
        // Ground above the lower sills but below the upper ones leaves one row.
        let one = windows(&b, &walls[0], &level(5.0)).unwrap();
        assert_eq!((one.low, one.high, one.rows), (6.5, 10.0, 1));
        assert_eq!(windows(&b, &walls[0], &level(8.0)), None);
        let garage = Building {
            windowless: true,
            ..gabled(false)
        };
        assert_eq!(windows(&garage, &walls[0], &ground), None);
        let short = Wall {
            c: walls[0].a + Vec2::X * 2.4,
            ..gabled(false).walls().remove(0)
        };
        assert_eq!(windows(&b, &short, &ground), None);
    }

    /// Checks every window of a building's mesh: whole, of a sensible size, above ground.
    fn check_windows(b: &Building, m: &MeshData, terrain: &Terrain, i: usize) -> usize {
        let mut count = 0;
        for t in m.indices.chunks(3) {
            let uv = |k: usize| Vec2::from_array(m.uvs[t[k] as usize]);
            let p = |k: usize| Vec3::from_array(m.positions[t[k] as usize]);
            let (lo, hi) = (uv(0).min(uv(1)).min(uv(2)), uv(0).max(uv(1)).max(uv(2)));
            if lo == hi {
                assert_eq!(lo, BARE);
                continue;
            }
            assert!(!b.windowless, "{i}");
            // Whole windows, from any one of the texture on.
            let (lo, hi) = (lo * TILES as f32, hi * TILES as f32);
            assert!(lo == lo.round() && hi == hi.round() && lo.min_element() >= 0.0);
            assert!(lo.max_element() < TILES as f32);
            let hi = hi - lo;
            assert!(hi.min_element() >= 1.0);
            let (low, high) = (p(0).min(p(1)).min(p(2)), p(0).max(p(1)).max(p(2)));
            let length = low.xz().distance(high.xz());
            let (wide, tall) = (length / hi.x, (high.y - low.y) / hi.y);
            assert!(length >= MIN_WINDOW_WALL - 1e-3, "{i}: {length}");
            assert!((2.2..=4.51).contains(&wide), "{i}: {wide} m per window");
            assert!((2.1..=4.51).contains(&tall), "{i}: {tall} m per floor");
            assert!(high.y <= b.eaves() + 1e-3, "{i}: window in the gable");
            let sill = low.y + WINDOW_BOTTOM * tall;
            for q in [p(0), p(1), p(2)] {
                assert!(terrain.height_at(q.x, q.z) < sill, "{i}: buried window");
            }
            count += 1;
        }
        count
    }

    #[test]
    fn real_windows_are_whole_and_above_ground() {
        let terrain = Terrain::load(Path::new(ASSET_DIR)).expect("terrain");
        let buildings = real();
        assert!(buildings.iter().filter(|b| b.windowless).count() > 1000);
        let walls: usize = (buildings.iter().enumerate())
            .map(|(i, b)| check_windows(b, &building_data(b, i as u32, &terrain), &terrain, i))
            .sum();
        assert!(walls > 20_000, "{walls}");
    }

    #[test]
    fn window_texture_has_every_smaller_version() {
        let side = TILE * TILES;
        let image = window_texture();
        let data = image.data.unwrap();
        assert_eq!(image.texture_descriptor.mip_level_count, 11);
        let mean = |pixels: &[u8]| {
            let linear = |p: &[u8]| Color::srgb_u8(p[0], p[1], p[2]).to_linear().to_vec3();
            pixels.chunks(4).map(linear).sum::<Vec3>() / (pixels.len() / 4) as f32
        };
        let full = mean(&data[..side * side * 4]);
        // Bright enough not to darken the walls much from afar.
        assert!(
            full.min_element() > 0.7 && full.max_element() < 0.95,
            "{full}"
        );
        let (mut start, mut size) = (0, side);
        while size > 0 {
            let level = &data[start..start + size * size * 4];
            assert!(mean(level).distance(full) < 0.006, "{size}");
            (start, size) = (start + level.len(), size / 2);
        }
        assert_eq!(start, data.len());
        // The corners of the tile are bare wall, without glass.
        let bare = [255, 255, 255, 0];
        assert_eq!(data[..4], bare);
        assert_eq!(data[side * side * 4 - 4..side * side * 4], bare);
        // From afar, there is as much glass as from close by.
        let glass = |p: &[u8]| p.chunks(4).map(|p| p[3] as f32).sum::<f32>() / (p.len() / 4) as f32;
        let last = glass(&data[data.len() - 4..]);
        assert!(
            (glass(&data[..side * side * 4]) - last).abs() < 3.0,
            "{last}"
        );
        assert!(last > 20.0);
    }

    #[test]
    fn about_a_third_of_the_windows_are_lit() {
        let number = (TILES * TILES) as u32;
        let lit = (0..number).filter(|&i| window_light(i).is_some()).count();
        assert!((16..=27).contains(&lit), "{lit} of {number}");
        let data = light_texture().data.unwrap();
        // No light from the bare wall.
        assert_eq!(data[..3], [0; 3]);
        // Warm, never blue.
        assert!(data.chunks(4).all(|p| p[0] >= p[1] && p[1] >= p[2]));
    }
}
