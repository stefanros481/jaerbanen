//! Gradient posts: a post beside the track wherever the slope changes, with an arm for each
//! direction of travel. A stylised design, not a copy of a real Norwegian sign.
//!
//! Each driver sees one white arm, pointing to the right. It shows the stretch ahead: level,
//! or tilted up or down in three steps, far steeper than the track itself. The arm on the
//! left belongs to the other direction and shows its dark back, so that together the arms
//! draw the profile of the line at the post.

use bevy::prelude::*;

use crate::mesh_data::MeshData;
use crate::route::{Features, Platform, Road};
use crate::scenery::{Skyline, srgb};
use crate::terrain::Terrain;
use crate::track::Track;
use crate::track_mesh::RAIL_TOP;

/// Smallest spacing of the heights that the line is divided by (m).
const STEP: f32 = 10.0;
/// Shortest stretch that gets its own slope (m).
const MIN_STRETCH: f32 = 150.0;
/// How much closer the stretches must follow the real slope to be worth one more post
/// (per mille squared times metres). Half of this gives 15 posts instead of 13, double gives 8.
const POST_COST: f32 = 500.0;

/// Slopes from which the arm tilts by one, two and three steps; below the first is level.
const SLOPE_STEPS: [f32; 3] = [0.001, 0.0045, 0.007];
/// Tilt of the arm per step (degrees).
const TILT_STEP: f32 = 20.0;

/// Distance of the post from the centreline (m): the arm on the track side ends well
/// outside the 3 m wide train.
const LATERAL: f32 = 4.8;
/// Height of the arms' pivot above the rails (m), a little above the driver's eye.
const PIVOT_HEIGHT: f32 = 3.6;
const ARM_LENGTH: f32 = 2.0;
const ARM_WIDTH: f32 = 0.5;
/// Dark edge around the white face, which keeps it visible against pale buildings (m).
const ARM_EDGE: f32 = 0.07;

/// Ground that a post can stand on, relative to the track bed (m).
const GROUND_RANGE: std::ops::RangeInclusive<f32> = -2.5..=1.2;
/// Radius of a tree's crown relative to its height.
const TREE_SPREAD: f32 = 0.36;
/// Distances from which a driver should see the post (m).
const SIGHT_DISTANCES: [f32; 3] = [50.0, 100.0, 150.0];

/// A change of slope. Slopes are seen by the driver: positive is uphill.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradientPost {
    pub s: f32,
    /// Slope of the stretch ahead when driving towards increasing `s`.
    pub onward: f32,
    /// Slope of the stretch ahead when driving towards decreasing `s`.
    pub back: f32,
}

/// Divides the line into stretches of roughly constant slope and returns the changes between
/// them.
///
/// The slope varies smoothly, so there are no natural corners to put posts at. Instead this
/// finds the division with the least squared slope error in total, where each stretch costs
/// [`POST_COST`]. Unlike fixed slope bands, that gives no cluster of posts where the slope
/// hovers around a limit.
pub fn gradient_posts(track: &Track) -> Vec<GradientPost> {
    let n = (track.length() / STEP) as usize;
    let min = (MIN_STRETCH / STEP).ceil() as usize;
    if n < 2 * min {
        return Vec::new();
    }
    let ds = track.length() / n as f32;
    let heights: Vec<f32> = (0..=n).map(|i| track.position(i as f32 * ds).y).collect();
    let slope = |a: usize, b: usize| (heights[b] - heights[a]) / ((b - a) as f32 * ds);
    // Running sum of the squared slopes, for the error of a stretch in constant time.
    let mut squares = vec![0.0];
    for i in 0..n {
        squares.push(squares[i] + (slope(i, i + 1) * 1000.0).powi(2) * ds);
    }
    let error = |a: usize, b: usize| {
        squares[b] - squares[a] - (slope(a, b) * 1000.0).powi(2) * (b - a) as f32 * ds
    };

    // Cheapest division of the line up to each point, and where its last stretch starts.
    let mut best = vec![(f32::INFINITY, 0); n + 1];
    best[0].0 = 0.0;
    for end in min..=n {
        for start in 0..=end - min {
            let cost = best[start].0 + error(start, end) + POST_COST;
            if cost < best[end].0 {
                best[end] = (cost, start);
            }
        }
    }
    let mut ends = vec![n];
    while ends[ends.len() - 1] > 0 {
        ends.push(best[ends[ends.len() - 1]].1);
    }
    ends.reverse();
    ends.windows(3)
        .map(|w| GradientPost {
            s: w[1] as f32 * ds,
            onward: slope(w[1], w[2]),
            back: -slope(w[0], w[1]),
        })
        // A change too small to move the arm needs no post, e.g. between two level stretches.
        .filter(|p| arm_step(p.onward) != arm_step(-p.back))
        .collect()
}

/// Tilt of the arm in steps: 0 is level, positive uphill.
fn arm_step(slope: f32) -> i32 {
    let steps = SLOPE_STEPS.iter().filter(|&&s| slope.abs() >= s).count() as i32;
    if slope < 0.0 { -steps } else { steps }
}

/// What a post must stand clear of and be seen past.
pub struct Surroundings<'a> {
    pub track: &'a Track,
    pub platforms: &'a [Platform],
    pub features: &'a Features,
    pub terrain: &'a Terrain,
    pub skyline: &'a Skyline,
}

/// Where the arms meet the post.
fn pivot(track: &Track, s: f32, side: f32) -> Vec3 {
    track.position(s) + track.right(s) * (LATERAL * side) + Vec3::Y * (RAIL_TOP + PIVOT_HEIGHT)
}

fn on_road(road: &Road, p: Vec2) -> bool {
    road.points.windows(2).any(|w| {
        let (a, b) = (Vec2::from_array(w[0]), Vec2::from_array(w[1]));
        let ab = b - a;
        let u = ((p - a).dot(ab) / ab.length_squared().max(1e-6)).clamp(0.0, 1.0);
        p.distance(a + ab * u) < road.width / 2.0 + 0.5
    })
}

/// Whether a tree (as in [`Features::trees`]) hides `b` from `a`.
fn tree_hides(t: &[f32; 5], a: Vec3, b: Vec3) -> bool {
    let [x, z, y, h, _] = *t;
    let (from, to) = (a.xz(), b.xz());
    let d = to - from;
    let u = ((Vec2::new(x, z) - from).dot(d) / d.length_squared()).clamp(0.0, 1.0);
    let p = a.lerp(b, u);
    // The trunk under the crown is too thin to matter.
    p.xz().distance(Vec2::new(x, z)) < TREE_SPREAD * h && (0.15 * h..h).contains(&(p.y - y))
}

impl Surroundings<'_> {
    /// Whether a post can stand at `s` on `side`.
    fn is_free(&self, s: f32, side: f32) -> bool {
        let p = pivot(self.track, s, side);
        let (at, bed) = (p.xz(), self.track.position(s).y);
        let (right, along) = (self.track.right(s), self.track.tangent(s));
        let platform = |pl: &Platform| pl.side == side && (pl.s0 - 3.0..pl.s1 + 3.0).contains(&s);
        let building = [-2.0, 0.0, 2.0].iter().any(|&l| {
            [-2.0, 0.0, 2.0].iter().any(|&t| {
                let q = p + right * l + along * t;
                self.skyline.top_at(q.x, q.z) > f32::MIN
            })
        });
        let tree = |t: &[f32; 5]| at.distance(Vec2::new(t[0], t[1])) < TREE_SPREAD * t[3] + 0.5;
        GROUND_RANGE.contains(&(self.terrain.height_at(p.x, p.z) - bed))
            && !building
            && !self.platforms.iter().any(platform)
            && !self.features.trees.iter().any(tree)
            && !self.features.roads.iter().any(|r| on_road(r, at))
    }

    /// Number of [`SIGHT_DISTANCES`], in both directions, from which the post is hidden.
    fn hidden_views(&self, s: f32, side: f32) -> usize {
        let target = pivot(self.track, s, side);
        let reach = SIGHT_DISTANCES[2] + 20.0;
        let near = |t: &&[f32; 5]| target.xz().distance(Vec2::new(t[0], t[1])) < reach;
        let trees: Vec<_> = self.features.trees.iter().filter(near).collect();
        SIGHT_DISTANCES
            .iter()
            .flat_map(|d| [s - d, s + d])
            .filter(|&from| (0.0..self.track.length()).contains(&from))
            .filter(|&from| {
                let eye = self.track.position(from) + Vec3::Y * (RAIL_TOP + 3.0);
                let ground = (1..30).map(|i| eye.lerp(target, i as f32 / 30.0));
                self.skyline.obstruction(eye, target).is_some()
                    || trees.iter().any(|t| tree_hides(t, eye, target))
                    || ground
                        .clone()
                        .any(|p| self.terrain.height_at(p.x, p.z) > p.y)
            })
            .count()
    }

    /// The side of the track where a post at `s` can stand and is seen best, if any;
    /// the right when both are equal.
    fn best_side(&self, s: f32) -> Option<f32> {
        [1.0, -1.0]
            .into_iter()
            .filter(|&side| self.is_free(s, side))
            .min_by_key(|&side| self.hidden_views(s, side))
    }

    /// The posts of the line that have a place to stand, each with its side of the track.
    pub fn placed_posts(&self) -> Vec<(GradientPost, f32)> {
        gradient_posts(self.track)
            .into_iter()
            .filter_map(|post| Some((post, self.best_side(post.s)?)))
            .collect()
    }
}

/// The posts as one mesh per material.
#[derive(Default, Debug)]
pub struct PostsData {
    /// Posts and the dark backs of the arms.
    pub frame: MeshData,
    /// The white faces of the arms, drawn at full brightness as if reflecting: in the shade
    /// the arms would otherwise disappear from the driver's view.
    pub faces: MeshData,
}

/// Adds one post with its two arms, standing on the terrain.
fn push_post(m: &mut PostsData, post: &GradientPost, side: f32, track: &Track, ground: f32) {
    let top = pivot(track, post.s, side);
    let t = track.tangent(post.s);
    let along = Vec3::new(t.x, 0.0, t.z).normalize();
    // Each arm points to the right of the driver it is for, and faces that driver.
    for (slope, travel) in [(post.onward, along), (post.back, -along)] {
        let tilt = (arm_step(slope) as f32 * TILT_STEP).to_radians();
        let arm = travel.cross(Vec3::Y) * tilt.cos() + Vec3::Y * tilt.sin();
        let axes = [arm, arm.cross(travel), travel];
        let centre = top + arm * (ARM_LENGTH / 2.0);
        let half = Vec3::new(ARM_LENGTH / 2.0, ARM_WIDTH / 2.0, 0.03);
        m.frame.push_oriented_box(centre, axes, half);
        let edge = Vec3::new(ARM_EDGE, ARM_EDGE, 0.0);
        m.faces
            .push_oriented_box(centre - travel * 0.02, axes, half - edge);
    }
    let foot = Vec3::new(top.x, ground - 0.5, top.z);
    m.frame.push_beam(foot, top + Vec3::Y * 0.3, 0.16, 0.16);
}

/// All posts of the line.
pub fn posts_data(around: &Surroundings) -> PostsData {
    let mut m = PostsData::default();
    for (post, side) in around.placed_posts() {
        let p = pivot(around.track, post.s, side);
        let ground = around.terrain.height_at(p.x, p.z);
        push_post(&mut m, &post, side, around.track, ground);
    }
    m.frame.fill_color(srgb(0.16, 0.16, 0.18));
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh_data::test_util::assert_valid;
    use crate::route::{ASSET_DIR, Route, load_features, load_route};
    use std::path::Path;

    /// Runs `check` with the committed route and everything around it.
    fn with_real(check: impl Fn(&Surroundings)) {
        let dir = Path::new(ASSET_DIR);
        let (track, Route { platforms, .. }) = load_route(dir).expect("route");
        let features = load_features(dir).expect("features");
        check(&Surroundings {
            track: &track,
            platforms: &platforms,
            terrain: &Terrain::load(dir).expect("terrain"),
            skyline: &Skyline::from_buildings(&features.buildings, 2.0),
            features: &features,
        });
    }

    /// Straight line heading -Z over the given (distance, height) corners.
    fn line(corners: &[(f32, f32)]) -> Track {
        let points: Vec<Vec3> = corners
            .windows(2)
            .flat_map(|w| {
                let (a, b) = (w[0], w[1]);
                (0..10).map(move |i| {
                    let u = i as f32 / 10.0;
                    Vec3::new(0.0, a.1 + (b.1 - a.1) * u, -(a.0 + (b.0 - a.0) * u))
                })
            })
            .collect();
        Track::open_line(&points)
    }

    #[test]
    fn a_post_stands_at_each_change_of_slope() {
        // Level, 8 per mille up, 3 per mille down.
        let track = line(&[(0.0, 0.0), (500.0, 0.0), (1000.0, 4.0), (1500.0, 2.5)]);
        let posts = gradient_posts(&track);
        assert_eq!(posts.len(), 2, "{posts:?}");
        for (post, (s, onward, back)) in posts
            .iter()
            .zip([(500.0, 0.008, 0.0), (1000.0, -0.003, -0.008)])
        {
            assert!((post.s - s).abs() < 20.0, "{post:?}");
            assert!((post.onward - onward).abs() < 5e-4, "{post:?}");
            assert!((post.back - back).abs() < 5e-4, "{post:?}");
        }
        // No posts on a constant slope, or for a change that stays level.
        assert!(gradient_posts(&line(&[(0.0, 0.0), (1500.0, 9.0)])).is_empty());
        let level = line(&[(0.0, 0.0), (700.0, 0.6), (1400.0, 0.0)]);
        assert!(gradient_posts(&level).is_empty());
    }

    #[test]
    fn arm_tilts_in_steps() {
        let steps = [
            0.0, 0.0009, 0.002, 0.006, 0.01, -0.0009, -0.002, -0.006, -0.01,
        ]
        .map(arm_step);
        assert_eq!(steps, [0, 0, 1, 2, 3, 0, -1, -2, -3]);
    }

    #[test]
    fn real_line_has_a_sensible_number_of_posts() {
        with_real(|around| {
            let posts = gradient_posts(around.track);
            assert!((8..=15).contains(&posts.len()), "{}", posts.len());
            for w in posts.windows(2) {
                assert!(w[1].s - w[0].s >= MIN_STRETCH, "{w:?}");
            }
            // Up to Paradis, then down from 2500 m; the other way round on the return leg.
            let near = |s: f32| {
                *posts
                    .iter()
                    .min_by(|a, b| (a.s - s).abs().total_cmp(&(b.s - s).abs()))
                    .unwrap()
            };
            assert!(near(1120.0).onward > 0.008 && near(1330.0).back < -0.008);
            assert!(near(2550.0).onward < -0.008 && near(2960.0).back > 0.008);
        });
    }

    #[test]
    fn real_posts_stand_free_and_in_view() {
        with_real(|around| {
            let placed = around.placed_posts();
            assert_eq!(placed.len(), gradient_posts(around.track).len());
            for (post, side) in placed {
                let s = post.s;
                assert_eq!(around.hidden_views(s, side), 0, "hidden at {s}");
                let on_platform =
                    |p: &Platform| p.side == side && (p.s0 - 1.0..p.s1 + 1.0).contains(&s);
                assert!(!around.platforms.iter().any(on_platform), "platform at {s}");

                let p = pivot(around.track, s, side);
                let ground = around.terrain.height_at(p.x, p.z);
                let mut m = PostsData::default();
                push_post(&mut m, &post, side, around.track, ground);
                assert!(m.frame.bounds().0.y < ground, "floating at {s}");
                // The train is 1.5 m wide on each side; curves add well under a metre.
                let (centre, right) = (around.track.position(s), around.track.right(s));
                for v in m.frame.positions.iter().chain(&m.faces.positions) {
                    let out = (Vec3::from_array(*v) - centre).dot(right) * side;
                    assert!(out > 2.5, "{out} m from the centreline at {s}");
                }
            }
        });
    }

    #[test]
    fn a_blocked_side_moves_the_post_across() {
        let track = line(&[(0.0, 0.0), (500.0, 0.0), (1000.0, 4.0)]);
        let terrain = Terrain::new(2, 2, 4000.0, -2000.0, -2000.0, vec![0.0; 4]);
        let features = Features::default();
        let skyline = Skyline::from_buildings(&[], 2.0);
        let platform = |side: f32| Platform {
            s0: 400.0,
            s1: 600.0,
            side,
            inner: 1.7,
            outer: 6.0,
        };
        let sides = |platforms: &[Platform]| {
            let around = Surroundings {
                track: &track,
                platforms,
                features: &features,
                terrain: &terrain,
                skyline: &skyline,
            };
            around.best_side(500.0)
        };
        assert_eq!(sides(&[]), Some(1.0));
        assert_eq!(sides(&[platform(1.0)]), Some(-1.0));
        assert_eq!(sides(&[platform(1.0), platform(-1.0)]), None);
    }

    #[test]
    fn arms_point_right_and_face_their_driver() {
        let track = line(&[(0.0, 0.0), (1000.0, 0.0)]);
        let post = GradientPost {
            s: 500.0,
            onward: 0.008,
            back: -0.003,
        };
        let mut m = PostsData::default();
        push_post(&mut m, &post, 1.0, &track, 0.0);
        m.frame.fill_color(srgb(0.1, 0.1, 0.1));
        assert_valid(&m.frame, "post frame");
        assert_valid(&m.faces, "post faces");

        // Six faces of four vertices per arm; the onward arm comes first.
        let top = pivot(&track, 500.0, 1.0);
        let middle = |arm: usize| {
            let v = &m.faces.positions[arm * 24..(arm + 1) * 24];
            v.iter().map(|p| Vec3::from_array(*p)).sum::<Vec3>() / 24.0 - top
        };
        // Heading -Z, right is +X and the driver comes from +Z; up is above the pivot.
        let (onward, back) = (middle(0), middle(1));
        assert!(
            onward.x > 0.0 && onward.y > 0.0 && onward.z > 0.0,
            "{onward}"
        );
        assert!(back.x < 0.0 && back.y < 0.0 && back.z < 0.0, "{back}");
    }

    #[test]
    fn real_posts_mesh_is_valid() {
        with_real(|around| {
            let m = posts_data(around);
            assert_valid(&m.frame, "post frames");
            assert_valid(&m.faces, "post faces");
            assert_eq!(m.frame.colors.len(), m.frame.positions.len());
        });
    }
}
