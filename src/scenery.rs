//! Map scenery around the line: sea and lakes, roads, platforms and trees.
//! Geometry is built as [`MeshData`] (testable without a GPU) and merged per chunk.

use std::collections::HashMap;

use bevy::prelude::*;

use crate::gradient_posts::{PostsData, post_points, posts_data};
use crate::ground_textures::{
    ASPHALT_TILE, PAVING_TILE, PLAIN, asphalt_material, paving_material, vary_colours,
};
use crate::lamps::{Glow, Switched, lamp_head_glow, lamp_head_material, platform_light};
use crate::lineside::{Spot, Surroundings, TREE_SPREAD, tree_hides};
use crate::mesh_data::{MeshData, hash01};
use crate::nearby::Nearby;
use crate::passengers::{Area, exit_data};
use crate::rain::{Soaks, WET_ASPHALT, WET_PAVING};
use crate::route::{Building, Features, Lake, Platform, Road, Route};
use crate::service::{Leg, Section, Service};
use crate::signal_masts::{Mast, masts_data, placed_masts, sight_lines, spawn_lamps};
use crate::sky::HAZE_END;
use crate::speed_boards::{BoardsData, board_points, boards_data, placed_boards};
use crate::terrain::Terrain;
use crate::track::Track;
use crate::track_mesh::RAIL_TOP;
use crate::train::train_length;
use crate::wires::{Avoid, spawn_wires};

/// Side of the square cells that buildings and roads are merged into (m).
const CHUNK: f32 = 256.0;
/// Largest spacing of road vertices, along and across (m); finer than the terrain cells.
const ROAD_STEP: f32 = 2.0;
const ROAD_LIFT: f32 = 0.12;
const LAKE_LIFT: f32 = 0.05;
/// Platform top above the rail head (m).
pub const PLATFORM_HEIGHT: f32 = 0.55;
const PLATFORM_STEP: f32 = 2.0;
/// Trees further from the line than this are never seen from close by (m). They are drawn
/// with a few triangles each and merged like the buildings.
const FAR_TREES: f32 = 700.0;
/// Trees are modelled 10 m tall and scaled to their height.
const TREE_MODEL_HEIGHT: f32 = 10.0;
pub const TREE_KINDS: usize = 3;

pub fn chunk_key(x: f32, z: f32) -> (i32, i32) {
    ((x / CHUNK).floor() as i32, (z / CHUNK).floor() as i32)
}

pub fn srgb(r: f32, g: f32, b: f32) -> [f32; 4] {
    Color::srgb(r, g, b).to_linear().to_f32_array()
}

/// Lake surface at its water level.
pub fn lake_data(lake: &Lake) -> MeshData {
    let mut m = MeshData::default();
    for v in &lake.vertices {
        m.push_vertex(
            Vec3::new(v[0], lake.y + LAKE_LIFT, v[1]),
            Vec3::Y,
            Vec2::new(v[0], v[1]) / 16.0,
        );
    }
    for t in lake.indices.as_chunks::<3>().0 {
        m.tri(t[0], t[1], t[2], Vec3::Y);
    }
    m
}

/// Points along a polyline at most `step` apart, keeping the original vertices.
fn densify(points: &[[f32; 2]], step: f32) -> Vec<Vec2> {
    let mut out = Vec::new();
    for w in points.windows(2) {
        let (a, b) = (Vec2::from_array(w[0]), Vec2::from_array(w[1]));
        let n = ((a.distance(b) / step).ceil() as usize).max(1);
        for k in 0..n {
            out.push(a.lerp(b, k as f32 / n as f32));
        }
    }
    if let Some(last) = points.last() {
        out.push(Vec2::from_array(*last));
    }
    out
}

/// Road ribbon draped on the terrain. It is divided across its width as well as along it,
/// so that it follows cross slopes instead of cutting through them.
pub fn road_data(road: &Road, terrain: &Terrain) -> MeshData {
    let mut m = MeshData::default();
    let pts = densify(&road.points, ROAD_STEP);
    if pts.len() < 2 {
        return m;
    }
    let lanes = (road.width / ROAD_STEP).ceil().max(1.0) as u32;
    let n = pts.len();
    for i in 0..n {
        let dir = (pts[(i + 1).min(n - 1)] - pts[i.saturating_sub(1)]).normalize_or_zero();
        let side = Vec2::new(-dir.y, dir.x) * road.width;
        for k in 0..=lanes {
            let u = k as f32 / lanes as f32;
            let p = pts[i] + side * (u - 0.5);
            let y = terrain.height_at(p.x, p.y) + ROAD_LIFT;
            m.push_vertex(Vec3::new(p.x, y, p.y), Vec3::Y, p / ASPHALT_TILE);
        }
    }
    let row = lanes + 1;
    for i in 0..(n - 1) as u32 {
        for k in 0..lanes {
            let a = i * row + k;
            let (b, c, d) = (a + 1, a + row, a + row + 1);
            m.tri(a, c, b, Vec3::Y);
            m.tri(b, c, d, Vec3::Y);
        }
    }
    let shade = if road.width <= 2.5 { 0.45 } else { 0.16 };
    m.fill_color(srgb(shade, shade, shade * 1.05));
    vary_colours(&mut m, 0, 0.18);
    m
}

/// Point beside the track at `s`: `lateral` metres out on `side`, `up` above the track bed.
pub fn beside(track: &Track, side: f32, s: f32, lateral: f32, up: f32) -> Vec3 {
    track.position(s) + track.right(s) * (lateral * side) + Vec3::Y * up
}

/// Board and platform stripe where the leading end of the train should stop.
pub fn stop_mark_data(p: &Platform, track: &Track, lead_s: f32) -> MeshData {
    let mut m = MeshData::default();
    let lift = RAIL_TOP + PLATFORM_HEIGHT;
    let at = |lateral: f32, up: f32| beside(track, p.side, lead_s, lateral, lift + up);
    let t = track.tangent(lead_s);
    let axes = [
        track.right(lead_s),
        Vec3::Y,
        Vec3::new(t.x, 0.0, t.z).normalize(),
    ];
    // The stripe is a thin slab, as a flat quad would flicker against the platform.
    m.push_oriented_box(at(p.inner + 0.8, 0.0), axes, Vec3::new(0.75, 0.03, 0.2));
    m.push_oriented_box(at(p.inner + 1.0, 2.4), axes, Vec3::new(0.45, 0.45, 0.04));
    m.fill_color(srgb(0.98, 0.78, 0.08));
    let base = at(p.inner + 1.0, 0.0);
    m.push_beam(base, base + Vec3::Y * 2.0, 0.1, 0.1);
    // Dark bar across both faces of the board.
    m.push_oriented_box(at(p.inner + 1.0, 2.4), axes, Vec3::new(0.32, 0.09, 0.05));
    m.fill_color(srgb(0.08, 0.08, 0.09));
    m
}

/// Distances from the track of the front and back posts of a platform's shelter (m).
fn shelter_depth(p: &Platform) -> [f32; 2] {
    let width = (p.outer - p.inner).min(6.0);
    [p.inner + 1.5, p.inner + (width - 0.5).max(2.5)]
}

/// Along the platform from its middle: the posts of the shelter and of the name board (m).
const SHELTER_POSTS: [f32; 2] = [-4.0, 4.0];
const NAME_POSTS: [f32; 2] = [7.0, 9.4];

/// Where the posts on a platform stand, as (distance along, distance from) the track.
pub fn platform_posts(p: &Platform, track: &Track) -> Vec<Vec2> {
    let mid = (p.s0.max(0.0) + p.s1.min(track.length())) / 2.0;
    let [front, back] = shelter_depth(p);
    let shelter = SHELTER_POSTS
        .iter()
        .flat_map(|ds| [front, back].map(|out| Vec2::new(mid + ds, out)));
    let name = NAME_POSTS.iter().map(|ds| Vec2::new(mid + ds, front));
    shelter.chain(name).collect()
}

/// Distance between the lamps on a platform, and how far one may stand from its place (m).
const LAMP_SPACING: f32 = 26.0;
const LAMP_SHIFT: i32 = 9;
/// How far from the edge of the platform the posts stand (m): behind the people who pass.
const LAMP_OUT: f32 = 4.9;
/// Height of the lamps above the platform, and how far they reach out towards the track (m).
const LAMP_HEIGHT: f32 = 3.4;
const LAMP_ARM: f32 = 0.9;
/// Free space around a lamp post, from other posts (m).
pub const LAMP_GAP: f32 = 1.0;
/// Closest that a post may come to the middle of either track (m).
const LAMP_TRACK_GAP: f32 = 3.0;

/// Where the lamps of a platform stand, as (distance along, distance from) its `track`. They
/// leave the shelter free, and keep off everything in `things`, (place, distance), and off
/// `sights`, the lines from the drivers' eyes to the signals.
pub fn platform_lamps(
    around: &Surroundings,
    track: &Track,
    p: &Platform,
    things: &[(Vec3, f32)],
    sights: &[(Vec3, Vec3)],
) -> Vec<Vec2> {
    let (s0, s1) = (p.s0.max(0.0), p.s1.min(track.length()));
    let mid = (s0 + s1) / 2.0;
    let out = (p.inner + LAMP_OUT).min(p.outer - 0.2);
    let posts = platform_posts(p, track);
    let is_free = |s: f32| {
        let foot = beside(track, p.side, s, out, RAIL_TOP + PLATFORM_HEIGHT);
        let arm = beside(track, p.side, s, out - LAMP_ARM / 2.0, 0.0);
        (s0 + 1.0..s1 - 1.0).contains(&s)
            && (s - mid).abs() > 5.5
            && posts.iter().all(|q| q.distance(Vec2::new(s, out)) > 1.2)
            && things
                .iter()
                .all(|(q, gap)| q.xz().distance(foot.xz()) > *gap)
            && std::iter::once(around.track)
                .chain(around.second)
                .all(|t| t.position(t.nearest(foot).0).xz().distance(foot.xz()) > LAMP_TRACK_GAP)
            && !around.is_built_or_grown(foot, 0.5)
            && sights.iter().all(|&(a, b)| {
                let along = b.xz() - a.xz();
                // Where the view passes a point: how far beside it, and how high.
                let pass = |p: Vec3| {
                    let u = (p.xz() - a.xz()).dot(along) / along.length_squared().max(1e-6);
                    let q = a.lerp(b, u.clamp(0.0, 1.0));
                    (q.xz().distance(p.xz()), q.y - foot.y - LAMP_HEIGHT)
                };
                let ((post, over), (arm, level)) = (pass(foot), pass(arm));
                (post > 0.25 || over > 0.25) && (arm > LAMP_ARM / 2.0 + 0.2 || level.abs() > 0.3)
            })
    };
    let count = ((s1 - s0) / LAMP_SPACING).round().max(1.0);
    let step = (s1 - s0) / count;
    (0..count as usize)
        .filter_map(|i| {
            let place = s0 + step * (i as f32 + 0.5);
            // As near to its place as there is room.
            (0..=LAMP_SHIFT)
                .flat_map(|d| [d as f32, -d as f32])
                .map(|d| place + d)
                .find(|&s| is_free(s))
        })
        .map(|s| Vec2::new(s, out))
        .collect()
}

/// The lamps of a platform: posts with their arms, glowing heads, and where the light is.
#[derive(Default, Debug)]
pub struct LampsData {
    pub posts: MeshData,
    pub heads: MeshData,
    pub lights: Vec<Vec3>,
}

pub fn lamps_data(p: &Platform, track: &Track, places: &[Vec2]) -> LampsData {
    let mut m = LampsData::default();
    for &Vec2 { x: s, y: out } in places {
        let lift = RAIL_TOP + PLATFORM_HEIGHT;
        let at = |out: f32, up: f32| beside(track, p.side, s, out, lift + up);
        let t = track.tangent(s);
        let axes = [
            track.right(s),
            Vec3::Y,
            Vec3::new(t.x, 0.0, t.z).normalize(),
        ];
        m.posts
            .push_beam(at(out, 0.0), at(out, LAMP_HEIGHT), 0.12, 0.12);
        m.posts.push_beam(
            at(out, LAMP_HEIGHT),
            at(out - LAMP_ARM, LAMP_HEIGHT),
            0.08,
            0.08,
        );
        let head = at(out - LAMP_ARM + 0.2, LAMP_HEIGHT - 0.07);
        m.heads
            .push_oriented_box(head, axes, Vec3::new(0.3, 0.04, 0.14));
        m.lights.push(head - Vec3::Y * 0.15);
    }
    m.posts.fill_color(srgb(0.20, 0.30, 0.45));
    m
}

/// Platform slab beside the track, with a shelter and a blank name board at mid-length.
pub fn platform_data(p: &Platform, track: &Track) -> MeshData {
    platform_mesh(p, track, |_| p.outer)
}

/// The same for a platform between its track and the `other` one: where that comes closer, at
/// the end at Stavanger, the platform gets narrower instead of reaching into it.
pub fn platform_between_data(p: &Platform, track: &Track, other: &Track) -> MeshData {
    platform_mesh(p, track, |s| {
        // Less wide in small steps, until the edge is as far away as from its own track.
        let steps = ((p.outer - p.inner) / 0.05) as u32;
        (0..steps)
            .map(|i| p.outer - 0.05 * i as f32)
            .find(|&lateral| {
                let edge = beside(track, p.side, s, lateral, 0.0);
                let centre = other.position(other.nearest(edge).0);
                // On this side of the other track, and not past it.
                let out = (centre - edge).dot(track.right(s)) * p.side;
                out > 0.0 && centre.xz().distance(edge.xz()) >= p.inner
            })
            .unwrap_or(p.outer)
    })
}

/// A platform whose back edge is `outer(s)` metres from the centreline.
fn platform_mesh(p: &Platform, track: &Track, outer: impl Fn(f32) -> f32) -> MeshData {
    let mut m = MeshData::default();
    let (s0, s1) = (p.s0.max(0.0), p.s1.min(track.length()));
    if s1 - s0 < 1.0 {
        return m;
    }
    let n = ((s1 - s0) / PLATFORM_STEP).ceil() as usize;
    let lift = RAIL_TOP + PLATFORM_HEIGHT;
    let at = |s: f32, lateral: f32, up: f32| beside(track, p.side, s, lateral, up);
    let towards_track = |s: f32| -track.right(s) * p.side;
    // The slabs lie in rows along the edge. `flat` are the places of the corners in metres.
    let paved = |m: &mut MeshData, corners: [Vec3; 4], flat: [Vec2; 4], normal: Vec3| {
        m.push_quad(corners, normal);
        let first = m.positions.len() - 4;
        for i in first..first + 4 {
            // `push_quad` may have turned the corners around.
            let same = |c: &Vec3| c.to_array() == m.positions[i];
            let k = corners.iter().position(same).unwrap_or(0);
            m.uvs[i] = (flat[k] / PAVING_TILE).to_array();
        }
    };
    for k in 0..n {
        let (a, b) = (
            s0 + (s1 - s0) * k as f32 / n as f32,
            s0 + (s1 - s0) * (k + 1) as f32 / n as f32,
        );
        let top = [
            at(a, p.inner, lift),
            at(b, p.inner, lift),
            at(b, outer(b), lift),
            at(a, outer(a), lift),
        ];
        let across = |s: f32| outer(s) - p.inner;
        let flat = [(a, 0.0), (b, 0.0), (b, across(b)), (a, across(a))].map(Vec2::from);
        paved(&mut m, top, flat, Vec3::Y);
        let front = [(a, -0.3), (b, -0.3), (b, lift), (a, lift)].map(Vec2::from);
        let back = [(a, -1.0), (b, -1.0), (b, lift), (a, lift)].map(Vec2::from);
        // Edge facing the track, and the back face down to the ground.
        paved(
            &mut m,
            [at(a, p.inner, -0.3), at(b, p.inner, -0.3), top[1], top[0]],
            front,
            towards_track((a + b) / 2.0),
        );
        paved(
            &mut m,
            [at(a, outer(a), -1.0), at(b, outer(b), -1.0), top[2], top[3]],
            back,
            -towards_track((a + b) / 2.0),
        );
    }
    for (s, sign) in [(s0, -1.0), (s1, 1.0)] {
        let (i, o) = (p.inner, outer(s));
        paved(
            &mut m,
            [
                at(s, i, -0.3),
                at(s, o, -1.0),
                at(s, o, lift),
                at(s, i, lift),
            ],
            [(i, -0.3), (o, -1.0), (o, lift), (i, lift)].map(Vec2::from),
            track.tangent(s) * sign,
        );
    }
    m.fill_color(srgb(0.62, 0.61, 0.58));
    vary_colours(&mut m, 0, 0.12);
    let slab = m.positions.len();

    // Shelter: four posts and a roof, set back from the edge.
    let mid = (s0 + s1) / 2.0;
    let [l0, l1] = shelter_depth(p);
    let t = track.tangent(mid);
    let axes = [
        track.right(mid),
        Vec3::Y,
        Vec3::new(t.x, 0.0, t.z).normalize(),
    ];
    for ds in SHELTER_POSTS {
        for l in [l0, l1] {
            let base = at(mid + ds, l, lift);
            m.push_beam(base, base + Vec3::Y * 2.6, 0.12, 0.12);
        }
    }
    let roof_centre = at(mid, (l0 + l1) / 2.0, lift + 2.7);
    m.push_oriented_box(
        roof_centre,
        axes,
        Vec3::new((l1 - l0) / 2.0 + 0.4, 0.1, 4.6),
    );
    // Name board on two posts beyond the shelter.
    for ds in NAME_POSTS {
        let base = at(mid + ds, l0, lift);
        m.push_beam(base, base + Vec3::Y * 2.4, 0.08, 0.08);
    }
    m.push_oriented_box(
        at(mid + 8.2, l0, lift + 2.2),
        axes,
        Vec3::new(0.05, 0.3, 1.5),
    );
    m.fill_color(srgb(0.20, 0.30, 0.45));
    m.uvs[slab..].fill(PLAIN.to_array());
    m
}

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

/// Tree model `kind` (0 conifer, 1 broadleaf, 2 round), 10 m tall, base at the origin.
pub fn tree_data(kind: usize) -> MeshData {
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
            m.fill_color(srgb(0.07, 0.20, 0.08));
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
        0 => (2.3, 1.5, 1.5, srgb(0.07, 0.20, 0.08)),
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

/// Coarse raster of roof heights, for line-of-sight checks (the trackside camera).
#[derive(Resource, Debug)]
pub struct Skyline {
    x0: f32,
    z0: f32,
    cell: f32,
    cols: usize,
    rows: usize,
    top: Vec<f32>,
}

/// Even-odd point-in-polygon test on an (x, z) ring.
pub fn inside(ring: &[[f32; 2]], x: f32, z: f32) -> bool {
    let mut odd = false;
    let n = ring.len();
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + n - 1) % n]);
        if (a[1] > z) != (b[1] > z) && x < (b[0] - a[0]) * (z - a[1]) / (b[1] - a[1]) + a[0] {
            odd = !odd;
        }
    }
    odd
}

impl Skyline {
    pub fn from_buildings(buildings: &[Building], cell: f32) -> Self {
        let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
        for p in buildings.iter().flat_map(|b| &b.rings[0]) {
            lo = lo.min(Vec2::from_array(*p));
            hi = hi.max(Vec2::from_array(*p));
        }
        if buildings.is_empty() {
            (lo, hi) = (Vec2::ZERO, Vec2::splat(cell));
        }
        let cols = ((hi.x - lo.x) / cell).ceil() as usize + 1;
        let rows = ((hi.y - lo.y) / cell).ceil() as usize + 1;
        let mut top = vec![f32::MIN; cols * rows];
        for b in buildings {
            let ring = &b.rings[0];
            let (mut blo, mut bhi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
            for p in ring {
                blo = blo.min(Vec2::from_array(*p));
                bhi = bhi.max(Vec2::from_array(*p));
            }
            let c0 = ((blo.x - lo.x) / cell).floor() as usize;
            let c1 = ((bhi.x - lo.x) / cell).ceil() as usize;
            let r0 = ((blo.y - lo.y) / cell).floor() as usize;
            let r1 = ((bhi.y - lo.y) / cell).ceil() as usize;
            let roof = b.base + b.height;
            for r in r0..=r1.min(rows - 1) {
                for c in c0..=c1.min(cols - 1) {
                    let (x, z) = (lo.x + c as f32 * cell, lo.y + r as f32 * cell);
                    if inside(ring, x, z) {
                        let t = &mut top[r * cols + c];
                        *t = t.max(roof);
                    }
                }
            }
        }
        Self {
            x0: lo.x,
            z0: lo.y,
            cell,
            cols,
            rows,
            top,
        }
    }

    /// Roof height at (x, z), or `f32::MIN` where there is no building.
    pub fn top_at(&self, x: f32, z: f32) -> f32 {
        let c = ((x - self.x0) / self.cell).round();
        let r = ((z - self.z0) / self.cell).round();
        if c < 0.0 || r < 0.0 || c as usize >= self.cols || r as usize >= self.rows {
            return f32::MIN;
        }
        self.top[r as usize * self.cols + c as usize]
    }

    /// Highest roof along the straight line from `a` to `b` that rises above the line,
    /// or `None` if the view is clear.
    pub fn obstruction(&self, a: Vec3, b: Vec3) -> Option<f32> {
        let steps = (a.distance(b) / (self.cell / 2.0)).ceil().max(1.0) as usize;
        (0..=steps)
            .map(|i| a.lerp(b, i as f32 / steps as f32))
            .filter_map(|p| {
                let top = self.top_at(p.x, p.z);
                (top > p.y).then_some(top)
            })
            .reduce(f32::max)
    }
}

/// What stands beside the tracks apart from buildings: a camera must not be inside it.
#[derive(Resource, Debug, Default)]
pub struct Obstacles {
    /// Place and radius of posts, boards, signal masts and poles.
    things: Vec<(Vec2, f32)>,
    /// As in [`Features::trees`].
    trees: Vec<[f32; 5]>,
}

impl Obstacles {
    /// `things` are the posts, boards and masts, `poles` those of the overhead line.
    pub fn new(things: &[Vec3], poles: &[Vec3], trees: &[[f32; 5]]) -> Self {
        // The arms of a gradient post reach 2 m out, those of a pole hang high up.
        let around = |points: &[Vec3], r: f32| points.iter().map(|p| (p.xz(), r)).collect();
        let mut all: Vec<(Vec2, f32)> = around(things, 2.5);
        all.extend::<Vec<_>>(around(poles, 1.0));
        Self {
            things: all,
            trees: trees.to_vec(),
        }
    }

    /// Whether `p` is inside or right beside one of them.
    pub fn contains(&self, p: Vec3) -> bool {
        let near = |at: Vec2, r: f32| at.distance(p.xz()) < r;
        self.things.iter().any(|&(at, r)| near(at, r))
            || (self.trees.iter()).any(|t| near(Vec2::new(t[0], t[1]), TREE_SPREAD * t[3] + 0.5))
    }

    /// Whether a tree hides `b` from `a`.
    pub fn hide(&self, a: Vec3, b: Vec3) -> bool {
        self.trees.iter().any(|t| tree_hides(t, a, b))
    }
}

/// Buildings or roads merged per chunk.
pub fn merge_by_chunk<'a, T: 'a>(
    items: impl Iterator<Item = (usize, &'a T)>,
    key: impl Fn(&T) -> (i32, i32),
    build: impl Fn(usize, &T) -> MeshData,
) -> Vec<MeshData> {
    let mut chunks: HashMap<(i32, i32), MeshData> = HashMap::new();
    for (i, item) in items {
        let data = build(i, item);
        if !data.positions.is_empty() {
            chunks.entry(key(item)).or_default().append(data);
        }
    }
    chunks.into_values().collect()
}

pub fn road_chunks(roads: &[Road], terrain: &Terrain) -> Vec<MeshData> {
    merge_by_chunk(
        roads.iter().enumerate(),
        |r| chunk_key(r.points[0][0], r.points[0][1]),
        |_, r| road_data(r, terrain),
    )
}

/// Where the marks stand for the leading end of the train, with their platforms. Every leg
/// starts at the first stop, so that one needs no mark.
fn stop_marks(route: &Route) -> Vec<(Platform, f32)> {
    let mut marks = Vec::new();
    for leg in [Leg::Outbound, Leg::Return] {
        let stops = Service::new(route, Section::Whole, leg).map_or(Vec::new(), |s| s.stops);
        for stop in stops.into_iter().skip(1) {
            let lead_s = match leg {
                Leg::Outbound => stop.head_s,
                Leg::Return => stop.head_s - train_length(),
            };
            marks.push((stop.platform, lead_s));
        }
    }
    marks
}

/// The platforms that a train of ours fits at, with the ways of the passengers.
pub fn passenger_areas(
    around: &Surroundings,
    route: &Route,
    things: &[Vec3],
    poles: &[Vec3],
    sights: &[(Vec3, Vec3)],
) -> Vec<Area> {
    let fits = |p: &&Platform| p.s1 - p.s0 >= train_length();
    let platforms = route.platforms.iter().filter(fits);
    platforms
        .map(|p| Area::new(around, p, things, poles, sights))
        .collect()
}

/// The lamps on the platforms of the second track.
pub fn other_lamps(around: &Surroundings, avoid: &Avoid, poles: &[Vec3]) -> Vec<Vec<Vec2>> {
    let Some(second) = around.second else {
        return Vec::new();
    };
    let things: Vec<_> = (avoid.things.iter().chain(poles))
        .map(|&t| (t, LAMP_GAP))
        .collect();
    let platforms = around.other_platforms.iter();
    platforms
        .map(|p| platform_lamps(around, second, p, &things, &avoid.sights))
        .collect()
}

/// Everything that is placed beside the track.
pub struct Lineside {
    pub posts: PostsData,
    pub boards: BoardsData,
    pub masts: Vec<(Mast, Spot)>,
    /// What the poles of the overhead line have to keep away from.
    pub avoid: Avoid,
}

pub fn place_lineside(around: &Surroundings, route: &Route) -> Lineside {
    let track = around.track;
    let placed = around.placed_posts();
    let posts = posts_data(around, &placed);
    let mut things = post_points(track, &placed);
    let placed = placed_boards(around, &route.speed_limits, &things);
    let boards = boards_data(around, &placed);
    things.extend(board_points(track, &placed));

    let mut fixed = posts.frame.clone();
    fixed.append(boards.frame.clone());
    let masts = placed_masts(around, &things, &fixed);
    things.extend(masts.iter().map(|(_, spot)| spot.view(track).origin));
    let mark = |(p, s): (Platform, f32)| beside(track, p.side, s, p.inner + 1.0, 0.0);
    things.extend(stop_marks(route).into_iter().map(mark));
    let sights = sight_lines(around, &masts);
    Lineside {
        posts,
        boards,
        masts,
        avoid: Avoid { things, sights },
    }
}

#[allow(clippy::too_many_arguments)]
pub fn spawn_scenery(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    features: &Features,
    route: &Route,
    track: &Track,
    terrain: &Terrain,
) -> Vec<Area> {
    let painted = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        perceptual_roughness: 0.85,
        ..default()
    });
    let road_mat = materials.add(StandardMaterial {
        depth_bias: 50.0,
        ..asphalt_material(images)
    });
    let paving_mat = materials.add(paving_material(images));
    let water_mat = materials.add(StandardMaterial {
        base_color: Color::srgb(0.10, 0.22, 0.30),
        perceptual_roughness: 0.08,
        reflectance: 0.6,
        depth_bias: 20.0,
        ..default()
    });
    let reflective = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        unlit: true,
        ..default()
    });
    commands.spawn(Soaks::new(&road_mat, WET_ASPHALT));
    commands.spawn(Soaks::new(&paving_mat, WET_PAVING));
    commands.spawn(Switched {
        material: reflective.clone(),
        glow: Glow::Sign,
    });
    let mut spawn = |m: MeshData, mat: &Handle<StandardMaterial>| {
        commands.spawn((
            Mesh3d(meshes.add(m.into_mesh())),
            MeshMaterial3d(mat.clone()),
        ));
    };

    // Sea: one plane at sea level over the whole terrain, and on across the fjord to the north
    // and east until the haze hides its edge.
    let (mut lo, mut hi) = terrain.extent();
    lo.y -= HAZE_END;
    hi.x += HAZE_END;
    let mut sea = MeshData::default();
    sea.push_quad(
        [
            Vec3::new(lo.x, 0.0, lo.y),
            Vec3::new(hi.x, 0.0, lo.y),
            Vec3::new(hi.x, 0.0, hi.y),
            Vec3::new(lo.x, 0.0, hi.y),
        ],
        Vec3::Y,
    );
    spawn(sea, &water_mat);
    for lake in &features.water {
        spawn(lake_data(lake), &water_mat);
    }
    for chunk in road_chunks(&features.roads, terrain) {
        spawn(chunk, &road_mat);
    }
    for p in &route.platforms {
        let data = match &route.second_track {
            Some(second) if p.side > 0.0 => platform_between_data(p, track, second),
            _ => platform_data(p, track),
        };
        spawn(data, &paving_mat);
    }
    if let Some(second) = &route.second_track {
        for p in &route.other_platforms {
            spawn(platform_data(p, second), &paving_mat);
        }
    }
    for (platform, lead_s) in stop_marks(route) {
        spawn(stop_mark_data(&platform, track, lead_s), &painted);
    }
    let skyline = Skyline::from_buildings(&features.buildings, 2.0);
    let around = Surroundings {
        track,
        second: route.second_track.as_ref(),
        platforms: &route.platforms,
        other_platforms: &route.other_platforms,
        near: &Nearby::new(features),
        terrain,
        skyline: &skyline,
    };
    let placed = place_lineside(&around, route);
    spawn(placed.posts.frame, &painted);
    spawn(placed.posts.faces, &reflective);
    // Without speed limits there are no boards, and an empty mesh cannot be drawn.
    if !placed.boards.frame.positions.is_empty() {
        spawn(placed.boards.frame, &painted);
        spawn(placed.boards.faces, &reflective);
    }
    let masts_mesh = masts_data(&around, &placed.masts);
    spawn(masts_mesh.frame, &painted);
    spawn(masts_mesh.edges, &reflective);
    spawn_lamps(commands, meshes, materials, &around, &placed.masts);
    let poles = spawn_wires(commands, meshes, &painted, &around, &placed.avoid);
    let areas = passenger_areas(
        &around,
        route,
        &placed.avoid.things,
        &poles,
        &placed.avoid.sights,
    );
    let other = other_lamps(&around, &placed.avoid, &poles);
    let ours = areas.iter().map(|a| (&a.platform, track, &a.lamps));
    let theirs = around.other_platforms.iter().zip(&other);
    let theirs = around
        .second
        .into_iter()
        .flat_map(|second| theirs.clone().map(move |(p, lamps)| (p, second, lamps)));
    let head_mat = materials.add(lamp_head_material());
    commands.spawn(Switched {
        material: head_mat.clone(),
        glow: lamp_head_glow(),
    });
    let mut keep_off = poles;
    for (platform, track, places) in ours.chain(theirs) {
        if places.is_empty() {
            continue;
        }
        let lamps = lamps_data(platform, track, places);
        for (mesh, material) in [(lamps.posts, &painted), (lamps.heads, &head_mat)] {
            commands.spawn((
                Mesh3d(meshes.add(mesh.into_mesh())),
                MeshMaterial3d(material.clone()),
            ));
        }
        for at in lamps.lights {
            commands.spawn((platform_light(), Transform::from_translation(at)));
            keep_off.push(at);
        }
    }
    for area in &areas {
        let exit = exit_data(&area.platform, &area.exit, track, terrain);
        if !exit.positions.is_empty() {
            commands.spawn((
                Mesh3d(meshes.add(exit.into_mesh())),
                MeshMaterial3d(painted.clone()),
            ));
        }
        keep_off.extend(area.walked(track));
    }
    commands.insert_resource(Obstacles::new(
        &placed.avoid.things,
        &keep_off,
        &features.trees,
    ));
    commands.insert_resource(skyline);

    let tree_meshes: Vec<Handle<Mesh>> = (0..TREE_KINDS)
        .map(|k| meshes.add(tree_data(k).into_mesh()))
        .collect();
    let by_line = |t: &[f32; 5]| {
        let p = Vec3::new(t[0], 0.0, t[1]);
        let nearest = track.position(track.nearest(p).0);
        nearest.xz().distance(p.xz()) < FAR_TREES
    };
    let (near, far): (Vec<_>, Vec<_>) =
        (features.trees.iter().enumerate()).partition(|(_, t)| by_line(t));
    let key = |t: &[f32; 5]| chunk_key(t[0], t[1]);
    for chunk in merge_by_chunk(far.into_iter(), key, |_, t| far_tree_data(t)) {
        commands.spawn((
            Mesh3d(meshes.add(chunk.into_mesh())),
            MeshMaterial3d(painted.clone()),
        ));
    }
    for (i, t) in near {
        let [x, z, y, h, kind] = *t;
        let yaw = hash01(i as u32, 5, 9) * std::f32::consts::TAU;
        commands.spawn((
            Mesh3d(tree_meshes[(kind as usize).min(TREE_KINDS - 1)].clone()),
            MeshMaterial3d(painted.clone()),
            Transform::from_xyz(x, y - 0.2, z)
                .with_rotation(Quat::from_rotation_y(yaw))
                .with_scale(Vec3::splat(h / TREE_MODEL_HEIGHT)),
        ));
    }
    areas
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh_data::test_util::assert_valid;

    fn square(cw: bool) -> Vec<[f32; 2]> {
        let mut r = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        if cw {
            r.reverse();
        }
        r
    }

    fn flat() -> Terrain {
        Terrain::new(50, 50, 4.0, -100.0, -100.0, vec![2.0; 2500])
    }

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
    fn skyline_sees_buildings_in_the_way() {
        let b = Building {
            rings: vec![square(false)],
            roof: vec![],
            base: 2.0,
            height: 10.0,
            ..default()
        };
        let sky = Skyline::from_buildings(&[b], 1.0);
        assert_eq!(sky.top_at(5.0, 5.0), 12.0);
        assert_eq!(sky.top_at(-20.0, 5.0), f32::MIN);
        // Through the building at eye height: blocked; well above the roof: clear.
        let (a, b) = (Vec3::new(-10.0, 3.0, 5.0), Vec3::new(20.0, 3.0, 5.0));
        assert_eq!(sky.obstruction(a, b), Some(12.0));
        assert_eq!(
            sky.obstruction(a + Vec3::Y * 10.0, b + Vec3::Y * 10.0),
            None
        );
        // Past the side of it: clear.
        let (a, b) = (Vec3::new(-10.0, 3.0, 20.0), Vec3::new(20.0, 3.0, 20.0));
        assert_eq!(sky.obstruction(a, b), None);
    }

    #[test]
    fn roads_are_draped_and_valid() {
        let road = Road {
            width: 6.0,
            points: vec![[0.0, 0.0], [30.0, 0.0], [40.0, 20.0]],
        };
        let m = road_data(&road, &flat());
        assert_valid(&m, "road");
        assert!(
            m.positions
                .iter()
                .all(|p| (p[1] - (2.0 + ROAD_LIFT)).abs() < 1e-4)
        );
        // Width preserved on the straight part.
        let (a, b) = (
            Vec3::from_array(m.positions[0]),
            Vec3::from_array(m.positions[3]),
        );
        assert!((a.distance(b) - 6.0).abs() < 1e-3);
    }

    #[test]
    fn lakes_face_up() {
        let lake = Lake {
            y: 12.0,
            vertices: square(true),
            indices: vec![0, 1, 2, 0, 2, 3],
        };
        let m = lake_data(&lake);
        assert_valid(&m, "lake");
    }

    #[test]
    fn platform_and_trees_are_valid() {
        let track = Track::open_line(&[
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, -200.0),
            Vec3::new(20.0, 0.0, -400.0),
        ]);
        let p = Platform {
            s0: 50.0,
            s1: 250.0,
            side: -1.0,
            inner: 1.7,
            outer: 8.0,
        };
        let m = platform_data(&p, &track);
        assert_valid(&m, "platform");
        // Top at platform height, on the left of the track.
        let (lo, hi) = m.bounds();
        assert!(hi.y > RAIL_TOP + PLATFORM_HEIGHT && lo.x < -1.6);
        // The stopping mark stands on the platform, clear of the train.
        let mark = stop_mark_data(&p, &track, 150.0);
        assert_valid(&mark, "stop mark");
        let (lo, hi) = mark.bounds();
        let edge = track.position(150.0).x - p.inner;
        assert!(hi.x <= edge && lo.x > edge - 2.0, "{lo} {hi} {edge}");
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
    fn real_platform_lamps_stand_clear_of_everything() {
        use crate::lineside::test_util::with_real;
        with_real(|around, route| {
            let placed = place_lineside(around, route);
            let poles: Vec<Vec3> = crate::wires::supports(around, &placed.avoid)
                .iter()
                .flat_map(|s| s.poles.iter().map(|p| p.base))
                .collect();
            let areas = passenger_areas(
                around,
                route,
                &placed.avoid.things,
                &poles,
                &placed.avoid.sights,
            );
            assert_eq!(areas.len(), route.platforms.len());
            let second = around.second.unwrap();
            let other = other_lamps(around, &placed.avoid, &poles);
            let all = areas
                .iter()
                .map(|a| (&a.platform, around.track, &a.lamps))
                .chain((around.other_platforms.iter().zip(&other)).map(|(p, l)| (p, second, l)));
            let mut total = 0;
            for (p, track, places) in all {
                assert!((4..=10).contains(&places.len()), "{p:?}: {}", places.len());
                total += places.len();
                let data = lamps_data(p, track, places);
                assert_valid(&data.posts, "lamp posts");
                assert_valid(&data.heads, "lamp heads");
                // Farther out than any train, which is 1.5 m wide on each side.
                for v in data.posts.positions.iter().chain(&data.heads.positions) {
                    let v = Vec3::from_array(*v);
                    for t in [around.track, second] {
                        let away = t.position(t.nearest(v).0).xz().distance(v.xz());
                        assert!(away > 2.0, "{away} m from a track: {v}");
                    }
                }
                for &(a, b) in &placed.avoid.sights {
                    assert!(!data.posts.crosses(a, b), "a lamp of {p:?} hides a signal");
                }
                for at in &data.lights {
                    let near = poles.iter().map(|q| q.xz().distance(at.xz()));
                    assert!(near.fold(f32::INFINITY, f32::min) > 0.2, "{p:?}: in a pole");
                }
            }
            println!("{total} platform lamps");
        });
    }
}
