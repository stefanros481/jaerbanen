//! Gradient posts: a post beside the track wherever the slope changes, with an arm for each
//! direction of travel. A stylised design, not a copy of a real Norwegian sign.
//!
//! Each driver sees one white arm, pointing to the right. It shows the stretch ahead: level,
//! or tilted up or down in three steps, far steeper than the track itself. The arm on the
//! left belongs to the other direction and shows its dark back, so that together the arms
//! draw the profile of the line at the post.

use bevy::prelude::*;

use crate::lineside::Surroundings;
use crate::mesh_data::MeshData;
use crate::scenery::srgb;
use crate::signal_masts::hides_a_signal;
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

/// Where the arms meet the post at `s`, `lateral` metres to the right of the centreline
/// (negative to the left).
fn pivot(track: &Track, s: f32, lateral: f32) -> Vec3 {
    track.position(s) + track.right(s) * lateral + Vec3::Y * (RAIL_TOP + PIVOT_HEIGHT)
}

impl Surroundings<'_> {
    /// Where a post can stand, in metres to the right of the centreline: on the left if it can
    /// be without hiding a signal, otherwise on the right, beyond the second track where there
    /// is one. If only the left has room, it stands there all the same.
    fn post_place(&self, post: &GradientPost) -> Option<f32> {
        let s = post.s;
        let second = self
            .second
            .and_then(|second| second.alongside(self.track.position(s)))
            .map_or(0.0, |(_, ours)| -ours);
        let is_free =
            |lateral: &f32| self.is_free(s, lateral.signum(), pivot(self.track, s, *lateral));
        let left = Some(-LATERAL).filter(is_free);
        let clear =
            |lateral: &f32| !hides_a_signal(self, s, &posts_data(self, &[(*post, *lateral)]).frame);
        left.filter(clear)
            .or_else(|| Some(second + LATERAL).filter(is_free))
            .or(left)
    }

    /// The posts of the line that have a place to stand, each with its distance to
    /// the right of the centreline (negative to the left).
    pub fn placed_posts(&self) -> Vec<(GradientPost, f32)> {
        gradient_posts(self.track)
            .into_iter()
            .filter_map(|post| Some((post, self.post_place(&post)?)))
            .collect()
    }
}

/// Where the given posts stand, at the height of their arms.
pub fn post_points(track: &Track, posts: &[(GradientPost, f32)]) -> Vec<Vec3> {
    let at = |(post, lateral): &(GradientPost, f32)| pivot(track, post.s, *lateral);
    posts.iter().map(at).collect()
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
fn push_post(m: &mut PostsData, post: &GradientPost, lateral: f32, track: &Track, ground: f32) {
    let top = pivot(track, post.s, lateral);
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

/// The given posts, as placed by [`Surroundings::placed_posts`].
pub fn posts_data(around: &Surroundings, posts: &[(GradientPost, f32)]) -> PostsData {
    let mut m = PostsData::default();
    for &(post, lateral) in posts {
        let p = pivot(around.track, post.s, lateral);
        let ground = around.terrain.height_at(p.x, p.z);
        push_post(&mut m, &post, lateral, around.track, ground);
    }
    m.frame.fill_color(srgb(0.16, 0.16, 0.18));
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lineside::test_util::{assert_off_second_track, with_real};
    use crate::mesh_data::test_util::assert_valid;
    use crate::nearby::Nearby;
    use crate::route::{Features, Platform};
    use crate::scenery::Skyline;
    use crate::terrain::Terrain;

    /// Distances from which a driver should see the post (m).
    const SIGHT_DISTANCES: [f32; 3] = [50.0, 100.0, 150.0];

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

    fn level(s: f32) -> GradientPost {
        GradientPost {
            s,
            onward: 0.0,
            back: 0.0,
        }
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
        with_real(|around, _| {
            let posts = gradient_posts(around.track);
            assert!((55..=70).contains(&posts.len()), "{}", posts.len());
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
            assert!(near(940.0).onward > 0.006 && near(1740.0).back < -0.006);
            assert!(near(2550.0).onward < -0.008 && near(3000.0).back > 0.008);
        });
    }

    #[test]
    fn real_posts_stand_free_and_in_view() {
        with_real(|around, _| {
            let placed = around.placed_posts();
            // Two have no room, one of them on the bridge at Jåttåvågen.
            assert!(placed.len() + 2 >= gradient_posts(around.track).len());
            for (post, lateral) in placed {
                let (s, side) = (post.s, lateral.signum());
                // In view of the drivers of both directions.
                let eyes: Vec<f32> = SIGHT_DISTANCES
                    .iter()
                    .flat_map(|d| [s - d, s + d])
                    .collect();
                let hidden = around.hidden_from(&eyes, pivot(around.track, s, lateral));
                assert_eq!(hidden, 0, "hidden at {s}");
                let on_platform =
                    |p: &Platform| p.side == side && (p.s0 - 1.0..p.s1 + 1.0).contains(&s);
                assert!(!around.platforms.iter().any(on_platform), "platform at {s}");

                let p = pivot(around.track, s, lateral);
                let ground = around.terrain.height_at(p.x, p.z);
                let mut m = PostsData::default();
                push_post(&mut m, &post, lateral, around.track, ground);
                assert!(m.frame.bounds().0.y < ground, "floating at {s}");
                // The train is 1.5 m wide on each side; curves add well under a metre.
                let (centre, right) = (around.track.position(s), around.track.right(s));
                for v in m.frame.positions.iter().chain(&m.faces.positions) {
                    let out = (Vec3::from_array(*v) - centre).dot(right) * side;
                    assert!(out > 2.5, "{out} m from the centreline at {s}");
                    assert_off_second_track(around, Vec3::from_array(*v));
                }
            }
        });
    }

    /// Speed boards and signals are placed around the posts.
    #[test]
    fn real_posts_stay_where_they_are() {
        let expected = [
            310.1, 560.1, 770.2, 940.2, 1740.4, 1940.5, 2410.6, 2560.6, 3000.8, 4501.1, 4921.2,
            5671.4, 6161.6, 6371.6, 6521.7, 7511.9, 8352.1, 9012.3, 9342.4, 9492.4, 9932.5,
            10132.6, 10652.7, 11492.9, 12333.1, 12483.2, 12753.2, 12903.3, 13383.4, 13673.5,
            15513.9, 15664.0, 16344.1, 16504.2, 17184.4, 17494.4, 17854.5, 18154.6, 18304.6,
            19635.0, 19935.1, 20165.1, 20785.3, 21055.3, 21625.5, 22485.7, 22945.8, 23095.9,
            23466.0, 23616.0, 24826.3, 25216.4, 25366.4, 25806.5, 25966.6, 27777.0, 28107.1,
            28257.2, 28407.2, 28857.3, 29007.4,
        ];
        with_real(|around, _| {
            let placed = around.placed_posts();
            assert_eq!(placed.len(), expected.len());
            for ((post, lateral), s) in placed.into_iter().zip(expected) {
                assert!((post.s - s).abs() < 0.1, "{post:?} at {s}");
                // On the right only where there is no room on the left, or a signal behind.
                let no_room = [9012.3, 13383.4, 22485.7].contains(&s);
                let signal = [6371.6, 16504.2, 18154.6, 20165.1].contains(&s);
                let right = no_room || signal;
                assert_eq!(lateral > 0.0, right, "{lateral} at {s}");
            }
        });
    }

    #[test]
    fn on_the_right_a_post_stands_beyond_the_second_track_only_where_that_is() {
        // It joins ours at 1000 m, from 4.5 m away.
        let track = line(&[(0.0, 0.0), (2000.0, 0.0)]);
        let second = Track::open_line(&[
            Vec3::new(4.5, 0.0, 0.0),
            Vec3::new(4.5, 0.0, -450.0),
            Vec3::new(4.5, 0.0, -900.0),
            Vec3::new(0.0, 0.0, -1000.0),
        ]);
        let terrain = Terrain::new(2, 2, 8000.0, -4000.0, -4000.0, vec![0.0; 4]);
        let features = Features::default();
        // No room on the left.
        let platform = Platform {
            s0: 0.0,
            s1: 2000.0,
            side: -1.0,
            inner: 1.7,
            outer: 6.0,
        };
        let around = Surroundings {
            track: &track,
            second: Some(&second),
            platforms: &[platform],
            other_platforms: &[],
            near: &Nearby::new(&features),
            terrain: &terrain,
            skyline: &Skyline::from_buildings(&[], 2.0),
        };
        for (s, lateral) in [(400.0, 4.5 + LATERAL), (1010.0, LATERAL), (1800.0, LATERAL)] {
            let found = around.post_place(&level(s)).unwrap();
            assert!((found - lateral).abs() < 0.05, "{found} at {s}");
        }
        let joining = around.post_place(&level(950.0)).unwrap();
        assert!(
            (LATERAL + 1.0..LATERAL + 4.0).contains(&joining),
            "{joining}"
        );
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
                second: None,
                platforms,
                other_platforms: &[],
                near: &crate::nearby::Nearby::new(&features),
                terrain: &terrain,
                skyline: &skyline,
            };
            around.post_place(&level(500.0)).map(f32::signum)
        };
        assert_eq!(sides(&[]), Some(-1.0));
        assert_eq!(sides(&[platform(-1.0)]), Some(1.0));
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
        push_post(&mut m, &post, LATERAL, &track, 0.0);
        m.frame.fill_color(srgb(0.1, 0.1, 0.1));
        assert_valid(&m.frame, "post frame");
        assert_valid(&m.faces, "post faces");

        // Six faces of four vertices per arm; the onward arm comes first.
        let top = pivot(&track, 500.0, LATERAL);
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
        with_real(|around, _| {
            let m = posts_data(around, &around.placed_posts());
            assert_valid(&m.frame, "post frames");
            assert_valid(&m.faces, "post faces");
            assert_eq!(m.frame.colors.len(), m.frame.positions.len());
        });
    }
}
