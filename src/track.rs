//! Track centreline: a uniform Catmull-Rom spline, either a closed loop or an open line,
//! pre-sampled into an arc-length table so position/tangent can be queried by distance `s`
//! (metres). On an open line `s` runs from 0 (first control point) to `length()`.

use bevy::math::{Vec2, Vec3, Vec3Swizzles};
use bevy::prelude::Resource;

const SAMPLES_PER_SEGMENT: usize = 64;

#[derive(Debug, Clone, Resource)]
pub struct Track {
    /// (cumulative arc length, position) pairs; first entry is (0, p0), last is (length, p0).
    table: Vec<(f32, Vec3)>,
    /// The first and every [`SAMPLES_PER_SEGMENT`]th place of the table from above, side by
    /// side in memory, as [`Track::nearest`] goes through all of them.
    corners: Vec<Vec2>,
    length: f32,
    closed: bool,
}

impl Track {
    /// Builds a closed loop through `control_points` (at least 4).
    pub fn closed_loop(control_points: &[Vec3]) -> Self {
        let n = control_points.len();
        assert!(n >= 4, "a closed track needs at least 4 control points");
        let at = |i: usize| control_points[i % n];
        Self::from_segments(n, |i| (at(i + n - 1), at(i), at(i + 1), at(i + 2)), true)
    }

    /// Builds an open line through `control_points` (at least 2), from the first point to
    /// the last. The end points are mirrored to give the end segments a phantom neighbour.
    pub fn open_line(control_points: &[Vec3]) -> Self {
        let n = control_points.len();
        assert!(n >= 2, "an open track needs at least 2 control points");
        let at = |i: isize| -> Vec3 {
            if i < 0 {
                2.0 * control_points[0] - control_points[1]
            } else if i as usize >= n {
                2.0 * control_points[n - 1] - control_points[n - 2]
            } else {
                control_points[i as usize]
            }
        };
        Self::from_segments(
            n - 1,
            |i| {
                let i = i as isize;
                (at(i - 1), at(i), at(i + 1), at(i + 2))
            },
            false,
        )
    }

    fn from_segments(
        segments: usize,
        points: impl Fn(usize) -> (Vec3, Vec3, Vec3, Vec3),
        closed: bool,
    ) -> Self {
        let mut table = Vec::with_capacity(segments * SAMPLES_PER_SEGMENT + 1);
        // Added up more finely than it is kept: over a long line, rounding every small step would
        // make it metres too long.
        let mut s = 0.0_f64;
        let mut prev = points(0).1;
        table.push((0.0, prev));
        for i in 0..segments {
            let (p0, p1, p2, p3) = points(i);
            for k in 1..=SAMPLES_PER_SEGMENT {
                let t = k as f32 / SAMPLES_PER_SEGMENT as f32;
                let p = catmull_rom(p0, p1, p2, p3, t);
                s += f64::from(p.distance(prev));
                table.push((s as f32, p));
                prev = p;
            }
        }
        let corners = table.iter().step_by(SAMPLES_PER_SEGMENT);
        Self {
            corners: corners.map(|(_, p)| p.xz()).collect(),
            table,
            length: s as f32,
            closed,
        }
    }

    /// True for a loop, false for an open line with two ends.
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Total length in metres.
    pub fn length(&self) -> f32 {
        self.length
    }

    /// Wraps any distance (including negative) into `[0, length)` on a loop; clamps it to
    /// `[0, length]` on an open line.
    pub fn wrap(&self, s: f32) -> f32 {
        if self.closed {
            s.rem_euclid(self.length)
        } else {
            s.clamp(0.0, self.length)
        }
    }

    /// Position on the centreline at distance `s`. Beyond the ends of an open line it
    /// continues straight along the end tangent.
    pub fn position(&self, s: f32) -> Vec3 {
        if !self.closed {
            if s < 0.0 {
                return self.table[0].1 + self.tangent(0.0) * s;
            }
            if s > self.length {
                return self.table[self.table.len() - 1].1
                    + self.tangent(self.length) * (s - self.length);
            }
        }
        let (a, b, f) = self.segment(s);
        a.lerp(b, f)
    }

    /// Unit tangent (direction of increasing `s`) at distance `s`.
    pub fn tangent(&self, s: f32) -> Vec3 {
        let (a, b, _) = self.segment(s);
        (b - a).normalize_or_zero()
    }

    /// Signed distance along the track from `from_s` to `to_s`; positive means `to_s` is
    /// ahead in the direction of increasing `s`. On a loop it is the shortest way round,
    /// in `(-L/2, L/2]`.
    pub fn signed_distance(&self, from_s: f32, to_s: f32) -> f32 {
        if !self.closed {
            return to_s - from_s;
        }
        let half = self.length / 2.0;
        let d = (to_s - from_s + half).rem_euclid(self.length) - half;
        if d <= -half { d + self.length } else { d }
    }

    /// Horizontal unit vector pointing to the right of the direction of travel.
    pub fn right(&self, s: f32) -> Vec3 {
        self.tangent(s).cross(Vec3::Y).normalize_or_zero()
    }

    /// The place on the centreline that is nearest to `p` seen from above: its distance along
    /// the track, and how far to the right of it `p` lies (negative to the left). Beyond the
    /// end of an open line that is the end itself.
    pub fn nearest(&self, p: Vec3) -> (f32, f32) {
        let at = p.xz();
        let coarse = closest(self.corners.iter().copied(), at) * SAMPLES_PER_SEGMENT;
        let from = coarse.saturating_sub(SAMPLES_PER_SEGMENT);
        let to = (coarse + SAMPLES_PER_SEGMENT + 1).min(self.table.len());
        let near = from + closest(self.table[from..to].iter().map(|(_, q)| q.xz()), at);
        let s = self.table[near].0 + (p - self.table[near].1).dot(self.tangent(self.table[near].0));
        let s = self.wrap(s);
        (s, (p - self.position(s)).dot(self.right(s)))
    }

    /// The same as [`Track::nearest`], but `None` where `p` lies beyond an end of an open line.
    pub fn alongside(&self, p: Vec3) -> Option<(f32, f32)> {
        let (s, right) = self.nearest(p);
        let ahead = (p - self.position(s)).dot(self.tangent(s));
        let beyond = (s <= 0.0 && ahead < 0.0) || (s >= self.length && ahead > 0.0);
        (self.closed || !beyond).then_some((s, right))
    }

    /// Radius of curvature in metres at distance `s` (circumradius of the points at
    /// `s - 5`, `s`, `s + 5`); `f32::INFINITY` on a straight.
    pub fn curve_radius(&self, s: f32) -> f32 {
        let (a, b, c) = (
            self.position(s - 5.0),
            self.position(s),
            self.position(s + 5.0),
        );
        let area = 0.5 * (b - a).cross(c - a).length();
        if area < 1e-6 {
            f32::INFINITY
        } else {
            a.distance(b) * b.distance(c) * a.distance(c) / (4.0 * area)
        }
    }

    /// Test route: a ~3.6 km oval with a gentle bend, minimum radius >= 300 m.
    pub fn demo_loop() -> Self {
        // Ellipse (a = 720 m, b = 540 m, end radius ~405 m) with a mild bend on the south side.
        let pts: Vec<Vec3> = (0..12)
            .map(|k| {
                let a = std::f32::consts::TAU * k as f32 / 12.0;
                let bend = if k == 4 {
                    9.0
                } else if k == 5 {
                    -9.0
                } else {
                    0.0
                };
                Vec3::new(720.0 * a.cos(), 0.0, 540.0 * a.sin() + bend)
            })
            .collect();
        Self::closed_loop(&pts)
    }

    /// Finds the table segment containing `s` (wrapped or clamped); returns its endpoints
    /// and the lerp factor.
    fn segment(&self, s: f32) -> (Vec3, Vec3, f32) {
        let s = self.wrap(s);
        let idx = self
            .table
            .partition_point(|&(d, _)| d <= s)
            .clamp(1, self.table.len() - 1);
        let (d0, a) = self.table[idx - 1];
        let (d1, b) = self.table[idx];
        let span = d1 - d0;
        let f = if span > f32::EPSILON {
            (s - d0) / span
        } else {
            0.0
        };
        (a, b, f.clamp(0.0, 1.0))
    }
}

/// Index of the first of the `places` that is closest to `p`.
fn closest(places: impl Iterator<Item = Vec2>, p: Vec2) -> usize {
    let mut best = (0, f32::INFINITY);
    for (i, q) in places.enumerate() {
        let away = q.distance_squared(p);
        if away < best.1 {
            best = (i, away);
        }
    }
    best.0
}

fn catmull_rom(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, t: f32) -> Vec3 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * p1)
        + (-p0 + p2) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn circle(radius: f32, count: usize) -> Track {
        let pts: Vec<Vec3> = (0..count)
            .map(|i| {
                let a = TAU * i as f32 / count as f32;
                Vec3::new(radius * a.cos(), 0.0, radius * a.sin())
            })
            .collect();
        Track::closed_loop(&pts)
    }

    #[test]
    fn circle_length_matches_circumference() {
        let track = circle(100.0, 8);
        let expected = TAU * 100.0;
        assert!(
            (track.length() - expected).abs() / expected < 0.01,
            "length {} vs {}",
            track.length(),
            expected
        );
    }

    #[test]
    fn loop_closes_and_wraps() {
        let track = circle(100.0, 8);
        let l = track.length();
        assert!(track.position(0.0).distance(track.position(l)) < 1e-3);
        assert!(track.position(10.0).distance(track.position(10.0 + l)) < 1e-3);
        assert!(track.position(-5.0).distance(track.position(l - 5.0)) < 1e-3);
    }

    #[test]
    fn distance_along_track_is_arc_length() {
        let track = circle(100.0, 8);
        let (a, b) = (track.position(50.0), track.position(51.0));
        // Chord of a 1 m arc on a ~100 m radius curve is ~1 m.
        assert!((a.distance(b) - 1.0).abs() < 0.01);
    }

    #[test]
    fn tangent_is_unit_and_continuous() {
        let track = circle(100.0, 8);
        let l = track.length();
        let mut prev = track.tangent(0.0);
        let mut s = 0.5;
        while s < l {
            let t = track.tangent(s);
            assert!((t.length() - 1.0).abs() < 1e-4, "not unit at s={s}");
            assert!(prev.dot(t) > 0.999, "kink at s={s}: {}", prev.dot(t));
            prev = t;
            s += 0.5;
        }
        // Continuity across the closing seam.
        assert!(track.tangent(l - 0.01).dot(track.tangent(0.01)) > 0.999);
    }

    #[test]
    fn beyond_the_ends_nothing_is_alongside() {
        let track = Track::open_line(&[Vec3::ZERO, Vec3::Z * -50.0, Vec3::Z * -100.0]);
        for (z, beside) in [(5.0, false), (-1.0, true), (-99.0, true), (-105.0, false)] {
            let p = Vec3::new(3.0, 0.0, z);
            assert_eq!(track.alongside(p).is_some(), beside, "{z}");
        }
        let (s, right) = track.alongside(Vec3::new(3.0, 0.0, -40.0)).unwrap();
        assert!((s - 40.0).abs() < 1e-3 && (right - 3.0).abs() < 1e-3);
    }

    #[test]
    fn right_is_horizontal_unit_and_perpendicular() {
        let track = circle(100.0, 8);
        for i in 0..50 {
            let s = i as f32 * 10.0;
            let (t, r) = (track.tangent(s), track.right(s));
            assert!((r.length() - 1.0).abs() < 1e-4);
            assert!(r.y.abs() < 1e-5);
            assert!(t.dot(r).abs() < 1e-4);
        }
        // Heading -Z with Y up: right is +X.
        let straight = Track::closed_loop(&[
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, -100.0),
            Vec3::new(100.0, 0.0, -100.0),
            Vec3::new(100.0, 0.0, 0.0),
        ]);
        assert!(straight.right(10.0).dot(Vec3::X) > 0.9);
    }

    #[test]
    fn demo_loop_has_gentle_curves() {
        let track = Track::demo_loop();
        let l = track.length();
        assert!(l > 3000.0 && l < 4500.0, "length {l}");
        let min_r = (0..l as usize)
            .map(|i| track.curve_radius(i as f32))
            .fold(f32::MAX, f32::min);
        assert!(min_r >= 300.0, "min radius {min_r}");
    }

    #[test]
    fn curve_radius_matches_circle() {
        // Many points so the spline is very close to a true circle.
        let track = circle(100.0, 32);
        for i in 0..20 {
            let r = track.curve_radius(i as f32 * 30.0);
            assert!((r - 100.0).abs() < 2.0, "radius {r}");
        }
    }

    #[test]
    fn curve_radius_is_large_on_long_sides() {
        let track = Track::closed_loop(&[
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, -1000.0),
            Vec3::new(1000.0, 0.0, -1000.0),
            Vec3::new(1000.0, 0.0, 0.0),
        ]);
        // A 4-point Catmull-Rom is never perfectly straight; the radius must
        // at least be large mid-side.
        assert!(track.curve_radius(500.0) > 500.0);
    }

    fn open_l(len: f32) -> Track {
        Track::open_line(&[
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, -len / 3.0),
            Vec3::new(0.0, 0.0, -2.0 * len / 3.0),
            Vec3::new(0.0, 0.0, -len),
        ])
    }

    #[test]
    fn open_line_runs_from_first_to_last_point() {
        let pts = [
            Vec3::ZERO,
            Vec3::new(0.0, 1.0, -100.0),
            Vec3::new(50.0, 2.0, -200.0),
            Vec3::new(150.0, 2.0, -260.0),
        ];
        let track = Track::open_line(&pts);
        assert!(!track.is_closed());
        assert!(track.position(0.0).distance(pts[0]) < 1e-4);
        assert!(track.position(track.length()).distance(pts[3]) < 1e-3);
        // Passes through every control point and is at least as long as the chords.
        let chords: f32 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
        assert!(track.length() >= chords - 1e-3 && track.length() < chords * 1.05);
    }

    #[test]
    fn open_line_clamps_and_extrapolates_at_the_ends() {
        let track = open_l(300.0);
        let l = track.length();
        assert!((l - 300.0).abs() < 1e-2, "length {l}");
        assert_eq!(track.wrap(-20.0), 0.0);
        assert_eq!(track.wrap(l + 20.0), l);
        assert_eq!(track.wrap(120.0), 120.0);
        // Straight on past the ends.
        assert!(track.position(-10.0).distance(Vec3::new(0.0, 0.0, 10.0)) < 1e-3);
        assert!(
            track
                .position(l + 10.0)
                .distance(Vec3::new(0.0, 0.0, -310.0))
                < 1e-2
        );
        assert!(track.tangent(-5.0).dot(Vec3::NEG_Z) > 0.999);
    }

    #[test]
    fn nearest_undoes_position_and_right() {
        let track = Track::open_line(&[
            Vec3::ZERO,
            Vec3::new(0.0, 1.0, -100.0),
            Vec3::new(20.0, 2.0, -200.0),
            Vec3::new(60.0, 2.0, -290.0),
        ]);
        for k in 0..60 {
            let (s, out) = (5.0 * k as f32, (k % 7) as f32 * 3.0 - 9.0);
            let (s2, out2) = track.nearest(track.position(s) + track.right(s) * out);
            assert!(
                (s2 - s).abs() < 0.3 && (out2 - out).abs() < 0.05,
                "{s}: {s2} {out2}"
            );
        }
        // Beyond the start.
        assert_eq!(track.nearest(Vec3::new(3.0, 0.0, 40.0)).0, 0.0);
    }

    #[test]
    fn open_line_signed_distance_does_not_wrap() {
        let track = open_l(300.0);
        assert_eq!(track.signed_distance(10.0, 290.0), 280.0);
        assert_eq!(track.signed_distance(290.0, 10.0), -280.0);
    }

    #[test]
    fn signed_distance_wraps_and_is_antisymmetric() {
        let track = circle(100.0, 32);
        let l = track.length();
        assert!((track.signed_distance(10.0, 30.0) - 20.0).abs() < 1e-3);
        assert!((track.signed_distance(30.0, 10.0) + 20.0).abs() < 1e-3);
        // Across the seam: from just before the end to just after the start.
        assert!((track.signed_distance(l - 5.0, 5.0) - 10.0).abs() < 1e-3);
        assert!((track.signed_distance(5.0, l - 5.0) + 10.0).abs() < 1e-3);
        for i in 0..50 {
            let (a, b) = (i as f32 * 13.7, i as f32 * 29.1 + 3.0);
            let d = track.signed_distance(a, b);
            assert!(d > -l / 2.0 - 1e-3 && d <= l / 2.0 + 1e-3, "d={d}");
            assert!((d + track.signed_distance(b, a)).abs() < 1e-2);
        }
    }
}
