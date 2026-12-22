//! The other train: it shuttles on the second track, opposite to the player's. See
//! `docs/plan-oncoming-train.md`.

use bevy::prelude::*;

use crate::mesh_data::hash01;
use crate::route::{Platform, Route, STATION_MATCH};
use crate::service::{Leg, Service};
use crate::track::Track;
use crate::train::train_length;

/// Rate of speeding up and slowing down (m/s^2).
const ACCELERATION: f32 = 0.6;
/// How long it stands at Paradis (s).
const STOP_TIME: f32 = 25.0;
/// When it departs, in seconds after the player's own scheduled departure. Below zero it is
/// under way when the leg starts.
const OUTBOUND_DEPARTURES: [f32; 3] = [-120.0, 120.0, 180.0];
const RETURN_DEPARTURES: [f32; 3] = [-120.0, 30.0, 180.0];
/// The first leg of the game always gets the fast meeting on the open line.
const FIRST_DEPARTURE: f32 = 120.0;

/// Where the other train is. Missing when the route has no second track.
///
/// Distances are along [`Route::second_track`], which has its own zero. The locomotive is
/// always at the Stavanger end, so the train reaches from `front_s` to `front_s` plus
/// [`train_length`], whichever way it goes.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct Oncoming {
    /// Front of the locomotive: the end of the train nearest to Stavanger (m).
    pub front_s: f32,
    /// Along increasing distance (m/s): negative towards Stavanger.
    pub speed: f32,
}

impl Oncoming {
    /// The end of the train nearest to Mariero (m).
    pub fn tail_s(&self) -> f32 {
        self.front_s + train_length()
    }

    /// Velocity in the world at the place `s` on its track.
    pub fn velocity(&self, track: &Track, s: f32) -> Vec3 {
        track.tangent(s) * self.speed
    }

    /// The place on the train nearest to `p`, as a distance along its track.
    pub fn nearest_s(&self, track: &Track, p: Vec3) -> f32 {
        track.nearest(p).0.clamp(self.front_s, self.tail_s())
    }
}

/// The track the other train runs on, if there is one.
pub fn track(route: &Route) -> Option<&Track> {
    route.second_track.as_ref()
}

/// The departures that a leg can have.
pub fn departures(leg: Leg) -> [f32; 3] {
    match leg {
        Leg::Outbound => OUTBOUND_DEPARTURES,
        Leg::Return => RETURN_DEPARTURES,
    }
}

/// The departure for a seed; each comes up about equally often, whatever
/// [`crate::signals::Situation::draw`] makes of the same seed.
fn draw_departure(leg: Leg, seed: u32) -> f32 {
    let options = departures(leg);
    let n = options.len();
    options[(hash01(seed, 2, 7) * n as f32) as usize % n]
}

/// A stretch of the track where the front of the locomotive must keep to a speed (m/s).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stretch {
    s0: f32,
    s1: f32,
    limit: f32,
}

/// The limits of our line as they apply to the position of the other train's front: the
/// lowest one anywhere under the train, as in [`Route::limit_at`].
fn stretches(route: &Route, ours: &Track, second: &Track) -> Vec<Stretch> {
    let changes: Vec<(f32, f32)> = route
        .speed_limits
        .windows(2)
        .map(|w| (second.nearest(ours.position(w[1].s0)).0, w[1].kmh))
        .collect();
    let first = route.speed_limits.first().map_or(100.0, |l| l.kmh);
    // Each limit from where it starts, the first one from before the line.
    let limits: Vec<(f32, f32)> = std::iter::once((f32::NEG_INFINITY, first))
        .chain(changes)
        .collect();
    // The lowest limit changes where either end of the train gets to a new one.
    let mut cuts = vec![0.0, second.length()];
    for &(from, _) in &limits[1..] {
        cuts.extend([from - train_length(), from]);
    }
    cuts.retain(|s| (0.0..=second.length()).contains(s));
    cuts.sort_by(f32::total_cmp);
    cuts.windows(2)
        .filter(|w| w[1] > w[0])
        .map(|w| {
            let (front, tail) = ((w[0] + w[1]) / 2.0, (w[0] + w[1]) / 2.0 + train_length());
            let under = limits.iter().enumerate().filter(|(i, (from, _))| {
                let to = limits.get(i + 1).map_or(f32::INFINITY, |next| next.0);
                *from < tail && to > front
            });
            let kmh = under.map(|(_, l)| l.1).fold(f32::INFINITY, f32::min);
            Stretch {
                s0: w[0],
                s1: w[1],
                limit: kmh / 3.6,
            }
        })
        .collect()
}

/// Where the front stands at each station, centred on the platform: the ones of the second
/// track, and at Stavanger, where it has none of its own, the nearest one of ours.
fn halts(route: &Route, ours: &Track, second: &Track) -> Option<Vec<f32>> {
    let beside = |p: &Platform| Platform {
        s0: second.nearest(ours.position(p.s0)).0,
        s1: second.nearest(ours.position(p.s1)).0,
        ..p.clone()
    };
    let shared = route.platforms.iter().filter(|p| p.side > 0.0).map(beside);
    let platforms: Vec<Platform> = route
        .other_platforms
        .iter()
        .cloned()
        .chain(shared)
        .collect();
    route
        .stations
        .iter()
        .map(|station| {
            let at = second.nearest(ours.position(station.s)).0;
            platforms
                .iter()
                .find(|p| {
                    (p.s0 - STATION_MATCH..=p.s1 + STATION_MATCH).contains(&at)
                        && p.s1 - p.s0 >= train_length()
                })
                .map(|p| (p.s0 + p.s1 - train_length()) / 2.0)
        })
        .collect()
}

/// A part of a run with constant acceleration, from `t` seconds after the departure.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Piece {
    t: f32,
    front_s: f32,
    speed: f32,
    accel: f32,
}

/// A run from the first of the stops to the last, worked out once.
#[derive(Clone, Debug, PartialEq)]
struct Run {
    /// In order of time; the last one is the stand at the end.
    pieces: Vec<Piece>,
}

impl Run {
    /// As fast as the limits allow from stop to stop, with [`STOP_TIME`] at those between.
    fn new(stops: &[f32], stretches: &[Stretch]) -> Self {
        let mut pieces = Vec::new();
        let mut t = 0.0;
        for (i, leg) in stops.windows(2).enumerate() {
            if i > 0 {
                pieces.push(Piece {
                    t,
                    front_s: leg[0],
                    speed: 0.0,
                    accel: 0.0,
                });
                t += STOP_TIME;
            }
            t = push_drive(&mut pieces, t, leg[0], leg[1], stretches);
        }
        pieces.push(Piece {
            t,
            front_s: stops[stops.len() - 1],
            speed: 0.0,
            accel: 0.0,
        });
        Self { pieces }
    }

    /// Position and speed `t` seconds after the departure: standing before it, and after the
    /// arrival.
    fn at(&self, t: f32) -> Oncoming {
        let next = self.pieces.partition_point(|p| p.t <= t);
        let Some(p) = next.checked_sub(1).map(|i| self.pieces[i]) else {
            return Oncoming {
                front_s: self.pieces[0].front_s,
                speed: 0.0,
            };
        };
        let dt = t - p.t;
        Oncoming {
            front_s: p.front_s + p.speed * dt + p.accel * dt * dt / 2.0,
            speed: p.speed + p.accel * dt,
        }
    }
}

/// Adds the drive from a stand at `from` to a stand at `to`, starting at `t`. Returns when it
/// arrives.
fn push_drive(
    pieces: &mut Vec<Piece>,
    mut t: f32,
    from: f32,
    to: f32,
    stretches: &[Stretch],
) -> f32 {
    let dir = (to - from).signum();
    let (lo, hi) = (from.min(to), from.max(to));
    // (length, limit) in the order they are driven.
    let mut parts: Vec<(f32, f32)> = stretches
        .iter()
        .map(|p| (p.s1.min(hi) - p.s0.max(lo), p.limit))
        .filter(|p| p.0 > 0.0)
        .collect();
    if dir < 0.0 {
        parts.reverse();
    }
    // Highest speed at the ends of the parts: from a stand, to a stand, and in between no
    // more than can be reached and braked from.
    let n = parts.len();
    let mut ends = vec![0.0_f32; n + 1];
    for i in 1..n {
        let reached = (ends[i - 1].powi(2) + 2.0 * ACCELERATION * parts[i - 1].0).sqrt();
        ends[i] = parts[i - 1].1.min(parts[i].1).min(reached);
    }
    for i in (1..n).rev() {
        let braked = (ends[i + 1].powi(2) + 2.0 * ACCELERATION * parts[i].0).sqrt();
        ends[i] = ends[i].min(braked);
    }

    let mut s = from;
    for (i, &(length, limit)) in parts.iter().enumerate() {
        let (v0, v1) = (ends[i], ends[i + 1]);
        let peak = (ACCELERATION * length + (v0 * v0 + v1 * v1) / 2.0)
            .sqrt()
            .min(limit);
        let faster = (peak * peak - v0 * v0) / (2.0 * ACCELERATION);
        let slower = (peak * peak - v1 * v1) / (2.0 * ACCELERATION);
        let steady = (length - faster - slower).max(0.0);
        for (time, distance, speed, accel) in [
            ((peak - v0) / ACCELERATION, faster, v0, ACCELERATION),
            (steady / peak, steady, peak, 0.0),
            ((peak - v1) / ACCELERATION, slower, peak, -ACCELERATION),
        ] {
            if time > 0.0 {
                pieces.push(Piece {
                    t,
                    front_s: s,
                    speed: speed * dir,
                    accel: accel * dir,
                });
                t += time;
                s += distance * dir;
            }
        }
    }
    t
}

/// The other train's runs, and when it departs on this leg.
#[derive(Resource, Clone, Debug)]
pub struct Timetable {
    /// While the player is on the outbound and on the return leg.
    runs: [Run; 2],
    /// Seconds after the player's scheduled departure. The same again after a restart.
    pub departure: f32,
}

impl Timetable {
    /// For the first leg of the game. `None` without a second track or its stations.
    pub fn new(route: &Route, ours: &Track) -> Option<Self> {
        let second = track(route)?;
        let mut stops = halts(route, ours, second).filter(|stops| stops.len() >= 2)?;
        let stretches = stretches(route, ours, second);
        let back = Run::new(&stops, &stretches);
        stops.reverse();
        Some(Self {
            runs: [Run::new(&stops, &stretches), back],
            departure: FIRST_DEPARTURE,
        })
    }

    /// Chooses the departure for a new leg.
    pub fn draw(&mut self, leg: Leg, seed: u32) {
        self.departure = draw_departure(leg, seed);
    }

    /// Where the train is, which depends on nothing but the leg and its clock.
    pub fn at(&self, service: &Service) -> Oncoming {
        let run = match service.leg {
            Leg::Outbound => &self.runs[0],
            Leg::Return => &self.runs[1],
        };
        let mut train = run.at(service.clock - service.stops[0].depart - self.departure);
        if !service.clock_runs() {
            train.speed = 0.0;
        }
        train
    }
}

/// Keeps the other train in one place, for screenshots.
#[derive(Resource, Clone, Copy, Debug)]
pub struct Pinned(pub Oncoming);

/// Moves the other train to where it is at this time of the service.
pub fn run_oncoming(
    service: Res<Service>,
    timetable: Res<Timetable>,
    pinned: Option<Res<Pinned>>,
    mut oncoming: ResMut<Oncoming>,
) {
    let now = pinned.map_or_else(|| timetable.at(&service), |p| p.0);
    oncoming.set_if_neq(now);
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::route::{ASSET_DIR, load_route};
    use crate::service::Phase;

    const LEGS: [Leg; 2] = [Leg::Outbound, Leg::Return];

    fn real() -> (Track, Route, Timetable) {
        let (track, route) = load_route(Path::new(ASSET_DIR)).expect("route data");
        let timetable = Timetable::new(&route, &track).expect("second track");
        (track, route, timetable)
    }

    /// The last piece starts at the arrival.
    fn duration(run: &Run) -> f32 {
        run.pieces[run.pieces.len() - 1].t
    }

    #[test]
    fn the_nearest_place_is_on_the_train() {
        let track = Track::open_line(&[Vec3::ZERO, Vec3::Z * -200.0, Vec3::Z * -600.0]);
        let train = Oncoming {
            front_s: 200.0,
            speed: -20.0,
        };
        for (z, s) in [(-50.0, 200.0), (-250.0, 250.0), (-500.0, train.tail_s())] {
            let at = train.nearest_s(&track, Vec3::new(4.5, 2.0, z));
            assert!((at - s).abs() < 0.5, "{at} for {z}");
        }
        let v = train.velocity(&track, 200.0);
        assert!(v.distance(Vec3::Z * 20.0) < 0.1, "{v}");
    }

    #[test]
    fn it_keeps_the_limits_and_never_jumps() {
        const DT: f32 = 0.05;
        let (track, route, timetable) = real();
        let second = route.second_track.as_ref().unwrap();
        // Where our limit changes, found from the other side.
        let low_until = route.speed_limits[0].s1;
        for run in &timetable.runs {
            assert!((270.0..290.0).contains(&duration(run)), "{}", duration(run));
            let mut before = run.at(-10.0);
            let mut fastest = [0.0_f32; 2];
            for i in 0..(300.0 / DT) as usize {
                let now = run.at(i as f32 * DT);
                let jump = now.front_s - before.front_s - (now.speed + before.speed) / 2.0 * DT;
                assert!(i == 0 || jump.abs() < 0.01, "{before:?} {now:?}");
                let change = (now.speed - before.speed).abs();
                assert!(change <= ACCELERATION * DT * 1.01, "{before:?} {now:?}");
                let front = track.nearest(second.position(now.front_s)).0;
                let low = front < low_until - 0.5;
                let kmh = now.speed.abs() * 3.6;
                assert!(kmh < if low { 40.01 } else { 100.01 }, "{now:?}");
                let k = usize::from(!low);
                fastest[k] = fastest[k].max(kmh);
                before = now;
            }
            // It also makes use of them.
            assert!(fastest[0] > 39.9 && fastest[1] > 99.9, "{fastest:?}");
        }
    }

    #[test]
    fn it_stands_within_its_platforms() {
        let (track, route, timetable) = real();
        let second = route.second_track.as_ref().unwrap();
        for (run, dir) in timetable.runs.iter().zip([-1.0, 1.0]) {
            let paradis = run
                .pieces
                .iter()
                .position(|p| p.speed == 0.0 && p.accel == 0.0)
                .unwrap();
            let stand = run.pieces[paradis + 1].t - run.pieces[paradis].t;
            assert!((stand - STOP_TIME).abs() < 1e-3);
            let mut stands = [-100.0, run.pieces[paradis].t + 10.0, 1000.0].map(|t| run.at(t));
            if dir < 0.0 {
                stands.reverse();
            }
            assert!(stands.iter().all(|s| s.speed == 0.0));
            let [stavanger, paradis, mariero] = stands;
            for (at, p) in [paradis, mariero].iter().zip(&route.other_platforms) {
                assert!(at.front_s > p.s0 && at.tail_s() < p.s1, "{at:?} {p:?}");
            }
            // Beside the platform between the tracks, which is measured along ours.
            let beside = |s: f32| track.nearest(second.position(s)).0;
            let p = &route.platforms[0];
            assert!(beside(stavanger.front_s) > p.s0 && beside(stavanger.tail_s()) < p.s1);
        }
    }

    #[test]
    fn it_follows_the_clock_only_and_stands_with_it() {
        let (_, route, mut timetable) = real();
        for leg in LEGS {
            let mut service = Service::new(&route, leg).unwrap();
            for departure in departures(leg) {
                timetable.departure = departure;
                service.phase = Phase::Running;
                service.clock = service.stops[0].depart + departure + 60.0;
                let moving = timetable.at(&service);
                assert!(moving.speed * leg.dir() < -10.0, "{moving:?}");
                // Late, or a clock from before the leg.
                service.at = 2;
                assert_eq!(timetable.at(&service), moving);
                let clock = std::mem::replace(&mut service.clock, -5000.0);
                assert_eq!(timetable.at(&service).speed, 0.0);
                service.clock = clock;
                for phase in [Phase::Briefing, Phase::Finished, Phase::Failed] {
                    service.phase = phase;
                    let stands = timetable.at(&service);
                    assert_eq!((stands.front_s, stands.speed), (moving.front_s, 0.0));
                }
            }
        }
    }

    #[test]
    fn departures_vary_independently_of_the_signals() {
        use crate::signals::Situation;
        let (_, _, mut timetable) = real();
        assert_eq!(timetable.departure, 120.0);
        for leg in LEGS {
            // Seeds as they come: milliseconds, some seconds apart.
            let mut counts = [[0; 3]; 3];
            for i in 0..3000_u32 {
                let seed = 1_234_567_890_u32.wrapping_add(i * 7919);
                timetable.draw(leg, seed);
                let k = departures(leg)
                    .iter()
                    .position(|d| *d == timetable.departure);
                let situation = match Situation::draw(leg, seed) {
                    Situation::Clear => 0,
                    Situation::OpensOnApproach(_) => 1,
                    Situation::Held(_) => 2,
                };
                counts[situation][k.unwrap()] += 1;
            }
            assert!(
                counts.iter().flatten().all(|n| (230..440).contains(n)),
                "{counts:?}"
            );
        }
    }

    #[test]
    fn no_other_train_without_a_second_track_or_stations() {
        let (track, mut route, _) = real();
        route.second_track = None;
        assert!(Timetable::new(&route, &track).is_none());
        let (track, mut route, _) = real();
        route.stations.clear();
        assert!(Timetable::new(&route, &track).is_none());
    }
}
