//! Arcade longitudinal dynamics for the train, plus the curve speed limit.
//! Pure functions in SI units (metres, seconds) so everything is unit tested.

use crate::track::Track;

/// Forward top speed: 120 km/h.
pub const V_MAX: f32 = 120.0 / 3.6;
/// Top speed with the carriages leading: 80 km/h, as with a driving trailer.
pub const V_MAX_REVERSE: f32 = 80.0 / 3.6;
/// Traction acceleration at full throttle from standstill (m/s^2).
pub const TRACTION_ACCEL: f32 = 0.9;
const DRAG_BASE: f32 = 0.02;
const DRAG_QUAD: f32 = 0.000_03;
/// Full service brake deceleration (m/s^2).
pub const SERVICE_BRAKE: f32 = 1.0;
/// Emergency brake deceleration (m/s^2).
pub const EMERGENCY_BRAKE: f32 = 1.5;
/// Traction is cut while the brake level is above this.
pub const BRAKE_INTERLOCK: f32 = 0.05;
/// Largest time step the simulation takes in one frame (s).
pub const MAX_DT: f32 = 0.05;
/// Comfortable lateral acceleration on (canted) track, used for curve speed limits.
pub const LATERAL_ACCEL_LIMIT: f32 = 1.5;
/// How far ahead of the train the curve warning looks (m).
/// Slowing from 120 to 82 km/h, a typical curve limit, takes 312 m at full service brake
/// on the steepest descent of the line (284 m on the level).
pub const LOOKAHEAD: f32 = 350.0;
pub const GRAVITY: f32 = 9.81;
/// 1.0 is the real effect of slopes; larger exaggerates it.
pub const SLOPE_EFFECT: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reverser {
    Forward,
    Neutral,
    Reverse,
}

impl Reverser {
    /// +1 forward, -1 reverse, 0 neutral.
    pub fn direction(self) -> f32 {
        match self {
            Reverser::Forward => 1.0,
            Reverser::Neutral => 0.0,
            Reverser::Reverse => -1.0,
        }
    }
}

/// Everything the dynamics need to know about the driver's controls.
#[derive(Clone, Copy, Debug)]
pub struct DriveInput {
    /// Throttle lever, 0..=1.
    pub throttle: f32,
    /// Service brake level, 0..=1.
    pub brake: f32,
    pub emergency: bool,
    pub reverser: Reverser,
}

fn drag(speed: f32) -> f32 {
    DRAG_BASE + DRAG_QUAD * speed * speed
}

/// Acceleration along +s (m/s^2) from a slope of `gradient` metres of rise per metre along
/// +s; negative when the line rises with +s.
pub fn slope_accel(gradient: f32) -> f32 {
    -GRAVITY * SLOPE_EFFECT * gradient
}

/// Advances the signed speed along +s (m/s) by `dt` seconds. `slope` is the acceleration
/// from `slope_accel`.
/// The speed never passes through zero within a step, and a standing train is held until
/// traction can move it the way the reverser points.
pub fn step_speed(speed: f32, input: &DriveInput, slope: f32, dt: f32) -> f32 {
    let dt = dt.clamp(0.0, MAX_DT);
    let dir = input.reverser.direction();
    let limit = if dir < 0.0 { V_MAX_REVERSE } else { V_MAX };
    let braking = input.emergency || input.brake > BRAKE_INTERLOCK;

    let traction = if braking || dir == 0.0 {
        0.0
    } else {
        let x = (speed.abs() / limit).min(1.0);
        dir * input.throttle.clamp(0.0, 1.0) * TRACTION_ACCEL * (1.0 - x * x)
    };
    let pull = traction + slope;
    // The holding brake: a slope alone never starts the train, not even the right way.
    if speed == 0.0 && (traction == 0.0 || pull * dir <= 0.0) {
        return 0.0;
    }

    let brake = if input.emergency {
        EMERGENCY_BRAKE
    } else {
        input.brake.clamp(0.0, 1.0) * SERVICE_BRAKE
    };
    let resist = (brake + drag(speed.abs())) * dt;

    let mut v = speed + pull * dt;
    if v.abs() <= resist || v * speed < 0.0 {
        v = 0.0;
    } else {
        v -= v.signum() * resist;
    }
    v.clamp(-V_MAX_REVERSE, V_MAX)
}

/// Highest comfortable speed (m/s) through a curve of the given radius.
pub fn curve_speed_limit(radius: f32) -> f32 {
    (LATERAL_ACCEL_LIMIT * radius).sqrt()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurveWarning {
    Ok,
    Caution,
    Overspeed,
}

/// Compares the speed with the limit for the upcoming curve radius.
pub fn curve_warning(speed: f32, radius: f32) -> CurveWarning {
    let limit = curve_speed_limit(radius);
    let v = speed.abs();
    if v <= limit {
        CurveWarning::Ok
    } else if v <= 1.2 * limit {
        CurveWarning::Caution
    } else {
        CurveWarning::Overspeed
    }
}

/// Smallest curve radius in the `LOOKAHEAD` metres from `s` in direction `dir` (+1 / -1).
pub fn upcoming_min_radius(track: &Track, s: f32, dir: f32) -> f32 {
    (0..=(LOOKAHEAD / 10.0) as usize)
        .map(|i| track.curve_radius(s + dir * i as f32 * 10.0))
        .fold(f32::INFINITY, f32::min)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    fn input(throttle: f32, brake: f32, reverser: Reverser) -> DriveInput {
        DriveInput {
            throttle,
            brake,
            emergency: false,
            reverser,
        }
    }

    /// Acceleration on a slope of 10 per mille rising / falling with +s.
    const UP: f32 = -0.0981;
    const DOWN: f32 = 0.0981;

    /// `run_on` on the level.
    fn run(
        speed: f32,
        inp: DriveInput,
        dt: f32,
        max_t: f32,
        done: impl Fn(f32) -> bool,
    ) -> (f32, f32, f32) {
        run_on(0.0, speed, inp, dt, max_t, done)
    }

    /// Runs the dynamics until `done(speed)` or `max_t` seconds; returns (time, distance, speed).
    fn run_on(
        slope: f32,
        mut speed: f32,
        inp: DriveInput,
        dt: f32,
        max_t: f32,
        done: impl Fn(f32) -> bool,
    ) -> (f32, f32, f32) {
        let (mut t, mut d) = (0.0, 0.0);
        while t < max_t && !done(speed) {
            speed = step_speed(speed, &inp, slope, dt);
            d += speed * dt;
            t += dt;
        }
        (t, d, speed)
    }

    #[test]
    fn full_throttle_reaches_ninety_percent_in_a_minute_or_so() {
        let (t, _, v) = run(0.0, input(1.0, 0.0, Reverser::Forward), DT, 200.0, |v| {
            v >= 0.9 * V_MAX
        });
        assert!(v >= 0.9 * V_MAX, "never reached 90%: {v}");
        assert!((40.0..=90.0).contains(&t), "took {t} s");
    }

    #[test]
    fn never_exceeds_top_speed() {
        let (_, _, v) = run(0.0, input(1.0, 0.0, Reverser::Forward), DT, 600.0, |_| {
            false
        });
        assert!(v <= V_MAX && v > 0.95 * V_MAX, "terminal speed {v}");
    }

    #[test]
    fn coasting_slows_monotonically_and_never_goes_negative() {
        let inp = input(0.0, 0.0, Reverser::Forward);
        let mut v = V_MAX;
        // Rolling resistance is small, so coasting from 120 km/h takes about 20 minutes.
        for _ in 0..(1500 * 60) {
            let next = step_speed(v, &inp, 0.0, DT);
            assert!(next <= v && next >= 0.0);
            v = next;
        }
        assert_eq!(v, 0.0, "should have rolled to a stop");
    }

    #[test]
    fn service_brake_stops_in_450_to_650_m() {
        let (_, d, v) = run(V_MAX, input(0.0, 1.0, Reverser::Forward), DT, 120.0, |v| {
            v == 0.0
        });
        assert_eq!(v, 0.0);
        assert!((450.0..=650.0).contains(&d), "stopped in {d} m");
    }

    #[test]
    fn emergency_brake_stops_in_300_to_420_m() {
        let mut inp = input(0.0, 1.0, Reverser::Forward);
        inp.emergency = true;
        let (_, d, v) = run(V_MAX, inp, DT, 120.0, |v| v == 0.0);
        assert_eq!(v, 0.0);
        assert!((300.0..=420.0).contains(&d), "stopped in {d} m");
    }

    #[test]
    fn braking_never_reverses_the_train() {
        for (start, rev) in [(1.0, Reverser::Forward), (-1.0, Reverser::Reverse)] {
            let inp = input(0.0, 1.0, rev);
            let mut v = start;
            for _ in 0..600 {
                v = step_speed(v, &inp, 0.0, DT);
                assert!(v * start >= 0.0, "crossed zero: {v}");
            }
            assert_eq!(v, 0.0);
        }
    }

    #[test]
    fn neutral_gives_no_acceleration() {
        let v = step_speed(0.0, &input(1.0, 0.0, Reverser::Neutral), 0.0, DT);
        assert_eq!(v, 0.0);
    }

    #[test]
    fn reverse_runs_backwards_and_is_capped() {
        let (_, _, v) = run(0.0, input(1.0, 0.0, Reverser::Reverse), DT, 300.0, |_| {
            false
        });
        assert!(v < 0.0);
        assert!(
            (-V_MAX_REVERSE..-0.9 * V_MAX_REVERSE).contains(&v),
            "reverse speed {v}"
        );
    }

    #[test]
    fn brake_interlock_cuts_traction() {
        let free = step_speed(5.0, &input(1.0, 0.0, Reverser::Forward), 0.0, DT);
        let held = step_speed(5.0, &input(1.0, 0.5, Reverser::Forward), 0.0, DT);
        assert!(free > 5.0);
        assert!(held < 5.0, "brake applied but speed rose to {held}");
    }

    #[test]
    fn tiny_throttle_does_not_overcome_standstill_friction() {
        assert_eq!(
            step_speed(0.0, &input(0.01, 0.0, Reverser::Forward), 0.0, DT),
            0.0
        );
    }

    #[test]
    fn step_size_independence() {
        let inp = input(1.0, 0.0, Reverser::Forward);
        let d_coarse = run(0.0, inp, 1.0 / 30.0, 60.0, |_| false).1;
        let d_fine = run(0.0, inp, 1.0 / 120.0, 60.0, |_| false).1;
        assert!(
            (d_coarse - d_fine).abs() / d_fine < 0.02,
            "{d_coarse} vs {d_fine}"
        );
    }

    #[test]
    fn dt_is_clamped() {
        let inp = input(1.0, 0.0, Reverser::Forward);
        assert_eq!(
            step_speed(0.0, &inp, 0.0, 10.0),
            step_speed(0.0, &inp, 0.0, MAX_DT)
        );
    }

    #[test]
    fn slope_pulls_downhill() {
        assert!((slope_accel(0.010) + 0.0981).abs() < 1e-6);
        assert!((slope_accel(-0.010) - 0.0981).abs() < 1e-6);
        assert_eq!(slope_accel(0.0), 0.0);
    }

    #[test]
    fn climbing_is_slower_and_descending_brakes_longer() {
        let full = input(1.0, 0.0, Reverser::Forward);
        let time_to_80 = |slope| run_on(slope, 0.0, full, DT, 300.0, |v| v >= 80.0 / 3.6).0;
        assert!(time_to_80(UP) > time_to_80(0.0) + 1.0);
        assert!(time_to_80(DOWN) < time_to_80(0.0) - 1.0);

        let brake = input(0.0, 1.0, Reverser::Forward);
        let stop = |slope| run_on(slope, V_MAX, brake, DT, 120.0, |v| v == 0.0).1;
        assert!(stop(DOWN) > stop(0.0) + 20.0);
        assert!(stop(UP) < stop(0.0) - 20.0);
    }

    #[test]
    fn top_speeds_hold_downhill() {
        for (rev, slope, top) in [
            (Reverser::Forward, DOWN, V_MAX),
            (Reverser::Reverse, UP, -V_MAX_REVERSE),
        ] {
            let (_, _, v) = run_on(slope, 0.0, input(1.0, 0.0, rev), DT, 600.0, |_| false);
            assert_eq!(v, top);
        }
    }

    #[test]
    fn standing_train_is_held_on_a_slope() {
        for dt in [1.0 / 30.0, 1.0 / 144.0] {
            for slope in [UP, DOWN] {
                for rev in [Reverser::Forward, Reverser::Neutral, Reverser::Reverse] {
                    let (_, d, v) = run_on(slope, 0.0, input(0.0, 0.0, rev), dt, 60.0, |_| false);
                    assert_eq!((d, v), (0.0, 0.0), "{rev:?} on {slope}");
                }
                // Neutral holds whatever the throttle says.
                let neutral = input(1.0, 0.0, Reverser::Neutral);
                assert_eq!(run_on(slope, 0.0, neutral, dt, 60.0, |_| false).1, 0.0);
            }
        }
    }

    #[test]
    fn hill_start_needs_enough_throttle_and_never_rolls_back() {
        for (rev, slope) in [(Reverser::Forward, UP), (Reverser::Reverse, DOWN)] {
            for dt in [1.0 / 30.0, 1.0 / 144.0] {
                let mut v = 0.0;
                for _ in 0..(10.0 / dt) as usize {
                    let next = step_speed(v, &input(1.0, 0.0, rev), slope, dt);
                    assert!(next * rev.direction() > v * rev.direction());
                    v = next;
                }
                // 0.09 m/s^2 of traction against 0.098 of slope.
                let weak = run_on(slope, 0.0, input(0.1, 0.0, rev), dt, 60.0, |_| false);
                assert_eq!((weak.1, weak.2), (0.0, 0.0));
            }
        }
    }

    #[test]
    fn running_out_of_speed_uphill_ends_at_a_stand() {
        for (start, rev, slope) in [
            (3.0, Reverser::Forward, UP),
            (-3.0, Reverser::Reverse, DOWN),
        ] {
            for dt in [1.0 / 30.0, 1.0 / 144.0] {
                let mut v = start;
                for _ in 0..(60.0 / dt) as usize {
                    v = step_speed(v, &input(0.0, 0.0, rev), slope, dt);
                    assert!(v * start >= 0.0, "rolled back: {v}");
                }
                assert_eq!(v, 0.0);
            }
        }
    }

    #[test]
    fn curve_limit_values() {
        let kmh = curve_speed_limit(400.0) * 3.6;
        assert!((kmh - 88.2).abs() < 0.5, "{kmh}");
        assert!(curve_speed_limit(f32::INFINITY).is_infinite());
    }

    #[test]
    fn warning_thresholds() {
        let r = 400.0;
        let limit = curve_speed_limit(r);
        assert_eq!(curve_warning(limit * 0.99, r), CurveWarning::Ok);
        assert_eq!(curve_warning(limit * 1.01, r), CurveWarning::Caution);
        assert_eq!(curve_warning(limit * 1.19, r), CurveWarning::Caution);
        assert_eq!(curve_warning(limit * 1.21, r), CurveWarning::Overspeed);
        assert_eq!(curve_warning(-limit * 1.5, r), CurveWarning::Overspeed);
        assert_eq!(curve_warning(V_MAX, f32::INFINITY), CurveWarning::Ok);
    }

    #[test]
    fn lookahead_sees_the_bend_before_reaching_it() {
        let track = Track::demo_loop();
        let tightest = (0..track.length() as usize)
            .step_by(5)
            .map(|i| (i as f32, track.curve_radius(i as f32)))
            .fold((0.0, f32::INFINITY), |a, b| if b.1 < a.1 { b } else { a });
        // 100 m before the tightest point, looking forward, the lookahead includes it.
        let r = upcoming_min_radius(&track, tightest.0 - 100.0, 1.0);
        assert!(
            r <= tightest.1 * 1.05,
            "lookahead {r} vs tightest {}",
            tightest.1
        );
        // Looking backwards from just after it finds it too.
        let r = upcoming_min_radius(&track, tightest.0 + 100.0, -1.0);
        assert!(r <= tightest.1 * 1.05);
    }
}
