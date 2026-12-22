//! The passenger service: stopping at platforms, doors, timetable and scoring.
//! `Service::update` is pure (no Bevy systems or wall clock) so whole runs are unit tested.
//! See `docs/plan-station-stops.md` for the reasoning behind the numbers.

use std::collections::VecDeque;

use bevy::prelude::*;

use crate::camera::CameraRig;
use crate::controls::Controls;
use crate::physics::DriveInput;
use crate::route::{Platform, Route};
use crate::train::{Step, Train, start_head, train_length};

/// Clock time (s after midnight) that timetable times count from: 12:00:00.
const CLOCK_ZERO: f32 = 12.0 * 3600.0;
/// (arrive, depart) per stop in travel order, seconds after `CLOCK_ZERO`.
const OUTBOUND_TIMES: [(f32, f32); 3] = [(0.0, 0.0), (125.0, 150.0), (315.0, 315.0)];
const RETURN_TIMES: [(f32, f32); 3] = [(600.0, 600.0), (780.0, 805.0), (920.0, 920.0)];
/// A leg starts this long before its first departure (s).
const LEAD_IN: f32 = 20.0;

const DOOR_OPEN_TIME: f32 = 2.0;
const DOOR_CLOSE_TIME: f32 = 3.0;
/// Shortest time the doors stay open for passengers (s).
const MIN_BOARDING: f32 = 15.0;
/// Pause at the terminus between open doors and the results (s).
const TERMINUS_PAUSE: f32 = 1.0;
/// How far either end may stick out of the platform with the doors still usable (m).
const PLATFORM_TOLERANCE: f32 = 0.5;
/// A station belongs to a platform that reaches within this distance of it (m).
const STATION_MATCH: f32 = 50.0;
/// Below this speed the train cannot be passing a platform (m/s).
const PASSING_SPEED: f32 = 0.5;
/// How long a message such as "wrong side" stays up (s).
const NOTICE_TIME: f32 = 4.0;

/// Final deceleration is averaged over this long before standstill (s).
const FINAL_WINDOW: f32 = 0.5;
/// Final deceleration for full smoothness points, and the one scoring the minimum (m/s^2).
const SMOOTH_DECEL: f32 = 0.3;
const HARSH_DECEL: f32 = 1.0;
/// Fastest contact with a buffer stop that does not end the leg: 15 km/h.
const SAFE_BUFFER_SPEED: f32 = 15.0 / 3.6;
const BUFFER_PENALTY: f32 = 10.0;
const WRONG_DOOR_PENALTY: f32 = 5.0;
const MAX_OVERSPEED_PENALTY: f32 = 10.0;
/// Exceeding the speed limit costs points from this much over it (km/h).
const SPEEDING_MARGIN: f32 = 5.0;

pub const MAX_POINTS: u32 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leg {
    /// Stavanger to Mariero, locomotive leading.
    Outbound,
    /// Mariero to Stavanger, carriages leading.
    Return,
}

impl Leg {
    /// +1 along increasing track distance, -1 against it.
    pub fn dir(self) -> f32 {
        match self {
            Leg::Outbound => 1.0,
            Leg::Return => -1.0,
        }
    }

    pub fn other(self) -> Leg {
        match self {
            Leg::Outbound => Leg::Return,
            Leg::Return => Leg::Outbound,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Waiting for the player to start; the clock stands still.
    Briefing,
    Opening,
    Boarding,
    /// Boarding is over; waiting for the player to close the doors.
    Ready,
    Closing,
    /// Doors locked, under way to the next stop.
    Running,
    /// Doors open at the terminus, results shown.
    Finished,
    /// Hit a buffer stop too fast.
    Failed,
}

#[derive(Clone, Debug)]
pub struct StopPoint {
    pub name: String,
    pub platform: Platform,
    /// There is a platform on the other side of the track too.
    pub both_sides: bool,
    /// `Train::head_s` of a perfect stop; the same in both directions.
    pub head_s: f32,
    /// Seconds on the service clock.
    pub arrive: f32,
    pub depart: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    WrongSide,
    Missed(usize),
    BufferTouched,
}

/// Points of one stop, by category.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Points {
    pub accuracy: f32,
    pub smoothness: f32,
    pub punctuality: f32,
    pub penalty: f32,
}

impl Points {
    pub fn total(&self) -> u32 {
        (self.accuracy + self.smoothness + self.punctuality - self.penalty)
            .max(0.0)
            .round() as u32
    }
}

#[derive(Clone, Debug)]
pub struct StopResult {
    pub name: String,
    pub missed: bool,
    /// Distance past (+) or short of (-) the mark (m).
    pub error_m: f32,
    /// Seconds after the scheduled arrival; negative when early.
    pub late: f32,
    pub points: Points,
}

/// Scores a stop. `final_decel` is `None` after an emergency brake application.
pub fn score(error_m: f32, final_decel: Option<f32>, late: f32, penalty: f32) -> Points {
    Points {
        accuracy: 40.0 * ((20.0 - error_m.abs()) / 18.0).clamp(0.0, 1.0),
        smoothness: final_decel.map_or(0.0, |d| {
            let harsh = ((d - SMOOTH_DECEL) / (HARSH_DECEL - SMOOTH_DECEL)).clamp(0.0, 1.0);
            30.0 - 20.0 * harsh
        }),
        punctuality: 30.0 * ((60.0 - late) / 50.0).clamp(0.0, 1.0),
        penalty,
    }
}

/// True when a speed (m/s) is so far above the limit (km/h) that it costs points.
pub fn is_speeding(speed: f32, limit: f32) -> bool {
    speed.abs() * 3.6 >= limit + SPEEDING_MARGIN
}

/// How smoothly the train is being driven to the next stop.
#[derive(Debug, Default)]
struct Ride {
    /// Recent (dt, deceleration), covering `FINAL_WINDOW`.
    window: VecDeque<(f32, f32)>,
    /// Harshest final deceleration of the halts made inside the platform.
    worst_final: Option<f32>,
    emergency: bool,
    overspeed_time: f32,
    penalty: f32,
}

impl Ride {
    fn push(&mut self, step: &Step) {
        if step.dt <= 0.0 {
            return;
        }
        self.window.push_back((step.dt, step.decel));
        let mut total: f32 = self.window.iter().map(|w| w.0).sum();
        while let Some(&(dt, _)) = self.window.front()
            && total - dt >= FINAL_WINDOW
        {
            total -= dt;
            self.window.pop_front();
        }
    }

    fn mean_decel(&self) -> f32 {
        let time: f32 = self.window.iter().map(|w| w.0).sum();
        let sum: f32 = self.window.iter().map(|w| w.0 * w.1).sum();
        if time > 0.0 { sum / time } else { 0.0 }
    }

    fn total_penalty(&self) -> f32 {
        self.penalty + self.overspeed_time.floor().min(MAX_OVERSPEED_PENALTY)
    }
}

/// Where the train stands relative to a platform.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Alignment {
    /// All doors are at the platform.
    Full,
    /// Partly at it: move this far in the direction of the leg (negative: back up).
    Partly(f32),
    Away,
}

/// Player input for one frame. Door sides are relative to the direction of the leg.
#[derive(Clone, Copy, Debug, Default)]
pub struct ServiceInput {
    pub left: bool,
    pub right: bool,
    pub confirm: bool,
    pub emergency: bool,
}

#[derive(Resource, Debug)]
pub struct Service {
    pub leg: Leg,
    /// In travel order; the first is where the leg starts.
    pub stops: Vec<StopPoint>,
    /// Index of the stop the train is at or heading for.
    pub at: usize,
    pub phase: Phase,
    /// 0 closed .. 1 open.
    pub doors: f32,
    /// Side of the open doors: +1 right of increasing `s`, -1 left.
    pub door_side: f32,
    /// Seconds after 12:00:00.
    pub clock: f32,
    pub results: Vec<StopResult>,
    pub notice: Option<(Notice, f32)>,
    /// Time since the doors finished opening (s).
    boarded: f32,
    ride: Ride,
}

/// The stops along the route with their platforms, in order of increasing `s` (times unset).
pub fn stop_points(route: &Route) -> Vec<StopPoint> {
    let length = train_length();
    let mut stops = Vec::new();
    for st in &route.stations {
        let mut fits: Vec<&Platform> = route
            .platforms
            .iter()
            .filter(|p| (p.s0 - STATION_MATCH..=p.s1 + STATION_MATCH).contains(&st.s))
            .filter(|p| p.s1 - p.s0 >= length)
            .collect();
        fits.sort_by(|a, b| a.inner.total_cmp(&b.inner));
        let Some(&platform) = fits.first() else {
            continue;
        };
        // Centred on the platform, except at the start of the line where the train begins.
        let head_s = if stops.is_empty() {
            start_head()
        } else {
            (platform.s0 + platform.s1 + length) / 2.0
        };
        stops.push(StopPoint {
            name: st.name.clone(),
            platform: platform.clone(),
            both_sides: fits.iter().any(|p| p.side != platform.side),
            head_s,
            arrive: 0.0,
            depart: 0.0,
        });
    }
    stops
}

impl Service {
    /// The service for one leg, or `None` if the route lacks the stations of the timetable.
    pub fn new(route: &Route, leg: Leg) -> Option<Self> {
        let mut stops = stop_points(route);
        let times = match leg {
            Leg::Outbound => OUTBOUND_TIMES,
            Leg::Return => {
                stops.reverse();
                RETURN_TIMES
            }
        };
        if stops.len() != times.len() {
            return None;
        }
        for (stop, (arrive, depart)) in stops.iter_mut().zip(times) {
            (stop.arrive, stop.depart) = (arrive, depart);
        }
        Some(Self {
            leg,
            clock: stops[0].depart - LEAD_IN,
            door_side: stops[0].platform.side,
            stops,
            at: 0,
            // The return follows directly from the results of the outbound leg.
            phase: match leg {
                Leg::Outbound => Phase::Briefing,
                Leg::Return => Phase::Boarding,
            },
            doors: 1.0,
            results: Vec::new(),
            notice: None,
            boarded: 0.0,
            ride: Ride::default(),
        })
    }

    pub fn stop(&self) -> &StopPoint {
        &self.stops[self.at]
    }

    pub fn at_terminus(&self) -> bool {
        self.at + 1 == self.stops.len()
    }

    /// The train may only move with the doors closed and the leg under way.
    pub fn holds_train(&self) -> bool {
        self.phase != Phase::Running
    }

    /// The driver's input as the train gets it: brakes on, no traction while it is held.
    pub fn interlock(&self, input: DriveInput) -> DriveInput {
        if self.holds_train() {
            DriveInput {
                throttle: 0.0,
                brake: 1.0,
                emergency: false,
                ..input
            }
        } else {
            input
        }
    }

    /// Metres left to the stopping mark in the direction of the leg; negative past it.
    pub fn distance_to_mark(&self, train: &Train) -> f32 {
        (self.stop().head_s - train.head_s) * self.leg.dir()
    }

    /// Side of the platform relative to the leg: +1 right, -1 left.
    pub fn platform_side(&self) -> f32 {
        self.stop().platform.side * self.leg.dir()
    }

    pub fn alignment(&self, train: &Train) -> Alignment {
        let p = &self.stop().platform;
        let (tail, head) = (train.head_s - train_length(), train.head_s);
        // How far each end sticks out of the platform.
        let (low, high) = (p.s0 - tail, head - p.s1);
        if head <= p.s0 || tail >= p.s1 {
            Alignment::Away
        } else if low > PLATFORM_TOLERANCE {
            Alignment::Partly(low * self.leg.dir())
        } else if high > PLATFORM_TOLERANCE {
            Alignment::Partly(-high * self.leg.dir())
        } else {
            Alignment::Full
        }
    }

    /// Points so far on this leg and the most that could have been scored.
    pub fn total(&self) -> (u32, u32) {
        (
            self.results.iter().map(|r| r.points.total()).sum(),
            self.results.len() as u32 * MAX_POINTS,
        )
    }

    /// Advances the service by one simulation step that has already moved the train.
    pub fn update(&mut self, input: &ServiceInput, route: &Route, train: &Train, step: &Step) {
        if self.phase == Phase::Briefing {
            if input.confirm {
                self.phase = Phase::Boarding;
            }
            return;
        }
        if matches!(self.phase, Phase::Finished | Phase::Failed) {
            return;
        }
        self.clock += step.dt;
        if let Some((_, left)) = &mut self.notice {
            *left -= step.dt;
            if *left <= 0.0 {
                self.notice = None;
            }
        }
        match self.phase {
            Phase::Opening => {
                self.doors = (self.doors + step.dt / DOOR_OPEN_TIME).min(1.0);
                if self.doors >= 1.0 {
                    self.boarded = 0.0;
                    self.phase = Phase::Boarding;
                }
            }
            Phase::Boarding => {
                self.boarded += step.dt;
                if self.at_terminus() {
                    if self.boarded >= TERMINUS_PAUSE {
                        self.phase = Phase::Finished;
                    }
                } else if self.boarded >= MIN_BOARDING
                    && self.clock >= self.stop().depart - DOOR_CLOSE_TIME
                {
                    self.phase = Phase::Ready;
                }
            }
            Phase::Ready => {
                if input.left || input.right {
                    self.phase = Phase::Closing;
                }
            }
            Phase::Closing => {
                self.doors = (self.doors - step.dt / DOOR_CLOSE_TIME).max(0.0);
                if self.doors <= 0.0 {
                    self.phase = Phase::Running;
                    self.head_for_next();
                }
            }
            Phase::Running => self.run(input, route, train, step),
            Phase::Briefing | Phase::Finished | Phase::Failed => {}
        }
    }

    fn head_for_next(&mut self) {
        self.at += 1;
        self.ride = Ride::default();
    }

    fn notify(&mut self, notice: Notice) {
        self.notice = Some((notice, NOTICE_TIME));
    }

    fn run(&mut self, input: &ServiceInput, route: &Route, train: &Train, step: &Step) {
        self.ride.push(step);
        self.ride.emergency |= input.emergency;
        if let Some(speed) = step.buffer_speed {
            if speed > SAFE_BUFFER_SPEED {
                self.phase = Phase::Failed;
                return;
            }
            self.ride.penalty += BUFFER_PENALTY;
            self.notify(Notice::BufferTouched);
        }
        let limit = route.limit_at(train);
        if limit.is_some_and(|l| is_speeding(train.speed, l)) {
            self.ride.overspeed_time += step.dt;
        }

        let alignment = self.alignment(train);
        if step.stopped && alignment == Alignment::Full {
            let d = self.ride.mean_decel();
            self.ride.worst_final = Some(self.ride.worst_final.map_or(d, |w| w.max(d)));
        }
        if train.speed == 0.0 && alignment == Alignment::Full && (input.left || input.right) {
            self.try_doors(input, train);
        } else if alignment == Alignment::Away
            && !self.at_terminus()
            && self.distance_to_mark(train) < 0.0
            && train.speed * self.leg.dir() > PASSING_SPEED
        {
            self.results.push(StopResult {
                name: self.stop().name.clone(),
                missed: true,
                error_m: 0.0,
                late: 0.0,
                points: Points::default(),
            });
            self.notify(Notice::Missed(self.at));
            self.head_for_next();
        }
    }

    fn try_doors(&mut self, input: &ServiceInput, train: &Train) {
        // Pressing both keys counts as the right-hand one.
        let side = if input.right { 1.0 } else { -1.0 } * self.leg.dir();
        if side != self.stop().platform.side && !self.stop().both_sides {
            self.ride.penalty += WRONG_DOOR_PENALTY;
            self.notify(Notice::WrongSide);
            return;
        }
        let error_m = -self.distance_to_mark(train);
        let late = self.clock - self.stop().arrive;
        // Without a halt by the brakes (nudged to a stand by the buffer) it was not smooth.
        let final_decel =
            (!self.ride.emergency).then(|| self.ride.worst_final.unwrap_or(HARSH_DECEL));
        self.results.push(StopResult {
            name: self.stop().name.clone(),
            missed: false,
            error_m,
            late,
            points: score(error_m, final_decel, late, self.ride.total_penalty()),
        });
        self.notice = None;
        self.door_side = side;
        self.phase = Phase::Opening;
    }
}

/// Reads the service keys (Q/E doors, Enter continue, Backspace restart) and advances the
/// service by the step the train has just made.
#[allow(clippy::too_many_arguments)]
pub fn update_service(
    keys: Res<ButtonInput<KeyCode>>,
    route: Res<Route>,
    mut step: ResMut<Step>,
    mut service: ResMut<Service>,
    mut train: ResMut<Train>,
    mut controls: ResMut<Controls>,
    mut rig: ResMut<CameraRig>,
) {
    let confirm = keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]);
    if keys.just_pressed(KeyCode::Backspace) {
        if let Some(fresh) = Service::new(&route, service.leg) {
            train.head_s = fresh.stop().head_s;
            train.speed = 0.0;
            *service = fresh;
            *controls = Controls::default();
            *step = Step::default();
            rig.cut();
        }
        return;
    }
    if service.phase == Phase::Finished && confirm {
        // Straight on in the other direction, from where the train stands.
        if let Some(mut next) = Service::new(&route, service.leg.other()) {
            next.phase = Phase::Boarding;
            *service = next;
        }
        return;
    }
    let input = ServiceInput {
        left: keys.just_pressed(KeyCode::KeyQ),
        right: keys.just_pressed(KeyCode::KeyE),
        confirm,
        emergency: controls.emergency,
    };
    service.update(&input, &route, &train, &step);
    if service.holds_train() {
        // The lever must not be set up in advance, or the train would jerk away.
        controls.throttle = 0.0;
    }
}

/// Stars for a share of the possible points: 85 % three, 60 % two, 30 % one.
pub fn stars(points: u32, max: u32) -> usize {
    let share = points as f32 / max.max(1) as f32;
    [0.30, 0.60, 0.85].iter().filter(|&&t| share >= t).count()
}

/// Service clock as `12:01:40`.
pub fn clock_text(clock: f32) -> String {
    let t = (CLOCK_ZERO + clock).max(0.0) as u32;
    format!("{:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::physics::Reverser;
    use crate::route::{ASSET_DIR, load_route};
    use crate::track::Track;
    use crate::train::step_train;

    const DT: f32 = 1.0 / 60.0;
    const LEFT: ServiceInput = ServiceInput {
        left: true,
        right: false,
        confirm: false,
        emergency: false,
    };
    const RIGHT: ServiceInput = ServiceInput {
        left: false,
        right: true,
        ..LEFT
    };
    const NONE: ServiceInput = ServiceInput {
        left: false,
        ..LEFT
    };

    fn real() -> (Track, Route) {
        load_route(Path::new(ASSET_DIR)).expect("route data")
    }

    fn still(dt: f32) -> Step {
        Step { dt, ..default() }
    }

    fn standing(head_s: f32) -> Train {
        Train { head_s, speed: 0.0 }
    }

    /// Outbound service under way to stop `at`.
    fn running(route: &Route, leg: Leg, at: usize) -> Service {
        let mut s = Service::new(route, leg).unwrap();
        (s.phase, s.doors, s.at) = (Phase::Running, 0.0, at);
        s.clock = s.stops[at].arrive;
        s
    }

    #[test]
    fn stops_fit_their_platforms_in_both_directions() {
        let (_, route) = real();
        let out = Service::new(&route, Leg::Outbound).unwrap();
        let back = Service::new(&route, Leg::Return).unwrap();
        let heads: Vec<f32> = out.stops.iter().map(|s| s.head_s).collect();
        for (h, want) in heads.iter().zip([130.5, 1390.25, 4166.65]) {
            assert!((h - want).abs() < 0.1, "{h} vs {want}");
        }
        let mut back_heads: Vec<f32> = back.stops.iter().map(|s| s.head_s).collect();
        back_heads.reverse();
        assert_eq!(heads, back_heads);
        for service in [out, back] {
            for at in 0..3 {
                let s = running(&route, service.leg, at);
                assert_eq!(s.alignment(&standing(s.stop().head_s)), Alignment::Full);
            }
        }
    }

    #[test]
    fn stavanger_uses_the_nearer_platform_and_accepts_both_sides() {
        let (_, route) = real();
        let stops = stop_points(&route);
        assert_eq!(stops[0].platform.side, 1.0);
        assert!(stops[0].both_sides && !stops[1].both_sides && !stops[2].both_sides);
    }

    #[test]
    fn no_service_without_stations() {
        assert!(Service::new(&Route::default(), Leg::Outbound).is_none());
    }

    #[test]
    fn scoring_examples_from_the_plan() {
        assert_eq!(score(3.0, Some(0.35), 5.0, 0.0).total(), 96);
        assert_eq!(score(-7.0, Some(1.0), 20.0, 0.0).total(), 63);
        assert_eq!(score(14.0, None, 45.0, 5.0).total(), 17);
        assert_eq!(score(0.0, Some(0.0), -30.0, 0.0).total(), 100);
        assert_eq!(score(90.0, None, 300.0, 25.0).total(), 0);
    }

    #[test]
    fn doors_refuse_unless_stopped_at_the_platform_on_the_right_side() {
        let (_, route) = real();
        let mut s = running(&route, Leg::Outbound, 1);
        let mark = s.stop().head_s;
        let moving = Train {
            head_s: mark,
            speed: 0.3,
        };
        s.update(&RIGHT, &route, &moving, &still(DT));
        assert_eq!(s.phase, Phase::Running);
        s.update(&RIGHT, &route, &standing(mark + 50.0), &still(DT));
        assert_eq!(s.phase, Phase::Running);
        assert!(s.notice.is_none() && s.ride.penalty == 0.0);
        // Paradis is on the right on the way out.
        s.update(&LEFT, &route, &standing(mark), &still(DT));
        assert_eq!(s.phase, Phase::Running);
        assert_eq!(s.notice.unwrap().0, Notice::WrongSide);
        s.update(&RIGHT, &route, &standing(mark + 10.0), &still(DT));
        assert_eq!((s.phase, s.door_side), (Phase::Opening, 1.0));
        assert_eq!(s.results[0].points.penalty, WRONG_DOOR_PENALTY);
        assert!((s.results[0].error_m - 10.0).abs() < 1e-3);
        // ... and on the left on the way back, with short of the mark still negative.
        let mut s = running(&route, Leg::Return, 1);
        assert_eq!(s.platform_side(), -1.0);
        s.update(&LEFT, &route, &standing(mark + 10.0), &still(DT));
        assert_eq!((s.phase, s.door_side), (Phase::Opening, 1.0));
        assert!((s.results[0].error_m + 10.0).abs() < 1e-3);
    }

    #[test]
    fn alignment_says_which_way_to_move() {
        let (_, route) = real();
        for leg in [Leg::Outbound, Leg::Return] {
            let s = running(&route, leg, 1);
            let past = standing(s.stop().head_s + 50.0 * leg.dir());
            let short = standing(s.stop().head_s - 50.0 * leg.dir());
            assert!(matches!(s.alignment(&past), Alignment::Partly(d) if (d + 9.85).abs() < 0.1));
            assert!(matches!(s.alignment(&short), Alignment::Partly(d) if (d - 9.85).abs() < 0.1));
        }
        let s = running(&route, Leg::Outbound, 1);
        assert_eq!(s.alignment(&standing(700.0)), Alignment::Away);
    }

    #[test]
    fn train_is_held_until_the_doors_have_closed() {
        let (_, route) = real();
        let mut s = Service::new(&route, Leg::Outbound).unwrap();
        let train = standing(start_head());
        let full = DriveInput {
            throttle: 1.0,
            brake: 0.0,
            emergency: false,
            reverser: Reverser::Forward,
        };
        let clock = s.clock;
        s.update(&NONE, &route, &train, &still(DT));
        assert_eq!((s.phase, s.clock), (Phase::Briefing, clock));
        let confirm = ServiceInput {
            confirm: true,
            ..NONE
        };
        s.update(&confirm, &route, &train, &still(DT));
        let mut left_at = None;
        for _ in 0..(40.0 / DT) as usize {
            if s.phase == Phase::Running {
                left_at = Some(s.clock);
                break;
            }
            assert_eq!(s.interlock(full).throttle, 0.0);
            assert_eq!(s.interlock(full).brake, 1.0);
            s.update(&RIGHT, &route, &train, &still(DT));
        }
        // Doors shut right at the scheduled departure when closed at the first chance.
        assert!(left_at.unwrap().abs() < 0.2, "{left_at:?}");
        assert_eq!(s.interlock(full).throttle, 1.0);
        assert_eq!((s.at, s.doors), (1, 0.0));
    }

    #[test]
    fn late_arrival_still_gets_the_minimum_boarding_time() {
        let (_, route) = real();
        let mut s = running(&route, Leg::Outbound, 1);
        s.clock = s.stop().depart + 60.0;
        let train = standing(s.stop().head_s);
        s.update(&RIGHT, &route, &train, &still(DT));
        let opened = s.clock;
        while s.phase != Phase::Ready {
            s.update(&NONE, &route, &train, &still(DT));
        }
        let waited = s.clock - opened;
        assert!((waited - DOOR_OPEN_TIME - MIN_BOARDING).abs() < 0.2);
    }

    #[test]
    fn passing_paradis_is_a_miss_but_a_teleport_or_terminus_is_not() {
        let (_, route) = real();
        let mut s = running(&route, Leg::Outbound, 1);
        let far = s.stop().head_s + 170.0;
        s.update(&NONE, &route, &standing(far), &still(DT));
        assert_eq!(s.at, 1);
        let passing = Train {
            head_s: far,
            speed: 20.0,
        };
        s.update(&NONE, &route, &passing, &still(DT));
        assert_eq!((s.at, s.results.len()), (2, 1));
        assert!(s.results[0].missed);
        assert_eq!(s.notice.unwrap().0, Notice::Missed(1));

        let passing = Train {
            head_s: 4320.0,
            speed: 5.0,
        };
        s.update(&NONE, &route, &passing, &still(DT));
        assert_eq!((s.at, s.results.len()), (2, 1));
        assert_eq!(s.phase, Phase::Running);
    }

    #[test]
    fn buffer_stop_costs_points_or_ends_the_leg() {
        let (_, route) = real();
        let hit = |v: f32| Step {
            buffer_speed: Some(v),
            ..still(DT)
        };
        let mut s = running(&route, Leg::Return, 2);
        s.update(&NONE, &route, &standing(120.5), &hit(2.0));
        assert_eq!((s.phase, s.ride.penalty), (Phase::Running, BUFFER_PENALTY));
        s.update(&NONE, &route, &standing(120.5), &hit(6.0));
        assert_eq!(s.phase, Phase::Failed);
    }

    #[test]
    fn emergency_brake_forfeits_smoothness_only_for_that_stop() {
        let (_, route) = real();
        let mut s = running(&route, Leg::Outbound, 1);
        let mark = standing(s.stop().head_s);
        let emergency = ServiceInput {
            emergency: true,
            ..NONE
        };
        s.update(&emergency, &route, &mark, &still(DT));
        s.update(&RIGHT, &route, &mark, &still(DT));
        assert_eq!(s.results[0].points.smoothness, 0.0);
        s.head_for_next();
        assert!(!s.ride.emergency);
    }

    #[test]
    fn speeding_counts_from_5_km_h_over_the_limit() {
        let (_, route) = real();
        let penalty = |head_s: f32, kmh: f32, seconds: f32| {
            let mut s = running(&route, Leg::Outbound, 1);
            let train = Train {
                head_s,
                speed: kmh / 3.6,
            };
            for _ in 0..(seconds * 10.0) as usize {
                s.update(&NONE, &route, &train, &still(0.1));
            }
            s.ride.total_penalty()
        };
        assert_eq!(penalty(400.0, 44.0, 5.0), 0.0);
        assert_eq!(penalty(400.0, 46.0, 3.55), 3.0);
        assert_eq!(penalty(400.0, -46.0, 3.55), 3.0);
        assert_eq!(penalty(400.0, 80.0, 60.0), MAX_OVERSPEED_PENALTY);
        // The rear is still in the 40 stretch, then it is not.
        assert_eq!(penalty(600.0, 80.0, 3.55), 3.0);
        assert_eq!(penalty(700.0, 104.0, 60.0), 0.0);
        assert_eq!(penalty(700.0, 106.0, 3.55), 3.0);
    }

    #[test]
    fn final_deceleration_does_not_depend_on_the_frame_rate() {
        let mean = |dt: f32| {
            let mut ride = Ride::default();
            // One second at 1.0 m/s^2, then 0.25 s at 0.2 m/s^2: the window holds both.
            for (time, decel) in [(1.0, 1.0), (0.25, 0.2)] {
                for _ in 0..(time / dt).round() as usize {
                    ride.push(&Step { decel, ..still(dt) });
                }
            }
            ride.mean_decel()
        };
        assert!((mean(1.0 / 144.0) - 0.6).abs() < 0.03);
        assert!((mean(1.0 / 32.0) - 0.6).abs() < 0.05);
    }

    #[test]
    fn stars_and_clock_format() {
        assert_eq!(
            [stars(170, 200), stars(120, 200), stars(60, 200)],
            [3, 2, 1]
        );
        assert_eq!((stars(59, 200), stars(0, 0)), (0, 0));
        assert_eq!(clock_text(-20.0), "11:59:40");
        assert_eq!(clock_text(100.5), "12:01:40");
    }

    #[test]
    fn keys_start_restart_and_begin_the_return() {
        use bevy::ecs::system::RunSystemOnce;
        let (_, route) = real();
        let mut world = World::new();
        world.insert_resource(Service::new(&route, Leg::Outbound).unwrap());
        world.insert_resource(route);
        world.insert_resource(standing(start_head()));
        world.insert_resource(still(DT));
        world.init_resource::<Controls>();
        world.init_resource::<CameraRig>();
        let press = |world: &mut World, key: KeyCode| {
            let mut keys = ButtonInput::<KeyCode>::default();
            keys.press(key);
            world.insert_resource(keys);
            world.run_system_once(update_service).unwrap();
        };
        press(&mut world, KeyCode::Enter);
        assert_eq!(world.resource::<Service>().phase, Phase::Boarding);

        // The throttle cannot be set up in advance while the doors are open.
        world.resource_mut::<Controls>().throttle = 0.8;
        press(&mut world, KeyCode::KeyW);
        assert_eq!(world.resource::<Controls>().throttle, 0.0);

        // Restart in the middle of the line.
        world.resource_mut::<Service>().phase = Phase::Failed;
        world.insert_resource(Train {
            head_s: 2000.0,
            speed: 30.0,
        });
        press(&mut world, KeyCode::Backspace);
        assert_eq!(world.resource::<Service>().phase, Phase::Briefing);
        let train = world.resource::<Train>();
        assert_eq!((train.head_s, train.speed), (start_head(), 0.0));

        // The return starts from where the train stands, ready for boarding.
        world.resource_mut::<Service>().phase = Phase::Finished;
        world.resource_mut::<Train>().head_s = 4160.0;
        press(&mut world, KeyCode::Enter);
        let service = world.resource::<Service>();
        assert_eq!((service.leg, service.phase), (Leg::Return, Phase::Boarding));
        assert_eq!(service.stop().name, "Mariero");
        assert_eq!(world.resource::<Train>().head_s, 4160.0);

        // Restarting the return goes back to Mariero, not to Stavanger.
        press(&mut world, KeyCode::Backspace);
        assert!((world.resource::<Train>().head_s - 4166.65).abs() < 0.1);
    }

    /// Drives a whole leg like a careful player and returns the service at its end.
    fn drive_leg(leg: Leg, dt: f32) -> Service {
        let (track, route) = real();
        let mut service = Service::new(&route, leg).unwrap();
        let mut train = standing(service.stop().head_s);
        for _ in 0..(1200.0 / dt) as usize {
            if matches!(service.phase, Phase::Finished | Phase::Failed) {
                break;
            }
            let v = train.speed.abs();
            let d = service.distance_to_mark(&train).max(0.05);
            let limit = 0.95 * route.limit_at(&train).unwrap() / 3.6;
            // Braking needed for the stop, and for a lower limit further on.
            let mut needed = v * v / (2.0 * d);
            if let Some((next, ahead)) = route.next_limit(&train, leg.dir()) {
                let slower = 0.95 * next / 3.6;
                needed = needed.max((v * v - slower * slower) / (2.0 * ahead.max(1.0)));
            }
            let (throttle, brake) = if needed > 0.5 || v > limit {
                (0.0, needed.clamp(0.2, 1.0))
            } else if v < 0.95 * limit && needed < 0.4 {
                (1.0, 0.0)
            } else {
                (0.0, 0.0)
            };
            // Ease off just before the halt.
            let brake = if v < 0.5 && brake > 0.0 { 0.2 } else { brake };
            let input = service.interlock(DriveInput {
                throttle,
                brake: if d <= 0.3 { 0.3 } else { brake },
                emergency: false,
                reverser: if leg == Leg::Outbound {
                    Reverser::Forward
                } else {
                    Reverser::Reverse
                },
            });
            let step = step_train(&track, &mut train, &input, dt);
            let at_mark = train.speed == 0.0 && service.distance_to_mark(&train) < 2.0;
            let right = service.platform_side() > 0.0;
            let doors = service.phase == Phase::Ready || at_mark;
            let input = ServiceInput {
                left: doors && !right,
                right: doors && right,
                confirm: true,
                emergency: false,
            };
            service.update(&input, &route, &train, &step);
        }
        service
    }

    fn check_leg(leg: Leg) {
        let runs = [drive_leg(leg, 1.0 / 30.0), drive_leg(leg, 1.0 / 144.0)];
        for s in &runs {
            assert_eq!(s.phase, Phase::Finished, "{s:?}");
            assert_eq!(s.results.len(), 2);
            for r in &s.results {
                assert!(!r.missed && r.error_m.abs() < 2.0, "{r:?}");
                assert!(r.late < 10.0, "timetable too tight: {r:?}");
                assert!(r.late > -40.0, "timetable too slack: {r:?}");
                assert!(r.points.total() >= 90, "{r:?}");
            }
        }
        let (a, b) = (runs[0].total().0, runs[1].total().0);
        assert!(a.abs_diff(b) <= 5, "30 fps {a}, 144 fps {b}");
    }

    #[test]
    fn complete_outbound_run() {
        check_leg(Leg::Outbound);
    }

    #[test]
    fn complete_return_run() {
        check_leg(Leg::Return);
    }
}
