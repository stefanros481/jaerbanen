//! Finding places beside the track for posts, boards and signals: clear of everything on the
//! map, and in view of the drivers they are for.

use bevy::prelude::*;

use crate::nearby::Nearby;
use crate::route::{Platform, Road};
use crate::scenery::Skyline;
use crate::terrain::Terrain;
use crate::track::Track;
use crate::track_mesh::RAIL_TOP;

/// Ground that a post can stand on, relative to the track bed (m).
const GROUND_RANGE: std::ops::RangeInclusive<f32> = -2.5..=1.2;
/// More than half the width of the widest road and the radius of the largest tree (m).
const REACH: f32 = 12.0;
/// Radius of a tree's crown relative to its height.
pub const TREE_SPREAD: f32 = 0.36;

/// Where the crown of a tree starts, as a share of its height. Below it the trunk is too thin to
/// hide anything. The branches of conifers (kind 0) hang almost to the ground.
pub fn crown_start(kind: usize) -> f32 {
    if kind == 0 { 0.035 } else { 0.15 }
}

/// Height of the driver's eye above the rails (m).
const EYE_HEIGHT: f32 = 3.0;

/// Distances from which a driver should see a signal or a board (m).
const SIGHT_DISTANCES: [f32; 6] = [50.0, 100.0, 150.0, 200.0, 250.0, 300.0];
/// How far beyond its nominal place a signal or a board may stand (m).
pub const MAX_SHIFT: f32 = 5.0;
/// Closest that two things beside the track may stand (m).
pub const SPACING: f32 = 4.0;
/// How many more [`SIGHT_DISTANCES`] the right must offer to be used instead of the left,
/// where signals and boards belong: the line's other track is on the right.
const WRONG_SIDE_COST: usize = 2;
/// Closest that anything may stand to the centreline of the second track (m).
pub const SECOND_TRACK_CLEARANCE: f32 = 2.5;

/// What a post must stand clear of and be seen past.
pub struct Surroundings<'a> {
    pub track: &'a Track,
    pub second: Option<&'a Track>,
    pub platforms: &'a [Platform],
    /// Platforms along the second track.
    pub other_platforms: &'a [Platform],
    pub near: &'a Nearby<'a>,
    pub terrain: &'a Terrain,
    pub skyline: &'a Skyline,
}

/// Something beside the track that faces the driver of trains going in direction `dir`
/// (+1 / -1 along `s`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub s: f32,
    /// +1 right of the direction of increasing `s`, -1 left.
    pub side: f32,
    pub dir: f32,
    /// Distance from the centreline (m).
    pub lateral: f32,
}

impl Spot {
    /// Coordinates as the driver sees them, from the top of the rails at the spot.
    pub fn view(&self, track: &Track) -> View {
        let t = track.tangent(self.s) * self.dir;
        let towards = -Vec3::new(t.x, 0.0, t.z).normalize();
        View {
            origin: track.position(self.s)
                + track.right(self.s) * (self.lateral * self.side)
                + Vec3::Y * RAIL_TOP,
            right: Vec3::Y.cross(towards),
            towards,
        }
    }
}

/// Axes of something that faces a driver: to the driver's right, up, and towards the driver.
#[derive(Debug, Clone, Copy)]
pub struct View {
    pub origin: Vec3,
    pub right: Vec3,
    pub towards: Vec3,
}

impl View {
    pub fn at(&self, right: f32, up: f32, towards: f32) -> Vec3 {
        self.origin + self.right * right + Vec3::Y * up + self.towards * towards
    }
}

fn on_road(road: &Road, p: Vec2) -> bool {
    road.points.windows(2).any(|w| {
        let (a, b) = (Vec2::from_array(w[0]), Vec2::from_array(w[1]));
        let ab = b - a;
        let u = ((p - a).dot(ab) / ab.length_squared().max(1e-6)).clamp(0.0, 1.0);
        p.distance(a + ab * u) < road.width / 2.0 + 0.5
    })
}

/// Widest road that is only a footpath (m).
const FOOTPATH: f32 = 2.5;

/// Whether a tree (as in [`Features::trees`]) hides `b` from `a`.
pub fn tree_hides(t: &[f32; 5], a: Vec3, b: Vec3) -> bool {
    let [x, z, y, h, kind] = *t;
    let (from, to) = (a.xz(), b.xz());
    let d = to - from;
    let u = ((Vec2::new(x, z) - from).dot(d) / d.length_squared()).clamp(0.0, 1.0);
    let p = a.lerp(b, u);
    let crown = crown_start(kind as usize) * h..h;
    p.xz().distance(Vec2::new(x, z)) < TREE_SPREAD * h && crown.contains(&(p.y - y))
}

impl Surroundings<'_> {
    /// Whether a post can stand at `p`, which is beside the track at `s` on `side`.
    pub fn is_free(&self, s: f32, side: f32, p: Vec3) -> bool {
        let (at, bed) = (p.xz(), self.track.position(s).y);
        let platform = |pl: &Platform| pl.side == side && (pl.s0 - 3.0..pl.s1 + 3.0).contains(&s);
        let on_second = self.second.is_some_and(|second| {
            let (s2, out) = second.nearest(p);
            let platform = |pl: &Platform| {
                pl.side == out.signum()
                    && out.abs() < pl.outer + 1.0
                    && (pl.s0 - 3.0..pl.s1 + 3.0).contains(&s2)
            };
            second.position(s2).xz().distance(at) < SECOND_TRACK_CLEARANCE
                || self.other_platforms.iter().any(platform)
        });
        GROUND_RANGE.contains(&(self.terrain.height_at(p.x, p.z) - bed))
            && !on_second
            && !self.is_built_or_grown(p, 2.0)
            && !self.platforms.iter().any(platform)
    }

    /// Whether there is a building within `gap` metres of `p`, or a tree or a road at it.
    pub fn is_built_or_grown(&self, p: Vec3, gap: f32) -> bool {
        self.has_no_room_for_path(p, gap)
            || (self.near.roads(p.xz(), REACH)).any(|r| on_road(r, p.xz()))
    }

    /// The same, but footpaths do not count.
    pub fn has_no_room_for_path(&self, p: Vec3, gap: f32) -> bool {
        let at = p.xz();
        let building = [-gap, 0.0, gap].iter().any(|dx| {
            [-gap, 0.0, gap]
                .iter()
                .any(|dz| self.skyline.top_at(p.x + dx, p.z + dz) > f32::MIN)
        });
        let tree = |t: &[f32; 5]| at.distance(Vec2::new(t[0], t[1])) < TREE_SPREAD * t[3] + 0.5;
        building
            || self.near.trees(at, REACH).any(tree)
            || (self.near.roads(at, REACH)).any(|r| r.width > FOOTPATH && on_road(r, at))
    }

    /// Driver's eye when the front of the train is at `s`.
    pub fn eye(&self, s: f32) -> Vec3 {
        self.track.position(s) + Vec3::Y * (RAIL_TOP + EYE_HEIGHT)
    }

    /// Number of places in `eyes` (distances along the line) from which a driver cannot see
    /// `target`; places beyond the ends of the line do not count.
    pub fn hidden_from(&self, eyes: &[f32], target: Vec3) -> usize {
        let on_line = |s: &&f32| (0.0..self.track.length()).contains(*s);
        let eyes: Vec<Vec3> = eyes.iter().filter(on_line).map(|&s| self.eye(s)).collect();
        let reach = eyes.iter().map(|e| e.distance(target)).fold(0.0, f32::max) + 20.0;
        let near = |t: &&[f32; 5]| target.xz().distance(Vec2::new(t[0], t[1])) < reach;
        let trees: Vec<_> = self.near.trees(target.xz(), reach).filter(near).collect();
        eyes.into_iter()
            .filter(|&eye| {
                // At least every 5 m, so that no bank is stepped over.
                let n = (eye.distance(target) / 5.0).ceil().max(30.0) as u32;
                let mut line = (1..n).map(|i| eye.lerp(target, i as f32 / n as f32));
                self.skyline.obstruction(eye, target).is_some()
                    || trees.iter().any(|t| tree_hides(t, eye, target))
                    || line.any(|p| self.terrain.height_at(p.x, p.z) > p.y)
            })
            .count()
    }

    /// Every place for something at `height` above the rails that faces a driver going in
    /// direction `dir`, at `s` or at most [`MAX_SHIFT`] beyond it, the nearest first and the
    /// left along `s` before the right. Each with the number of [`SIGHT_DISTANCES`] from which
    /// it is hidden. Keeps [`SPACING`] to everything in `taken`.
    pub fn spots(
        &self,
        s: f32,
        dir: f32,
        lateral: f32,
        height: f32,
        taken: &[Vec3],
    ) -> impl Iterator<Item = (usize, Spot)> {
        (0..=MAX_SHIFT as u32)
            .flat_map(|shift| [(shift, -1.0), (shift, 1.0)])
            .filter_map(move |(shift, side)| {
                let spot = Spot {
                    s: s + dir * shift as f32,
                    side,
                    dir,
                    lateral,
                };
                let target = spot.view(self.track).at(0.0, height, 0.0);
                let clear = |p: &Vec3| p.xz().distance(target.xz()) >= SPACING;
                if !self.is_free(spot.s, side, target) || !taken.iter().all(clear) {
                    return None;
                }
                let eyes = SIGHT_DISTANCES.map(|d| spot.s - dir * d);
                Some((self.hidden_from(&eyes, target), spot))
            })
    }

    /// The one of the [`Surroundings::spots`] that is seen best, on the left if possible.
    pub fn best_spot(
        &self,
        s: f32,
        dir: f32,
        lateral: f32,
        height: f32,
        taken: &[Vec3],
    ) -> Option<Spot> {
        let cost = |(hidden, spot): &(usize, Spot)| {
            hidden + if spot.side < 0.0 { 0 } else { WRONG_SIDE_COST }
        };
        self.spots(s, dir, lateral, height, taken)
            .min_by_key(cost)
            .map(|(_, spot)| spot)
    }
}

#[cfg(test)]
pub mod test_util {
    use super::*;
    use crate::mesh_data::MeshData;
    use crate::route::{ASSET_DIR, Route, load_features, load_route};
    use std::path::Path;

    /// Runs `check` with the committed route and everything around it.
    pub fn with_real(check: impl Fn(&Surroundings, &Route)) {
        let (track, route) = load_route(Path::new(ASSET_DIR)).expect("route");
        with_route(&track, &route, check);
    }

    /// Runs `check` with the committed route, and once more with a second track that joins
    /// ours at [`JOIN`].
    pub fn with_long_and_short(check: impl Fn(&Surroundings, &Route)) {
        with_real(&check);
        let (track, route) = short_second_track(JOIN);
        with_route(&track, &route, check);
    }

    /// Where the shortened second track ends, along ours: some way beyond Gausel (m).
    pub const JOIN: f32 = 9330.0;
    /// The tracks come together over this distance (m).
    const JOINING: f32 = 100.0;

    /// The committed route with a second track that runs into ours at `join`.
    pub fn short_second_track(join: f32) -> (Track, Route) {
        let (track, mut route) = load_route(Path::new(ASSET_DIR)).expect("route");
        let whole = route.second_track.take().expect("second track");
        let beside = |s: f32| whole.nearest(track.position(s)).0;
        let apart = beside(join - JOINING);
        let mut points: Vec<Vec3> = (0..)
            .map(|i| i as f32 * 10.0)
            .take_while(|s| *s < apart - 5.0)
            .map(|s| whole.position(s))
            .collect();
        points.extend((0..=10).map(|i| {
            let (u, s) = (i as f32 / 10.0, join - JOINING * (1.0 - i as f32 / 10.0));
            let nearer = u * u * (3.0 - 2.0 * u);
            whole.position(beside(s)).lerp(track.position(s), nearer)
        }));
        let second = Track::open_line(&points);
        route.other_platforms.retain(|p| p.s1 < second.length());
        route.second_track = Some(second);
        (track, route)
    }

    fn with_route(track: &Track, route: &Route, check: impl Fn(&Surroundings, &Route)) {
        let dir = Path::new(ASSET_DIR);
        let features = load_features(dir).expect("features");
        check(
            &Surroundings {
                track,
                second: route.second_track.as_ref(),
                platforms: &route.platforms,
                other_platforms: &route.other_platforms,
                terrain: &Terrain::load(dir).expect("terrain"),
                skyline: &Skyline::from_buildings(&features.buildings, 2.0),
                near: &Nearby::new(&features),
            },
            route,
        );
    }

    /// Asserts that `p`, part of something beside the track, is clear of the second track.
    pub fn assert_off_second_track(around: &Surroundings, p: Vec3) {
        let second = around.second.expect("second track");
        let nearest = second.position(second.nearest(p).0);
        let away = nearest.xz().distance(p.xz());
        assert!(
            away > SECOND_TRACK_CLEARANCE,
            "{away} m from the second track: {p}"
        );
    }

    /// Asserts that `spot` is a legal place for something meant to stand at `s`, and that
    /// its `meshes` reach into the ground and stay outside the train's clearance.
    pub fn assert_well_placed(around: &Surroundings, spot: &Spot, s: f32, meshes: &[&MeshData]) {
        let beyond = (spot.s - s) * spot.dir;
        assert!((0.0..=MAX_SHIFT).contains(&beyond), "{spot:?} for {s}");
        let foot = spot.view(around.track).origin;
        assert!(around.is_free(spot.s, spot.side, foot), "{spot:?}");
        let ground = around.terrain.height_at(foot.x, foot.z);
        let lowest = meshes
            .iter()
            .map(|m| m.bounds().0.y)
            .fold(f32::MAX, f32::min);
        assert!(lowest < ground, "floating: {spot:?}");
        // The train is 1.5 m wide on each side; curves add well under a metre.
        let (centre, right) = (around.track.position(spot.s), around.track.right(spot.s));
        for v in meshes.iter().flat_map(|m| &m.positions) {
            let out = (Vec3::from_array(*v) - centre).dot(right) * spot.side;
            assert!(out > 2.5, "{out} m from the centreline: {spot:?}");
            assert_off_second_track(around, Vec3::from_array(*v));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_branches_of_conifers_hide_what_is_behind_them() {
        // Past a tree 16 m tall, at `up` above its foot.
        let hides = |kind: f32, up: f32| {
            let line = |x: f32| Vec3::new(x, 5.0 + up, 1.0);
            tree_hides(&[0.0, 0.0, 5.0, 16.0, kind], line(-30.0), line(30.0))
        };
        for up in [1.0, 2.0, 2.3] {
            assert!(hides(0.0, up), "{up}");
            assert!(!hides(1.0, up) && !hides(2.0, up), "{up}");
        }
        for kind in [0.0, 1.0, 2.0] {
            assert!(hides(kind, 8.0));
            assert!(!hides(kind, 0.3) && !hides(kind, 16.5));
        }
    }
}
