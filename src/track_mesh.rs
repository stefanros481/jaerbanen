//! Procedural railway geometry (ballast, sleepers, rails) swept along a [`Track`].
//! Units are metres, Y is up.

use bevy::camera::visibility::VisibilityRange;
use bevy::prelude::*;

use crate::ground_textures::{BALLAST_TILE, ballast_material, vary_colours};
use crate::mesh_data::MeshData;
use crate::rain::{Soaks, WET_BALLAST, WET_SLEEPERS};
use crate::sky::within_haze;
use crate::track::Track;

pub const GAUGE: f32 = 1.435;
const BALLAST_TOP: f32 = 0.30;
const BALLAST_BASE: f32 = -0.05;
const BED_HALF_WIDTH: f32 = 1.8;
const SLEEPER_HEIGHT: f32 = 0.20;
/// Height of the top of the rail head above the ground origin.
pub const RAIL_TOP: f32 = BALLAST_TOP + SLEEPER_HEIGHT + 0.17;
const SLEEPER_WIDTH: f32 = 2.6;
const SLEEPER_LENGTH: f32 = 0.25;
const SLEEPER_SPACING: f32 = 0.6;
/// Spacing of the cross-sections of rails and ballast (m). In a curve of 280 m the straight
/// pieces between them are less than 2 mm off.
const RING_STEP: f32 = 2.0;
/// Sleepers are not drawn further away than this (m): they are too small to tell apart.
const SLEEPER_RANGE: f32 = 1000.0;
/// Side of the square cells that the track is cut into for drawing (m).
const PIECE: f32 = 128.0;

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
            let v = s / BALLAST_TILE;
            mesh.push_vertex(to_world(a), normal, Vec2::new(a.x / BALLAST_TILE, v));
            mesh.push_vertex(to_world(b), normal, Vec2::new(b.x / BALLAST_TILE, v));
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
        Vec2::new(-BED_HALF_WIDTH, BALLAST_BASE),
        Vec2::new(BED_HALF_WIDTH, BALLAST_BASE),
        Vec2::new(1.2, BALLAST_TOP),
        Vec2::new(-1.2, BALLAST_TOP),
    ];
    let mut mesh = extrude(&profile, track, RING_STEP);
    if !track.is_closed() {
        // Close the bed off at both ends of an open line.
        for (s, sign) in [(0.0, -1.0), (track.length(), 1.0)] {
            let (p, r) = (track.position(s), track.right(s));
            let c = profile.map(|v| p + r * v.x + Vec3::Y * v.y);
            mesh.push_quad(c, track.tangent(s) * sign);
        }
    }
    mesh.fill_color([1.0; 4]);
    vary_colours(&mut mesh, 0, 0.15);
    mesh
}

/// Distance from the end of an open line to the face of its buffer stop.
pub const BUFFER_FACE: f32 = 0.6;

/// Buffer stop just beyond one end of an open line, as (steel, red, white) meshes.
/// `at_start` selects the stop at `s = 0`, otherwise the one at `s = length`.
pub fn buffer_stop_data(track: &Track, at_start: bool) -> (MeshData, MeshData, MeshData) {
    let s = if at_start { 0.0 } else { track.length() };
    let out = if at_start {
        -track.tangent(s)
    } else {
        track.tangent(s)
    };
    let out = Vec3::new(out.x, 0.0, out.z).normalize();
    let right = out.cross(Vec3::Y).normalize();
    let base = track.position(s) + out * BUFFER_FACE;
    let at = |x: f32, y: f32, d: f32| base + right * x + Vec3::Y * y + out * d;
    let axes = [right, Vec3::Y, out];

    let (mut steel, mut red, mut white) = Default::default();
    let beam_y = RAIL_TOP + 1.0;
    // Red beam with white stripes on the face, and two buffers pointing at the line.
    MeshData::push_oriented_box(
        &mut red,
        at(0.0, beam_y, 0.35),
        axes,
        Vec3::new(1.4, 0.2, 0.15),
    );
    for x in [-0.95_f32, -0.32, 0.32, 0.95] {
        MeshData::push_oriented_box(
            &mut white,
            at(x, beam_y, 0.19),
            axes,
            Vec3::new(0.14, 0.2, 0.01),
        );
    }
    for x in [-0.875_f32, 0.875] {
        MeshData::push_cylinder(&mut steel, at(x, beam_y, 0.0), out, 0.2, 0.4, 16);
        // Post down to the rail and a raking strut back to the ground.
        MeshData::push_beam(
            &mut steel,
            at(x, RAIL_TOP - 0.17, 0.4),
            at(x, beam_y - 0.2, 0.4),
            0.18,
            0.18,
        );
        MeshData::push_beam(
            &mut steel,
            at(x, RAIL_TOP - 0.17, 2.8),
            at(x, beam_y - 0.1, 0.55),
            0.16,
            0.16,
        );
    }
    (steel, red, white)
}

/// Closest that the end of a track with a buffer stop may be to another track (m): there is room
/// for a train on that.
const BUFFER_ROOM: f32 = 3.2;

/// Whether a track runs into the `other` one at its start or end, so that no buffer stop
/// belongs there.
fn ends_in(track: &Track, at_start: bool, other: &Track) -> bool {
    let end = track.position(if at_start { 0.0 } else { track.length() });
    let nearest = other.position(other.nearest(end).0);
    nearest.xz().distance(end.xz()) < BUFFER_ROOM
}

/// How far the bed of a track goes down where it runs into another one (m): two beds at the
/// same height would flicker.
const BED_SINK: f32 = 0.02;

/// Lowers the `ballast` of a track where it reaches into the bed of the `other` one.
fn sink_joining_bed(ballast: &mut MeshData, other: &Track) {
    for v in &mut ballast.positions {
        let p = Vec3::from_array(*v);
        let nearest = other.position(other.nearest(p).0);
        if nearest.xz().distance(p.xz()) < BED_HALF_WIDTH {
            v[1] -= BED_SINK;
        }
    }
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
    let half = Vec3::new(
        SLEEPER_WIDTH / 2.0,
        SLEEPER_HEIGHT / 2.0,
        SLEEPER_LENGTH / 2.0,
    );

    for i in 0..count {
        let s = i as f32 * spacing;
        let t = track.tangent(s);
        let r = track.right(s);
        let centre = track.position(s) + Vec3::Y * (BALLAST_TOP + half.y);
        mesh.push_oriented_box(centre, [r, Vec3::Y, t], half);
    }
    (mesh, count)
}

/// Spawns the given tracks, all of the same materials.
pub fn spawn_tracks(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    tracks: &[&Track],
) {
    let ballast_mat = materials.add(ballast_material(images));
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

    let red = materials.add(StandardMaterial {
        base_color: Color::srgb(0.75, 0.08, 0.06),
        perceptual_roughness: 0.6,
        ..default()
    });
    let white = materials.add(StandardMaterial {
        base_color: Color::srgb(0.92, 0.92, 0.90),
        perceptual_roughness: 0.6,
        ..default()
    });
    let ours = tracks.first().copied();
    commands.spawn(Soaks::new(&ballast_mat, WET_BALLAST));
    commands.spawn(Soaks::new(&sleeper_mat, WET_SLEEPERS));
    for track in tracks {
        for part in sleepers_data(track).0.split(PIECE) {
            commands.spawn((
                Mesh3d(meshes.add(part.into_mesh())),
                MeshMaterial3d(sleeper_mat.clone()),
                VisibilityRange {
                    use_aabb: true,
                    ..VisibilityRange::abrupt(0.0, SLEEPER_RANGE)
                },
            ));
        }
    }
    let mut spawn = |m: MeshData, mat: &Handle<StandardMaterial>| {
        for part in m.split(PIECE) {
            commands.spawn((
                within_haze(&part),
                Mesh3d(meshes.add(part.into_mesh())),
                MeshMaterial3d(mat.clone()),
            ));
        }
    };

    for (i, track) in tracks.iter().enumerate() {
        let mut ballast = ballast_data(track);
        // The first track is ours; another one may run into it.
        let joined =
            |at_start: &bool| ours.is_some_and(|ours| i > 0 && ends_in(track, *at_start, ours));
        if let Some(ours) = ours.filter(|_| [true, false].iter().any(joined)) {
            sink_joining_bed(&mut ballast, ours);
        }
        spawn(ballast, &ballast_mat);
        let (mut rails, right) = rails_data(track);
        rails.append(right);
        spawn(rails, &rail_mat);
        if !track.is_closed() {
            for at_start in [true, false].into_iter().filter(|at| !joined(at)) {
                let (steel_m, red_m, white_m) = buffer_stop_data(track, at_start);
                for (m, mat) in [(steel_m, &rail_mat), (red_m, &red), (white_m, &white)] {
                    spawn(m, mat);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh_data::test_util::assert_valid;

    fn open_track() -> Track {
        Track::open_line(&[
            Vec3::ZERO,
            Vec3::new(0.0, 1.0, -200.0),
            Vec3::new(80.0, 2.0, -400.0),
            Vec3::new(200.0, 2.0, -500.0),
        ])
    }

    #[test]
    fn splitting_keeps_every_triangle() {
        let whole = ballast_data(&open_track());
        let parts = whole.split(PIECE);
        assert!(parts.len() > 3);
        let corners = |m: &MeshData| -> Vec<[u32; 3]> {
            let corner = |i: &u32| m.positions[*i as usize].map(f32::to_bits);
            m.indices.iter().map(corner).collect()
        };
        for p in &parts {
            assert_valid(p, "piece of ballast");
        }
        let sorted = |mut v: Vec<[[u32; 3]; 3]>| {
            v.sort_unstable();
            v
        };
        let triangles = |m: &MeshData| corners(m).as_chunks::<3>().0.to_vec();
        assert_eq!(
            sorted(triangles(&whole)),
            sorted(parts.iter().flat_map(triangles).collect())
        );
    }

    #[test]
    fn open_line_meshes_are_valid() {
        let track = open_track();
        assert_valid(&ballast_data(&track), "open ballast");
        let (l, r) = rails_data(&track);
        assert_valid(&l, "open left rail");
        assert_valid(&r, "open right rail");
        for at_start in [true, false] {
            let (a, b, c) = buffer_stop_data(&track, at_start);
            for (m, what) in [(a, "steel"), (b, "red"), (c, "white")] {
                assert_valid(&m, what);
            }
        }
    }

    #[test]
    fn buffer_stops_sit_just_beyond_the_ends() {
        let track = open_track();
        for (at_start, s) in [(true, 0.0), (false, track.length())] {
            let (_, red, _) = buffer_stop_data(&track, at_start);
            let (lo, hi) = red.bounds();
            let centre = (lo + hi) / 2.0;
            let end = track.position(s);
            let beyond = (centre - end).dot(track.tangent(s)) * if at_start { -1.0 } else { 1.0 };
            assert!(beyond > 0.5 && beyond < 1.5, "beyond {beyond}");
        }
    }

    #[test]
    fn a_track_that_runs_into_ours_ends_under_its_rails() {
        use crate::lineside::test_util::{JOIN, short_second_track};
        let (track, route) = short_second_track(JOIN);
        let second = route.second_track.unwrap();
        assert!(ends_in(&second, false, &track) && !ends_in(&second, true, &track));
        let whole = ballast_data(&second);
        let mut sunk = whole.clone();
        sink_joining_bed(&mut sunk, &track);
        assert_valid(&sunk, "joining ballast");
        let near_ours = |v: Vec3| {
            let (s, _) = track.nearest(v);
            (track.position(s).xz().distance(v.xz()), track.position(s).y)
        };
        for (a, b) in whole.positions.iter().zip(&sunk.positions) {
            let (away, _) = near_ours(Vec3::from_array(*b));
            assert!(away > 1.8 || a[1] - b[1] > 0.9 * BED_SINK, "{b:?}");
            assert!(away < 1.8 || a == b, "{b:?}");
        }
        let (left, right) = rails_data(&second);
        let all = [left, right, sunk, sleepers_data(&second).0];
        for v in all.iter().flat_map(|m| &m.positions) {
            let v = Vec3::from_array(*v);
            let (away, height) = near_ours(v);
            assert!(away > 1.8 || v.y < height + RAIL_TOP + 0.01, "{v}");
        }
        // The committed one has a buffer stop at Stavanger, and runs into ours after Skeiane.
        let (track, route) = crate::route::load_route(crate::route::ASSET_DIR.as_ref()).unwrap();
        let second = route.second_track.unwrap();
        assert!([true, false].map(|start| ends_in(&second, start, &track)) == [false, true]);
    }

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
