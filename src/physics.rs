//! Arcade longitudinal dynamics for the train, plus the comfortable speed in curves.
//! Pure functions in SI units (metres, seconds) so everything is unit tested.

/// Top speed: 140 km/h, whichever end leads.
pub const V_MAX: f32 = 140.0 / 3.6;
/// Traction acceleration at full throttle from standstill (m/s^2).
pub const TRACTION_ACCEL: f32 = 0.9;
/// Up to `POWER_SPEED`, traction falls as if it were to reach zero here (m/s).
const FADE_SPEED: f32 = 120.0 / 3.6;
/// From here on the motors keep their power, and traction falls only as speed rises (m/s).
/// On the falling curve alone the train would never get to 130 km/h.
const POWER_SPEED: f32 = 100.0 / 3.6;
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
/// Lateral acceleration at which (canted) curves become uncomfortable and squeal. It puts
/// the tightest curve of the line's 100 km/h stretch at about 99 km/h.
pub const LATERAL_ACCEL_LIMIT: f32 = 2.2;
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

/// How well the wheels hold on to the rails.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Grip {
    /// Enough for whatever the driver asks for.
    #[default]
    Dry,
    Wet,
}

/// Wet rails pass on this much acceleration, up or down (m/s^2). Beyond it the wheels slip.
pub const WET_GRIP: f32 = 0.7;
/// What slipping costs for each bit that is asked for beyond the grip.
const SLIP_LOSS: f32 = 0.5;
/// The emergency brake puts sand on wet rails (m/s^2).
const SANDED_BRAKE: f32 = 0.9;

impl Grip {
    fn slips(self, wanted: f32) -> bool {
        self == Grip::Wet && wanted > WET_GRIP
    }

    /// What is left of the acceleration that traction or the service brake asks for (m/s^2).
    fn limit(self, wanted: f32) -> f32 {
        if self.slips(wanted) {
            WET_GRIP - SLIP_LOSS * (wanted - WET_GRIP)
        } else {
            wanted
        }
    }

    fn emergency_brake(self) -> f32 {
        match self {
            Grip::Dry => EMERGENCY_BRAKE,
            Grip::Wet => SANDED_BRAKE,
        }
    }
}

fn drag(speed: f32) -> f32 {
    DRAG_BASE + DRAG_QUAD * speed * speed
}

/// Acceleration along +s (m/s^2) from a slope of `gradient` metres of rise per metre along
/// +s; negative when the line rises with +s.
pub fn slope_accel(gradient: f32) -> f32 {
    -GRAVITY * SLOPE_EFFECT * gradient
}

/// Acceleration at full throttle (m/s^2), whichever way the train goes.
pub fn full_traction(speed: f32) -> f32 {
    let v = speed.abs();
    let x = v.min(POWER_SPEED) / FADE_SPEED;
    TRACTION_ACCEL * (1.0 - x * x) * (POWER_SPEED / v.max(POWER_SPEED))
}

/// Acceleration that the motors ask of the wheels (m/s^2), whichever way they turn.
fn wanted_traction(speed: f32, input: &DriveInput) -> f32 {
    let neutral = input.reverser == Reverser::Neutral;
    if input.emergency || input.brake > BRAKE_INTERLOCK || neutral {
        return 0.0;
    }
    input.throttle.clamp(0.0, 1.0) * full_traction(speed)
}

fn wanted_brake(input: &DriveInput) -> f32 {
    input.brake.clamp(0.0, 1.0) * SERVICE_BRAKE
}

/// Whether the wheels spin or slide because the driver asks for more than the rails can take.
/// The emergency brake does not count: there is nothing to ease off.
pub fn wheels_slip(speed: f32, input: &DriveInput, grip: Grip) -> bool {
    let sliding = speed != 0.0 && !input.emergency && grip.slips(wanted_brake(input));
    sliding || grip.slips(wanted_traction(speed, input))
}

/// Advances the signed speed along +s (m/s) by `dt` seconds. `slope` is the acceleration
/// from `slope_accel`.
/// The speed never passes through zero within a step, and a standing train is held until
/// traction can move it the way the reverser points.
pub fn step_speed(speed: f32, input: &DriveInput, slope: f32, grip: Grip, dt: f32) -> f32 {
    let dt = dt.clamp(0.0, MAX_DT);
    let dir = input.reverser.direction();
    let traction = dir * grip.limit(wanted_traction(speed, input));
    let pull = traction + slope;
    // The holding brake: a slope alone never starts the train, not even the right way.
    if speed == 0.0 && (traction == 0.0 || pull * dir <= 0.0) {
        return 0.0;
    }

    let brake = if input.emergency {
        grip.emergency_brake()
    } else {
        grip.limit(wanted_brake(input))
    };
    let resist = (brake + drag(speed.abs())) * dt;

    let mut v = speed + pull * dt;
    if v.abs() <= resist || v * speed < 0.0 {
        v = 0.0;
    } else {
        v -= v.signum() * resist;
    }
    v.clamp(-V_MAX, V_MAX)
}

/// Highest comfortable speed (m/s) through a curve of the given radius.
pub fn curve_speed_limit(radius: f32) -> f32 {
    (LATERAL_ACCEL_LIMIT * radius).sqrt()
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
            speed = step_speed(speed, &inp, slope, Grip::Dry, dt);
            d += speed * dt;
            t += dt;
        }
        (t, d, speed)
    }

    #[test]
    fn it_pulls_away_to_100_the_same_both_ways_and_goes_on_to_130() {
        let full = |rev| input(1.0, 0.0, rev);
        for (rev, dir) in [(Reverser::Forward, 1.0), (Reverser::Reverse, -1.0)] {
            // As before the top speed was raised from 120 km/h.
            let to = |kmh: f32| run(0.0, full(rev), DT, 300.0, |v| v * dir >= kmh / 3.6);
            let (t, d, _) = to(100.0);
            assert!((t - 47.3).abs() < 0.2, "100 km/h took {t} s");
            assert!((d.abs() - 794.0).abs() < 5.0, "100 km/h took {d} m");
            let (t, _, v) = to(130.0);
            assert!(v * dir >= 130.0 / 3.6 && t < 120.0, "{v} after {t} s");
        }
        // 130 km/h can be held on a climb of 10 per mille.
        let v = 130.0 / 3.6;
        let climbing = step_speed(v, &full(Reverser::Forward), UP, Grip::Dry, DT);
        assert!(climbing >= v, "{climbing}");
    }

    #[test]
    fn traction_falls_steadily_without_a_jump() {
        let mut last = full_traction(0.0);
        assert_eq!(last, TRACTION_ACCEL);
        for i in 1..=1400 {
            let v = i as f32 / 36.0;
            let now = full_traction(v);
            assert!(now < last && last - now < 0.002, "{last} to {now} at {v}");
            assert_eq!(now, full_traction(-v));
            last = now;
        }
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
        // Rolling resistance is small, so coasting from top speed takes about 20 minutes.
        for _ in 0..(1500 * 60) {
            let next = step_speed(v, &inp, 0.0, Grip::Dry, DT);
            assert!(next <= v && next >= 0.0);
            v = next;
        }
        assert_eq!(v, 0.0, "should have rolled to a stop");
    }

    const FROM_120: f32 = 120.0 / 3.6;

    #[test]
    fn service_brake_stops_in_450_to_650_m() {
        let (_, d, v) = run(
            FROM_120,
            input(0.0, 1.0, Reverser::Forward),
            DT,
            120.0,
            |v| v == 0.0,
        );
        assert_eq!(v, 0.0);
        assert!((450.0..=650.0).contains(&d), "stopped in {d} m");
    }

    #[test]
    fn emergency_brake_stops_in_300_to_420_m() {
        let mut inp = input(0.0, 1.0, Reverser::Forward);
        inp.emergency = true;
        let (_, d, v) = run(FROM_120, inp, DT, 120.0, |v| v == 0.0);
        assert_eq!(v, 0.0);
        assert!((300.0..=420.0).contains(&d), "stopped in {d} m");
    }

    #[test]
    fn braking_never_reverses_the_train() {
        for (start, rev) in [(1.0, Reverser::Forward), (-1.0, Reverser::Reverse)] {
            let inp = input(0.0, 1.0, rev);
            let mut v = start;
            for _ in 0..600 {
                v = step_speed(v, &inp, 0.0, Grip::Dry, DT);
                assert!(v * start >= 0.0, "crossed zero: {v}");
            }
            assert_eq!(v, 0.0);
        }
    }

    #[test]
    fn neutral_gives_no_acceleration() {
        let v = step_speed(0.0, &input(1.0, 0.0, Reverser::Neutral), 0.0, Grip::Dry, DT);
        assert_eq!(v, 0.0);
    }

    #[test]
    fn reverse_runs_backwards_and_is_capped() {
        let (_, _, v) = run(0.0, input(1.0, 0.0, Reverser::Reverse), DT, 300.0, |_| {
            false
        });
        assert!(v < 0.0);
        assert!((-V_MAX..-0.9 * V_MAX).contains(&v), "reverse speed {v}");
    }

    #[test]
    fn brake_interlock_cuts_traction() {
        let free = step_speed(5.0, &input(1.0, 0.0, Reverser::Forward), 0.0, Grip::Dry, DT);
        let held = step_speed(5.0, &input(1.0, 0.5, Reverser::Forward), 0.0, Grip::Dry, DT);
        assert!(free > 5.0);
        assert!(held < 5.0, "brake applied but speed rose to {held}");
    }

    #[test]
    fn tiny_throttle_does_not_overcome_standstill_friction() {
        assert_eq!(
            step_speed(
                0.0,
                &input(0.01, 0.0, Reverser::Forward),
                0.0,
                Grip::Dry,
                DT
            ),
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
            step_speed(0.0, &inp, 0.0, Grip::Dry, 10.0),
            step_speed(0.0, &inp, 0.0, Grip::Dry, MAX_DT)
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
            (Reverser::Reverse, UP, -V_MAX),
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
                    let next = step_speed(v, &input(1.0, 0.0, rev), slope, Grip::Dry, dt);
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
                    v = step_speed(v, &input(0.0, 0.0, rev), slope, Grip::Dry, dt);
                    assert!(v * start >= 0.0, "rolled back: {v}");
                }
                assert_eq!(v, 0.0);
            }
        }
    }

    #[test]
    fn curve_limit_values() {
        let kmh = curve_speed_limit(400.0) * 3.6;
        assert!((kmh - 106.8).abs() < 0.5, "{kmh}");
        assert!(curve_speed_limit(f32::INFINITY).is_infinite());
    }

    /// Speed after one step, before there was any grip to lose.
    fn step_without_grip(speed: f32, input: &DriveInput, slope: f32, dt: f32) -> f32 {
        let dt = dt.clamp(0.0, MAX_DT);
        let dir = input.reverser.direction();
        let braking = input.emergency || input.brake > BRAKE_INTERLOCK;
        let traction = if braking || dir == 0.0 {
            0.0
        } else {
            dir * (input.throttle.clamp(0.0, 1.0) * full_traction(speed))
        };
        let pull = traction + slope;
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
        v.clamp(-V_MAX, V_MAX)
    }

    #[test]
    fn dry_rails_change_nothing() {
        let shares = [0.0, 0.03, 0.4, 0.7, 0.75, 1.0];
        for reverser in [Reverser::Forward, Reverser::Neutral, Reverser::Reverse] {
            for (throttle, brake) in shares.iter().flat_map(|t| shares.map(|b| (*t, b))) {
                for emergency in [false, true] {
                    let inp = DriveInput {
                        throttle,
                        brake,
                        emergency,
                        reverser,
                    };
                    for speed in (-38..=38).map(|v| v as f32) {
                        for slope in [UP, 0.0, DOWN] {
                            let now = step_speed(speed, &inp, slope, Grip::Dry, DT);
                            let then = step_without_grip(speed, &inp, slope, DT);
                            assert_eq!(now.to_bits(), then.to_bits(), "{speed} {inp:?}");
                            assert!(!wheels_slip(speed, &inp, Grip::Dry));
                        }
                    }
                }
            }
        }
    }

    /// Time and distance (s, m) from 100 km/h to a stand on wet rails.
    fn wet_stop(inp: DriveInput, dt: f32) -> (f32, f32) {
        let (mut v, mut t, mut d) = (100.0 / 3.6, 0.0, 0.0);
        while v > 0.0 && t < 200.0 {
            v = step_speed(v, &inp, 0.0, Grip::Wet, dt);
            d += v * dt;
            t += dt;
        }
        (t, d)
    }

    #[test]
    fn on_wet_rails_more_than_the_grip_never_helps() {
        let start = |throttle: f32| {
            let inp = input(throttle, 0.0, Reverser::Forward);
            step_speed(0.0, &inp, 0.0, Grip::Wet, DT)
        };
        let brake = |level: f32| wet_stop(input(0.0, level, Reverser::Forward), DT).1;
        let best = WET_GRIP / TRACTION_ACCEL;
        let mut last = (start(best), brake(WET_GRIP));
        for k in 1..=10 {
            let beyond = |from: f32| from + (1.0 - from) * k as f32 / 10.0;
            let now = (start(beyond(best)), brake(beyond(WET_GRIP)));
            assert!(now.0 < last.0 && now.1 > last.1, "{k}: {now:?} {last:?}");
            last = now;
        }
        // Below it, nothing is lost.
        let gentle = input(0.7, 0.0, Reverser::Forward);
        assert_eq!(
            step_speed(5.0, &gentle, 0.0, Grip::Wet, DT),
            step_speed(5.0, &gentle, 0.0, Grip::Dry, DT)
        );
    }

    #[test]
    fn stopping_on_wet_rails_takes_as_long_as_planned() {
        let service = |level: f32| input(0.0, level, Reverser::Forward);
        let mut emergency = service(1.0);
        emergency.emergency = true;
        for (inp, range) in [
            (service(0.7), 510.0..560.0),
            (service(1.0), 640.0..710.0),
            (emergency, 400.0..435.0),
        ] {
            let [coarse, fine] = [1.0 / 30.0, 1.0 / 144.0].map(|dt| wet_stop(inp, dt).1);
            assert!(range.contains(&fine), "{inp:?}: {fine} m");
            assert!((coarse - fine).abs() < 0.02 * fine, "{coarse} vs {fine}");
        }
    }

    #[test]
    fn wheels_slip_only_when_too_much_is_asked_of_them() {
        let slips = |speed: f32, throttle: f32, brake: f32, reverser| {
            wheels_slip(speed, &input(throttle, brake, reverser), Grip::Wet)
        };
        for (reverser, dir) in [(Reverser::Forward, 1.0), (Reverser::Reverse, -1.0)] {
            assert!(slips(0.0, 1.0, 0.0, reverser) && !slips(0.0, 0.7, 0.0, reverser));
            // At speed the motors cannot pull hard enough.
            assert!(!slips(20.0 * dir, 1.0, 0.0, reverser));
            assert!(slips(20.0 * dir, 0.0, 1.0, reverser));
            assert!(!slips(20.0 * dir, 1.0, 0.7, reverser));
            // Held at a stand, as with open doors.
            assert!(!slips(0.0, 1.0, 1.0, reverser));
        }
        assert!(!slips(0.0, 1.0, 0.0, Reverser::Neutral));
        let mut emergency = input(1.0, 1.0, Reverser::Forward);
        emergency.emergency = true;
        assert!(!wheels_slip(20.0, &emergency, Grip::Wet));
    }
}
