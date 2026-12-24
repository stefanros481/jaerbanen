//! Overhead line: poles on the right of the tracks with arms over them, and for each track a
//! contact wire, the sagging wire that carries it, and droppers between the two.
//!
//! Heights are above the top of the rails, places beside a track to the right of its centre.

use bevy::camera::visibility::VisibilityRange;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;

use crate::lineside::Surroundings;
use crate::mesh_data::MeshData;
use crate::route::Platform;
use crate::scenery::srgb;
use crate::sky::within_haze;
use crate::track::Track;
use crate::track_mesh::RAIL_TOP;

/// Normal height of the contact wire at a support (m), as in older issues of the technical
/// rules for Norwegian railways (JD 542). The newer system 25 has 5.3 m.
pub const CONTACT_HEIGHT: f32 = 5.6;
/// Height of the carrying wire over the contact wire at a support, and halfway (m).
const CARRIER_RISE: f32 = 1.35;
const CARRIER_RISE_MID: f32 = 0.55;
/// Real wires are 1 cm thick and would flicker.
const WIRE: f32 = 0.03;
const DROPPER: f32 = 0.02;
const DROPPER_SPACING: f32 = 9.0;
/// Droppers are not drawn further away than this (m): they would only flicker.
const DROPPER_RANGE: f32 = 120.0;

/// Longest and shortest distance between two supports (m).
const MAX_SPAN: usize = 55;
const MIN_SPAN: usize = 15;
/// Furthest that a contact wire may be from the centre of its track (m).
const MAX_OFFSET: f32 = 0.38;
/// Sideways offset at the supports of a straight track, to alternate sides (m): it spreads
/// the wear on the pantograph.
const STAGGER: f32 = 0.2;
/// Largest offset at a support, towards the outside of a curve (m).
const MAX_PULL: f32 = 0.3;

/// Distance of a pole from the centre of the track to its left (m).
const POLE_LATERAL: f32 = 3.2;
/// Tracks closer together than this share their poles (m).
const SHARED_POLES: f32 = 7.0;
const POLE_TOP: f32 = 8.3;
const POLE_WIDTH: f32 = 0.24;
const ARM_HEIGHT: f32 = 7.65;
/// Closest that a pole may stand to the things it is given to keep away from (m).
const KEEP_AWAY: f32 = 3.0;
/// A pole closer than this to a line of sight to a signal covers a part of it (m).
const SIGHT_GAP: f32 = 0.3;
/// Most lines of sight that a pole may be in, so that it slides past in front of a signal
/// but does not stay there; and what each costs in poles.
const MAX_SIGHTS: usize = 2;
const SIGHT_COST: f32 = 0.3;
/// Ground that a pole can stand on, relative to the track bed (m).
const GROUND_RANGE: std::ops::RangeInclusive<f32> = -2.5..=1.2;
/// The track is on a bridge where the ground under its middle is this far below the bed (m).
const BRIDGE_DEPTH: f32 = 1.0;
/// Lower end of a pole on a bridge, below the top of the rails (m).
const BRIDGE_FOOT: f32 = 1.0;
/// What a place costs, in poles, where they have to stand on the left of the tracks.
const LEFT_COST: f32 = 1.0;

/// Supports whose meshes are merged into one.
const CHUNK: usize = 8;

/// A pole and the contact wires that hang from its arm.
#[derive(Debug, Clone, PartialEq)]
pub struct Pole {
    /// Middle of the pole at the height of the top of the rails.
    pub base: Vec3,
    /// Horizontal, away from the tracks.
    out: Vec3,
    /// It is fixed to the side of a bridge, not to the ground.
    on_bridge: bool,
    /// Places on the contact wires.
    holds: Vec<Vec3>,
}

/// The poles at one place along the line.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Support {
    pub poles: Vec<Pole>,
    /// Distance along each track and the place of its contact wire: ours, the second one.
    pub contact: [Option<(f32, Vec3)>; 2],
}

impl Support {
    /// Whether a pole stands on the left of ours.
    fn is_on_the_left(&self, ours: &Track) -> bool {
        let right = self.contact[0].map(|(s, _)| ours.right(s));
        right.is_some_and(|right| self.poles.iter().any(|p| p.out.dot(right) < 0.0))
    }
}

/// Furthest from the end of a track that its wire may end (m).
const END_GAP: f32 = 8.0;

/// Sideways offset of the contact wire at a support: alternating on a straight, and to the
/// outside of a curve, where the straight wire then cuts across the centre.
fn offset(track: &Track, s: f32, sign: f32) -> f32 {
    let half = MAX_SPAN as f32 / 2.0;
    let middle = (track.position(s - half) + track.position(s + half)) / 2.0;
    let bend = (middle - track.position(s)).dot(track.right(s));
    let straight = (1.0 - bend.abs() / MAX_PULL).max(0.0);
    (sign * STAGGER * straight - 0.6 * bend).clamp(-MAX_PULL, MAX_PULL)
}

/// Where a contact wire is held at `s`.
fn contact(track: &Track, s: f32, sign: f32) -> (f32, Vec3) {
    let up = Vec3::Y * (RAIL_TOP + CONTACT_HEIGHT);
    let p = track.position(s) + track.right(s) * offset(track, s, sign) + up;
    (s, p)
}

/// How far to the right of the centre of the track at `s` the straight wire from `a` to `b`
/// passes, and how high above the rails.
fn wire_at(track: &Track, a: Vec3, b: Vec3, s: f32) -> (f32, f32) {
    let (centre, along) = (track.position(s), track.tangent(s));
    let u = (centre - a).dot(along) / (b - a).dot(along);
    let p = a + (b - a) * u - centre;
    let right = along.cross(Vec3::Y).normalize_or_zero();
    (p.dot(right), p.y - RAIL_TOP)
}

/// Whether a wire between two supports stays over the track.
fn follows(track: &Track, (s0, a): (f32, Vec3), (s1, b): (f32, Vec3)) -> bool {
    let n = ((s1 - s0) / 5.0).ceil().max(1.0) as usize;
    // In the middle it is furthest off, so that one mostly settles it.
    std::iter::once(n / 2).chain(0..=n).all(|i| {
        let s = s0 + (s1 - s0) * i as f32 / n as f32;
        let (out, up) = wire_at(track, a, b, s);
        out.abs() <= MAX_OFFSET && (up - CONTACT_HEIGHT).abs() < 0.15
    })
}

/// What the poles must keep clear of besides the [`Surroundings`].
#[derive(Default)]
pub struct Avoid {
    /// Things that already stand beside the track.
    pub things: Vec<Vec3>,
    /// Lines from drivers' eyes to signals, at regular distances from each.
    pub sights: Vec<(Vec3, Vec3)>,
}

/// Whether a pole at `s` and `lateral` beside a track is clear of the furniture and the edges
/// of this platform.
fn platform_allows(p: &Platform, s: f32, lateral: f32) -> bool {
    let out = lateral * p.side;
    if !(p.s0 - 1.0..p.s1 + 1.0).contains(&s) || !(p.inner - 1.0..p.outer + 0.5).contains(&out) {
        return true;
    }
    // Shelter and name board stand around the middle.
    let along = s - (p.s0.max(0.0) + p.s1) / 2.0;
    let furniture = (-5.5..10.0).contains(&along);
    let inside = (p.s0 + 1.0..p.s1 - 1.0).contains(&s);
    inside && (p.inner + 1.2..p.outer - 0.3).contains(&out) && !furniture
}

/// Number of lines of sight that a pole at `p` is in.
fn covers(avoid: &Avoid, p: Vec3) -> usize {
    let at = p.xz();
    let crosses = |(a, b): &&(Vec3, Vec3)| {
        let (a, b) = (a.xz(), b.xz());
        let u = ((at - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
        at.distance(a + (b - a) * u) < POLE_WIDTH / 2.0 + SIGHT_GAP
    };
    avoid.sights.iter().filter(crosses).count()
}

/// Whether a pole can stand at `p`, on the ground or on a bridge.
fn is_clear(around: &Surroundings, avoid: &Avoid, p: Vec3, on_bridge: bool) -> bool {
    let at = p.xz();
    let beside = |track: &Track, platforms: &[Platform]| {
        let (s, out) = track.nearest(p);
        track.position(s).xz().distance(at) > POLE_LATERAL - 0.1
            && platforms.iter().all(|pl| platform_allows(pl, s, out))
    };
    let ground = around.terrain.height_at(p.x, p.z);
    (on_bridge || GROUND_RANGE.contains(&(ground - (p.y - RAIL_TOP))))
        && !around.is_built_or_grown(p, 1.0)
        && beside(around.track, around.platforms)
        && around
            .second
            .is_none_or(|second| beside(second, around.other_platforms))
        && avoid
            .things
            .iter()
            .all(|t| t.xz().distance(at) >= KEEP_AWAY)
        && covers(avoid, p) <= MAX_SIGHTS
}

/// Where a support may stand: at a distance along the second track, with what is beside it on
/// ours, or along ours where that is the only one.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Place {
    Second(f32),
    Ours(f32),
}

/// A place every metre, along the outer one of the tracks. Where the second track ends before
/// ours, they go on along ours.
fn places(around: &Surroundings) -> Vec<Place> {
    let ours = around.track.length();
    let metres = |length: f32| (0..=(length - 1.0) as usize).map(|s| s as f32);
    let Some(second) = around.second else {
        return metres(ours).map(Place::Ours).collect();
    };
    let mut places: Vec<Place> = metres(second.length()).map(Place::Second).collect();
    let beside = |s: f32| around.track.nearest(second.position(s)).0;
    if ours - beside(second.length()) > END_GAP {
        let from = beside((places.len() - 1) as f32);
        let on = (1..).map(|i| from + i as f32);
        places.extend(on.take_while(|s| *s <= ours - 1.0).map(Place::Ours));
    }
    places
}

/// The poles at a place, if there is room for them, for a stagger to either side.
fn support(around: &Surroundings, avoid: &Avoid, place: Place) -> Option<[Support; 2]> {
    let pole_at = |track: &Track, s: f32, side: f32| {
        let (centre, out) = (track.position(s), track.right(s) * side);
        let base = centre + out * POLE_LATERAL + Vec3::Y * RAIL_TOP;
        let below = |p: Vec3| centre.y - around.terrain.height_at(p.x, p.z);
        let on_bridge = below(centre) > BRIDGE_DEPTH && below(base) > BRIDGE_DEPTH;
        is_clear(around, avoid, base, on_bridge).then_some(Pole {
            base,
            out,
            on_bridge,
            holds: Vec::new(),
        })
    };
    let pole = |track: &Track, s: f32| pole_at(track, s, 1.0);
    // Distances along ours and the second track, and the poles with the wires on each.
    let (at, poles) = match (place, around.second) {
        (Place::Second(s), Some(second)) => {
            let (s1, apart) = around.track.nearest(second.position(s));
            if s1 <= 0.0 {
                // The second track is longer than ours at Stavanger.
                ([None, Some(s)], vec![(pole(second, s)?, vec![1])])
            } else if apart > SHARED_POLES {
                let poles = [
                    (pole(around.track, s1)?, vec![0]),
                    (pole(second, s)?, vec![1]),
                ];
                ([Some(s1), Some(s)], poles.into())
            } else {
                let shared = pole(second, s).or_else(|| pole_at(around.track, s1, -1.0))?;
                ([Some(s1), Some(s)], vec![(shared, vec![1, 0])])
            }
        }
        (Place::Second(s) | Place::Ours(s), _) => {
            let pole = pole(around.track, s).or_else(|| pole_at(around.track, s, -1.0))?;
            ([Some(s), None], vec![(pole, vec![0])])
        }
    };
    let tracks = [Some(around.track), around.second];
    Some([1.0, -1.0].map(|sign| {
        let contact = [0, 1].map(|k| Some(contact(tracks[k]?, at[k]?, sign)));
        let hang = |(pole, wires): &(Pole, Vec<usize>)| Pole {
            holds: wires.iter().filter_map(|&k| Some(contact[k]?.1)).collect(),
            ..pole.clone()
        };
        Support {
            poles: poles.iter().map(hang).collect(),
            contact,
        }
    }))
}

/// Whether the wires can run from one support to the next.
fn connects(around: &Surroundings, a: &Support, b: &Support) -> bool {
    let tracks = [Some(around.track), around.second];
    (0..2).all(|k| match (tracks[k], a.contact[k], b.contact[k]) {
        (Some(track), Some(from), Some(to)) => to.0 > from.0 && follows(track, from, to),
        // Our wire starts here.
        (_, None, Some(to)) => to.0 <= END_GAP,
        // The second track runs into ours here.
        (Some(track), Some(from), None) => from.0 >= track.length() - END_GAP,
        _ => true,
    })
}

/// The supports of the whole line, as few as possible: never more than [`MAX_SPAN`] apart, and
/// closer in curves. Empty if there is no way to do it.
pub fn supports(around: &Surroundings, avoid: &Avoid) -> Vec<Support> {
    let along = places(around);
    let places: Vec<Option<[Support; 2]>> = (along.iter())
        .map(|&place| support(around, avoid, place))
        .collect();
    // What the poles at each place cost, whichever way the stagger is.
    let price = |here: &[Support; 2]| {
        let poles = &here[0].poles;
        let sights: usize = poles.iter().map(|p| covers(avoid, p.base)).sum();
        let left = here[0].is_on_the_left(around.track);
        1.0 + SIGHT_COST * sights as f32 + LEFT_COST * f32::from(left)
    };
    // Cheapest way to each place, and where it comes from.
    let mut best = vec![[(f32::INFINITY, 0); 2]; places.len()];
    for s in 0..places.len() {
        let Some(both) = &places[s] else {
            continue;
        };
        let price = price(both);
        for (k, here) in both.iter().enumerate() {
            if s <= END_GAP as usize {
                best[s][k].0 = 0.0;
            }
            for from in s.saturating_sub(MAX_SPAN)..=s.saturating_sub(MIN_SPAN) {
                // One more support, and a little for uneven spans.
                let short = 1.0 - (s - from) as f32 / MAX_SPAN as f32;
                let cost = best[from][1 - k].0 + price + short * short;
                if cost < best[s][k].0
                    && let Some(there) = &places[from]
                    && connects(around, &there[1 - k], here)
                {
                    best[s][k] = (cost, from);
                }
            }
        }
    }
    // Where the second track has ended, only the places along ours are at the end.
    let joined = matches!(along.last(), Some(Place::Ours(_)));
    let at_end = |s: &usize| match (along[*s], around.second) {
        (Place::Second(s), Some(second)) => !joined && s >= second.length() - END_GAP,
        (Place::Second(s) | Place::Ours(s), _) => s >= around.track.length() - END_GAP,
    };
    let ends = (0..places.len())
        .filter(at_end)
        .flat_map(|s| [(s, 0), (s, 1)])
        .filter(|&(s, k)| best[s][k].0.is_finite());
    let Some((mut s, mut k)) = ends.min_by(|a, b| best[a.0][a.1].0.total_cmp(&best[b.0][b.1].0))
    else {
        return Vec::new();
    };
    let mut line = Vec::new();
    loop {
        line.extend(places[s].as_ref().map(|both| both[k].clone()));
        if best[s][k].0 == 0.0 {
            break;
        }
        (s, k) = (best[s][k].1, 1 - k);
    }
    line.reverse();
    line
}

/// Adds a pole with its arm and what holds the wires.
fn push_pole(m: &mut MeshData, pole: &Pole, ground: f32) {
    let Pole {
        base,
        out,
        on_bridge,
        holds,
    } = pole;
    let along = out.cross(Vec3::Y);
    let axes = [*out, Vec3::Y, along];
    let foot = if *on_bridge {
        // Brackets reach for the side of the bridge.
        for down in [0.35, 0.8] {
            let at = *base - Vec3::Y * down;
            m.push_beam(at, at - *out * 1.4, 0.14, 0.14);
        }
        *base - Vec3::Y * BRIDGE_FOOT
    } else {
        Vec3::new(base.x, ground - 0.5, base.z)
    };
    m.push_beam(foot, *base + Vec3::Y * POLE_TOP, POLE_WIDTH, POLE_WIDTH);
    let reach = |p: Vec3| (*base - p).dot(*out);
    let longest = holds.iter().map(|p| reach(*p)).fold(0.0, f32::max) + 0.4;
    let arm = *base + Vec3::Y * ARM_HEIGHT;
    m.push_beam(arm, arm - *out * longest, 0.12, 0.14);
    m.push_beam(
        *base + Vec3::Y * (POLE_TOP - 0.1),
        arm - *out * (0.7 * longest),
        0.05,
        0.05,
    );
    for &p in holds {
        let top = *base + Vec3::Y * ARM_HEIGHT - *out * reach(p);
        // The tube beside the wire, and the thin arm from it that keeps the wire in place.
        let tube = |up: f32| p + *out * 0.95 + Vec3::Y * up;
        m.push_beam(
            Vec3::new(tube(0.0).x, top.y, tube(0.0).z),
            tube(0.35),
            0.06,
            0.06,
        );
        m.push_beam(tube(0.4), p + Vec3::Y * 0.03, 0.04, 0.04);
        let carrier = p.y + CARRIER_RISE;
        m.push_beam(top, Vec3::new(top.x, carrier, top.z), 0.05, 0.05);
    }
    m.fill_color(srgb(0.50, 0.52, 0.53));
    // Insulators.
    for &p in holds {
        let up = Vec3::Y * (CARRIER_RISE + 0.35);
        m.push_oriented_box(p + up, axes, Vec3::new(0.08, 0.17, 0.08));
        let half = Vec3::new(0.17, 0.08, 0.08);
        let beside = p + *out * (reach(p) - POLE_WIDTH / 2.0 - 0.3);
        m.push_oriented_box(
            Vec3::new(beside.x, arm.y, beside.z),
            axes,
            half + Vec3::Y * 0.03,
        );
    }
    m.fill_color(srgb(0.35, 0.20, 0.14));
}

/// Place on the carrying wire above the contact wire from `a` to `b`, `u` of the way.
fn carrier_at(a: Vec3, b: Vec3, u: f32) -> Vec3 {
    let sag = 4.0 * u * (1.0 - u) * (CARRIER_RISE - CARRIER_RISE_MID);
    a.lerp(b, u) + Vec3::Y * (CARRIER_RISE - sag)
}

/// Adds the contact wire and the carrying wire from one support to the next.
fn push_wires(m: &mut MeshData, a: Vec3, b: Vec3) {
    const PARTS: usize = 8;
    m.push_beam(a, b, WIRE, WIRE);
    for i in 0..PARTS {
        let at = |i: usize| carrier_at(a, b, i as f32 / PARTS as f32);
        m.push_beam(at(i), at(i + 1), WIRE, WIRE);
    }
}

fn push_droppers(m: &mut MeshData, a: Vec3, b: Vec3) {
    let n = (a.distance(b) / DROPPER_SPACING).round().max(2.0) as usize;
    for i in 0..n {
        let u = (i as f32 + 0.5) / n as f32;
        m.push_beam(a.lerp(b, u), carrier_at(a, b, u), DROPPER, DROPPER);
    }
}

/// The wires between neighbouring supports, as (from, to) on the contact wire.
pub fn spans(pair: &[Support]) -> impl Iterator<Item = (Vec3, Vec3)> {
    (0..2).filter_map(|k| Some((pair[0].contact[k]?.1, pair[1].contact[k]?.1)))
}

/// Meshes of the overhead line, in pieces along the line.
#[derive(Default, Debug)]
pub struct WiresData {
    pub poles: Vec<MeshData>,
    pub wires: Vec<MeshData>,
    /// One for each pair of supports, to be left out at a distance.
    pub droppers: Vec<MeshData>,
}

pub fn wires_data(around: &Surroundings, supports: &[Support]) -> WiresData {
    let mut data = WiresData::default();
    for chunk in supports.chunks(CHUNK) {
        let mut m = MeshData::default();
        for pole in chunk.iter().flat_map(|s| &s.poles) {
            let ground = around.terrain.height_at(pole.base.x, pole.base.z);
            push_pole(&mut m, pole, ground);
        }
        data.poles.push(m);
    }
    let dark = srgb(0.16, 0.15, 0.14);
    let pairs: Vec<_> = supports.windows(2).collect();
    for chunk in pairs.chunks(CHUNK) {
        let mut m = MeshData::default();
        for (a, b) in chunk.iter().flat_map(|pair| spans(pair)) {
            push_wires(&mut m, a, b);
        }
        m.fill_color(dark);
        data.wires.push(m);
    }
    for pair in pairs {
        let mut m = MeshData::default();
        for (a, b) in spans(pair) {
            push_droppers(&mut m, a, b);
        }
        m.fill_color(dark);
        data.droppers.push(m);
    }
    data
}

/// Spawns the overhead line and returns where its poles stand.
pub fn spawn_wires(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    material: &Handle<StandardMaterial>,
    around: &Surroundings,
    avoid: &Avoid,
) -> Vec<Vec3> {
    let supports = supports(around, avoid);
    if supports.is_empty() {
        warn!("no room for the poles of the overhead line");
        return Vec::new();
    }
    let data = wires_data(around, &supports);
    let mut mesh = |m: MeshData| {
        (
            Mesh3d(meshes.add(m.into_mesh())),
            MeshMaterial3d(material.clone()),
        )
    };
    for m in data.poles {
        commands.spawn((within_haze(&m), mesh(m)));
    }
    // Shadows of something this thin would only flicker.
    for m in data.wires {
        commands.spawn((within_haze(&m), mesh(m), NotShadowCaster));
    }
    for m in data.droppers {
        let near = VisibilityRange {
            use_aabb: true,
            ..VisibilityRange::abrupt(0.0, DROPPER_RANGE)
        };
        commands.spawn((mesh(m), NotShadowCaster, near));
    }
    let poles = supports.iter().flat_map(|s| &s.poles);
    poles.map(|pole| pole.base).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::{anchor, chase_pose};
    use crate::lineside::test_util::with_real;
    use crate::mesh_data::test_util::assert_valid;
    use crate::nearby::Nearby;
    use crate::route::Features;
    use crate::scenery::{Skyline, place_lineside};
    use crate::signal_masts::masts_data;
    use crate::terrain::Terrain;
    use crate::train::{Train, head_limits};

    fn with_line(check: impl Fn(&Surroundings, &Avoid, &[Support])) {
        with_real(|around, route| {
            let avoid = place_lineside(around, route).avoid;
            let line = supports(around, &avoid);
            assert!(!line.is_empty(), "no way to place the poles");
            check(around, &avoid, &line);
        });
    }

    /// The supports of track `k` as (distance along it, contact wire).
    fn held(line: &[Support], k: usize) -> Vec<(f32, Vec3)> {
        line.iter().filter_map(|s| s.contact[k]).collect()
    }

    #[test]
    fn real_wires_follow_both_tracks_from_end_to_end() {
        with_line(|around, _, line| {
            for (k, track) in [around.track, around.second.unwrap()].iter().enumerate() {
                let held = held(line, k);
                assert!(held[0].0 <= END_GAP);
                assert!(held[held.len() - 1].0 >= track.length() - END_GAP);
                let mut widest = 0.0_f32;
                for w in held.windows(2) {
                    let ((s0, a), (s1, b)) = (w[0], w[1]);
                    assert!((10.0..60.0).contains(&(s1 - s0)), "{s0} to {s1}");
                    let mut s = s0;
                    while s < s1 {
                        let (out, up) = wire_at(track, a, b, s);
                        widest = widest.max(out.abs());
                        assert!(out.abs() < 0.4, "{out} m from the centre at {s}");
                        // The carriages are 4 m high, the pantograph reaches 5.6 m.
                        assert!((up - CONTACT_HEIGHT).abs() < 0.16, "{up} m high at {s}");
                        s += 1.0;
                    }
                }
                assert!(widest > STAGGER * 0.9, "no stagger: {widest}");
            }
        });
    }

    #[test]
    fn beyond_the_second_track_the_wires_go_on_over_ours_alone() {
        with_line(|around, _, line| {
            let track = around.track;
            let second = around.second.unwrap();
            let join = track.nearest(second.position(second.length())).0;
            let both = line.iter().filter(|s| s.contact[1].is_some()).count();
            // One end, and no poles for a track that is not there.
            assert!(line[..both].iter().all(|s| s.contact[1].is_some()));
            assert!(line[both..].iter().all(|s| s.poles.len() == 1));
            assert!(line.len() > both + 80, "{both} of {}", line.len());
            let last = line[both - 1].contact[0].unwrap().0;
            assert!((join - 10.0..=join).contains(&last), "{last}");
            // All the way to Bryne, with no longer span than anywhere else.
            assert!(track.length() > 29_600.0);
            let ours = held(line, 0);
            assert!(ours[ours.len() - 1].0 > track.length() - END_GAP);
            assert!(ours.windows(2).all(|w| w[1].0 - w[0].0 < 57.0));
            for support in &line[both..] {
                let (s, _) = support.contact[0].unwrap();
                let away = track.position(s).xz().distance(support.poles[0].base.xz());
                assert!((away - POLE_LATERAL).abs() < 0.01, "{away} m at {s}");
            }
        });
    }

    #[test]
    fn real_poles_stand_clear_of_everything() {
        with_line(|around, avoid, line| {
            let mut own = 0;
            for support in line {
                own += support.poles.len() - 1;
                for pole in &support.poles {
                    let p = pole.base;
                    assert!(!around.is_built_or_grown(p, 0.3), "{p}");
                    for thing in &avoid.things {
                        assert!(thing.xz().distance(p.xz()) >= KEEP_AWAY, "{p}: {thing}");
                    }
                    let ground = around.terrain.height_at(p.x, p.z);
                    let mut m = MeshData::default();
                    push_pole(&mut m, pole, ground);
                    assert_valid(&m, "pole");
                    assert!(pole.on_bridge || m.bounds().0.y < ground, "floating at {p}");
                    // Up to the wires, nothing comes near a train on either track.
                    for v in m.positions.iter().map(|v| Vec3::from_array(*v)) {
                        for track in [around.track, around.second.unwrap()] {
                            let away = track.position(track.nearest(v).0).xz().distance(v.xz());
                            assert!(
                                away > 2.5
                                    || !(p.y - 0.2..p.y + CONTACT_HEIGHT - 0.1).contains(&v.y),
                                "{v} is {away} m from the centre"
                            );
                        }
                    }
                }
            }
            // At Stavanger and around Paradis the tracks are far apart.
            assert!(
                (10..35).contains(&own),
                "{own} supports with separate poles"
            );
        });
    }

    #[test]
    fn real_signals_stay_in_view_past_the_poles_and_wires() {
        with_real(|around, route| {
            let placed = place_lineside(around, route);
            let data = wires_data(around, &supports(around, &placed.avoid));
            let mut overhead = MeshData::default();
            for m in data.poles.into_iter().chain(data.wires) {
                overhead.append(m);
            }
            for (i, mast) in placed.masts.iter().enumerate() {
                let others = [&placed.masts[..i], &placed.masts[i + 1..]].concat();
                let mut all = overhead.clone();
                all.append(placed.posts.frame.clone());
                all.append(placed.boards.frame.clone());
                all.append(masts_data(around, &others).frame);
                let sights = crate::signal_masts::sight_lines(around, &[*mast]);
                // One distance in 26 each for a few poles and an arm sliding past.
                let hidden: Vec<usize> = (0..sights.len())
                    .filter(|&i| all.crosses(sights[i].0, sights[i].1))
                    .map(|i| 50 + 10 * i)
                    .collect();
                assert!(hidden.len() <= 4, "{mast:?} hidden at {hidden:?} m");
            }
        });
    }

    #[test]
    fn the_chase_camera_never_meets_a_pole() {
        with_line(|around, _, line| {
            let (lo, hi) = head_limits(around.track).unwrap();
            let poles: Vec<Vec3> = line
                .iter()
                .flat_map(|s| s.poles.iter().map(|p| p.base))
                .collect();
            let mut head_s = lo;
            while head_s < hi {
                for (dir, speed) in [(1.0, 0.0), (1.0, 28.0), (-1.0, 0.0), (-1.0, -28.0)] {
                    let train = Train { head_s, speed };
                    let a = anchor(around.track, &train, dir);
                    let (eye, _) = chase_pose(&a, speed, 1.0, 0.0, 0.0);
                    for p in &poles {
                        let near = p.xz().distance(eye.xz()) < 1.5;
                        assert!(!near, "pole {p} at the camera {eye}, head at {head_s}");
                    }
                }
                head_s += 2.0;
            }
        });
    }

    #[test]
    fn real_meshes_are_valid_and_droppers_hang_between_the_wires() {
        with_line(|around, _, line| {
            let data = wires_data(around, line);
            assert_eq!(data.droppers.len(), line.len() - 1);
            for m in data.poles.iter().chain(&data.wires).chain(&data.droppers) {
                assert_valid(m, "overhead line");
                assert_eq!(m.colors.len(), m.positions.len());
            }
        });
        let (a, b) = (Vec3::ZERO, Vec3::X * 50.0);
        assert!((carrier_at(a, b, 0.0).y - CARRIER_RISE).abs() < 1e-5);
        assert!((carrier_at(a, b, 0.5).y - CARRIER_RISE_MID).abs() < 1e-5);
    }

    #[test]
    fn a_single_straight_track_gets_long_spans_and_a_stagger() {
        let track = Track::open_line(&[Vec3::ZERO, Vec3::Z * -300.0, Vec3::Z * -600.0]);
        let terrain = Terrain::new(2, 2, 4000.0, -2000.0, -2000.0, vec![0.0; 4]);
        let features = Features::default();
        let skyline = Skyline::from_buildings(&[], 2.0);
        let platform = Platform {
            s0: 200.0,
            s1: 400.0,
            side: 1.0,
            inner: 1.7,
            outer: 6.0,
        };
        let around = Surroundings {
            track: &track,
            second: None,
            platforms: &[platform],
            other_platforms: &[],
            near: &Nearby::new(&features),
            terrain: &terrain,
            skyline: &skyline,
        };
        let line = supports(&around, &Avoid::default());
        assert!((12..=14).contains(&line.len()), "{}", line.len());
        for w in line.windows(2) {
            let side = |s: &Support| s.contact[0].unwrap().1.x;
            assert!((side(&w[0]) + side(&w[1])).abs() < 1e-3, "alternating");
            assert!((side(&w[0]).abs() - STAGGER).abs() < 1e-3);
        }
        // A thing in the way of a pole moves it.
        let avoid = Avoid {
            things: vec![line[3].poles[0].base],
            ..default()
        };
        let moved = supports(&around, &avoid);
        assert!(!moved.is_empty() && moved != line);
    }
}
