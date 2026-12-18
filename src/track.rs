//! Closed track centreline: a uniform Catmull-Rom spline pre-sampled into an
//! arc-length table so position/tangent can be queried by distance `s` (metres).

use bevy::math::Vec3;
use bevy::prelude::Resource;

const SAMPLES_PER_SEGMENT: usize = 64;

#[derive(Debug, Clone, Resource)]
pub struct Track {
    /// (cumulative arc length, position) pairs; first entry is (0, p0), last is (length, p0).
    table: Vec<(f32, Vec3)>,
    length: f32,
}

impl Track {
    /// Builds a closed loop through `control_points` (at least 4).
    pub fn closed_loop(control_points: &[Vec3]) -> Self {
        let n = control_points.len();
        assert!(n >= 4, "a closed track needs at least 4 control points");

        let mut table = Vec::with_capacity(n * SAMPLES_PER_SEGMENT + 1);
        let mut s = 0.0;
        let mut prev = control_points[0];
        table.push((0.0, prev));

        for i in 0..n {
            let p0 = control_points[(i + n - 1) % n];
            let p1 = control_points[i];
            let p2 = control_points[(i + 1) % n];
            let p3 = control_points[(i + 2) % n];
            for k in 1..=SAMPLES_PER_SEGMENT {
                let t = k as f32 / SAMPLES_PER_SEGMENT as f32;
                let p = catmull_rom(p0, p1, p2, p3, t);
                s += p.distance(prev);
                table.push((s, p));
                prev = p;
            }
        }

        Self { table, length: s }
    }

    /// Total loop length in metres.
    pub fn length(&self) -> f32 {
        self.length
    }

    /// Wraps any distance (including negative) into `[0, length)`.
    pub fn wrap(&self, s: f32) -> f32 {
        s.rem_euclid(self.length)
    }

    /// Position on the centreline at distance `s` along the loop.
    pub fn position(&self, s: f32) -> Vec3 {
        let (a, b, f) = self.segment(s);
        a.lerp(b, f)
    }

    /// Unit tangent (direction of increasing `s`) at distance `s`.
    pub fn tangent(&self, s: f32) -> Vec3 {
        let (a, b, _) = self.segment(s);
        (b - a).normalize_or_zero()
    }

    /// Shortest signed distance along the loop from `from_s` to `to_s`, in `(-L/2, L/2]`.
    /// Positive means `to_s` is ahead of `from_s` in the direction of increasing `s`.
    pub fn signed_distance(&self, from_s: f32, to_s: f32) -> f32 {
        let half = self.length / 2.0;
        let d = (to_s - from_s + half).rem_euclid(self.length) - half;
        if d <= -half { d + self.length } else { d }
    }

    /// Horizontal unit vector pointing to the right of the direction of travel.
    pub fn right(&self, s: f32) -> Vec3 {
        self.tangent(s).cross(Vec3::Y).normalize_or_zero()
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

    /// Finds the table segment containing `s`; returns its endpoints and the lerp factor.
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
