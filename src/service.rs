//! The passenger service: stopping at platforms, doors, timetable and scoring.
//! `Service::update` is pure (no Bevy systems or wall clock) so whole runs are unit tested.
//! See `docs/plan-station-stops.md` for the reasoning behind the numbers.

use std::collections::VecDeque;

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::camera::CameraRig;
use crate::conditions::TimeOfDay;
use crate::controls::Controls;
use crate::oncoming::Timetable;
use crate::passengers::Crowd;
use crate::physics::DriveInput;
use crate::route::{Platform, Route, STATION_MATCH};
use crate::signals::{Signals, Situations};
use crate::track::Track;
use crate::train::{Step, Train, start_head, train_length};

/// (arrive, depart) at every station from Stavanger on, seconds after the full hour at which
/// the clock of the chosen time of day starts. A run past the end of either list is not offered.
const OUTBOUND_TIMES: [(f32, f32); 11] = [
    (0.0, 0.0),
    (125.0, 150.0),
    (315.0, 340.0),
    (520.0, 545.0),
    (670.0, 695.0),
    (975.0, 1000.0),
    (1080.0, 1105.0),
    (1265.0, 1290.0),
    (1505.0, 1530.0),
    (1665.0, 1690.0),
    (1920.0, 1920.0),
];
/// The same for the way back, in the same order of stations.
const RETURN_TIMES: [(f32, f32); 11] = [
    (2240.0, 2240.0),
    (2090.0, 2115.0),
    (1900.0, 1925.0),
    (1695.0, 1720.0),
    (1545.0, 1570.0),
    (1235.0, 1260.0),
    (1130.0, 1155.0),
    (955.0, 980.0),
    (720.0, 745.0),
    (560.0, 585.0),
    (330.0, 330.0),
];
/// A leg starts this long before its first departure (s).
const LEAD_IN: f32 = 20.0;
/// Added to all of [`RETURN_TIMES`] (s), so that every return leg starts after its outbound leg
/// has arrived, even ten minutes late.
const RETURN_LATER: f32 = 2400.0;

/// When the trains are at the stations, by index along the line.
#[derive(Clone, Copy)]
struct Times<'a> {
    outbound: &'a [(f32, f32)],
    back: &'a [(f32, f32)],
    /// Added to all times on the way back.
    back_later: f32,
}

const TIMES: Times = Times {
    outbound: &OUTBOUND_TIMES,
    back: &RETURN_TIMES,
    back_later: RETURN_LATER,
};

impl Times<'_> {
    fn at(&self, leg: Leg, station: usize) -> Option<(f32, f32)> {
        let (times, later) = match leg {
            Leg::Outbound => (self.outbound, 0.0),
            Leg::Return => (self.back, self.back_later),
        };
        let (arrive, depart) = *times.get(station)?;
        Some((arrive + later, depart + later))
    }
}

const DOOR_OPEN_TIME: f32 = 2.0;
const DOOR_CLOSE_TIME: f32 = 3.0;
/// Shortest time the doors stay open for passengers (s).
const MIN_BOARDING: f32 = 15.0;
/// Pause at the terminus between open doors and the results (s).
const TERMINUS_PAUSE: f32 = 1.0;
/// How far either end may stick out of the platform with the doors still usable (m).
const PLATFORM_TOLERANCE: f32 = 0.5;
/// Below this speed the train cannot be passing a platform (m/s).
const PASSING_SPEED: f32 = 0.5;
/// How long a message such as "wrong side" stays up (s).
const NOTICE_TIME: f32 = 4.0;
/// The same for what happens at speed because of a signal (s).
const SIGNAL_NOTICE_TIME: f32 = 8.0;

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
const RED_SIGNAL_PENALTY: f32 = 30.0;
/// Exceeding the speed limit costs points from this much over it (km/h).
const SPEEDING_MARGIN: f32 = 5.0;

pub const MAX_POINTS: u32 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leg {
    /// Away from Stavanger, locomotive leading.
    Outbound,
    /// Towards Stavanger, carriages leading.
    Return,
}

/// The part of the line that is driven, there and back. The names are those in the settings file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Section {
    /// Stavanger - Mariero.
    North,
    /// Mariero - Sandnes.
    South,
    /// Stavanger - Sandnes, which was the whole line once.
    #[default]
    Whole,
    /// Sandnes - Bryne.
    Far,
    /// Stavanger - Bryne.
    Full,
}

impl Section {
    /// In the order in which the player can choose them: the parts along the line, then the
    /// long runs.
    pub const ALL: [Section; 5] = [
        Section::North,
        Section::South,
        Section::Far,
        Section::Whole,
        Section::Full,
    ];

    /// Those that can be driven both ways on this route.
    pub fn offered(route: &Route) -> Vec<Self> {
        Self::offered_at(route, &TIMES)
    }

    fn offered_at(route: &Route, times: &Times) -> Vec<Self> {
        let both = [Leg::Outbound, Leg::Return];
        let runs =
            |s: &Self| (both.iter()).all(|l| Service::at_times(route, *s, *l, times).is_some());
        Self::ALL.into_iter().filter(runs).collect()
    }

    /// The next one of these to the right or left in the list, which goes round.
    fn next(self, offered: &[Self], right: bool) -> Self {
        let n = Self::ALL.len();
        let now = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        (1..=n)
            .map(|by| Self::ALL[(now + if right { by } else { n - by }) % n])
            .find(|s| offered.contains(s))
            .unwrap_or(self)
    }

    /// This one if it is among these, or else the usual one, or else any.
    fn or_usual(self, offered: &[Self]) -> Option<Self> {
        [self, Self::default()]
            .into_iter()
            .find(|s| offered.contains(s))
            .or(offered.first().copied())
    }

    /// Its stations, by index along the line.
    pub fn stations(self) -> std::ops::RangeInclusive<usize> {
        match self {
            Section::North => 0..=2,
            Section::South => 2..=5,
            Section::Whole => 0..=5,
            Section::Far => 5..=10,
            Section::Full => 0..=10,
        }
    }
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
    /// Index of the station along the line.
    pub station: usize,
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
    PassedRed,
    /// The timetable has been moved because of a held signal.
    Delayed,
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
#[derive(Clone, Debug, Default)]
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

#[derive(Resource, Clone, Debug)]
pub struct Service {
    pub section: Section,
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
    /// Seconds after 12:00:00, or the hour of another time of day.
    pub clock: f32,
    /// What rounding has left out of the clock (s).
    clock_rest: f32,
    pub results: Vec<StopResult>,
    pub notice: Option<(Notice, f32)>,
    /// The leg has gone back to a station, for another try from there.
    pub went_back: bool,
    /// How many passengers the doors have to stay open for.
    pub holding: usize,
    /// Time since the doors finished opening (s).
    boarded: f32,
    ride: Ride,
}

/// The stops along the route with their platforms, in order of increasing `s` (times unset).
/// A station without a platform that is long enough is left out, and the others keep their index.
pub fn stop_points(route: &Route) -> Vec<StopPoint> {
    let length = train_length();
    let mut stops = Vec::new();
    for (station, st) in route.stations.iter().enumerate() {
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
        let head_s = if station == 0 {
            start_head()
        } else {
            (platform.s0 + platform.s1 + length) / 2.0
        };
        stops.push(StopPoint {
            name: st.name.clone(),
            station,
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
    /// The service for one leg, or `None` if the route lacks a station of the section or the
    /// timetable has no times for it.
    pub fn new(route: &Route, section: Section, leg: Leg) -> Option<Self> {
        Self::at_times(route, section, leg, &TIMES)
    }

    /// The first leg of the game. Another run than the `wanted` one if that is not offered, and
    /// `None` if none is.
    pub fn first(route: &Route, wanted: Section) -> Option<Self> {
        let section = wanted.or_usual(&Section::offered(route))?;
        Self::new(route, section, Leg::Outbound)
    }

    fn at_times(route: &Route, section: Section, leg: Leg, times: &Times) -> Option<Self> {
        let mut stops = stop_points(route);
        stops.retain(|stop| section.stations().contains(&stop.station));
        if stops.len() != section.stations().count() {
            return None;
        }
        for stop in &mut stops {
            (stop.arrive, stop.depart) = times.at(leg, stop.station)?;
        }
        if leg == Leg::Return {
            stops.reverse();
        }
        Some(Self {
            section,
            leg,
            clock: stops[0].depart - LEAD_IN,
            clock_rest: 0.0,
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
            went_back: false,
            holding: 0,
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

    /// Whether time passes: not before the player starts, nor once the leg has ended.
    pub fn clock_runs(&self) -> bool {
        !matches!(
            self.phase,
            Phase::Briefing | Phase::Finished | Phase::Failed
        )
    }

    /// Moves the clock on. After half an hour it goes in steps of 0.2 ms, and losing a part of
    /// that in every frame would make it slow. What rounding leaves out is kept for the next one.
    fn tick(&mut self, dt: f32) {
        let time = dt + self.clock_rest;
        let clock = self.clock + time;
        self.clock_rest = time - (clock - self.clock);
        self.clock = clock;
    }

    /// Seconds since the clock showed `time`, finer than the steps of the clock.
    pub fn since(&self, time: f32) -> f32 {
        self.clock - time + self.clock_rest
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
        self.tick(step.dt);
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
                    && self.holding == 0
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
        let time = match notice {
            Notice::PassedRed | Notice::Delayed => SIGNAL_NOTICE_TIME,
            _ => NOTICE_TIME,
        };
        self.notice = Some((notice, time));
    }

    /// The train has passed a red signal, which costs points only if `penalty` is set.
    fn passed_red(&mut self, penalty: bool) {
        if penalty {
            self.ride.penalty += RED_SIGNAL_PENALTY;
        }
        self.ride.emergency = true;
        self.notify(Notice::PassedRed);
    }

    /// Moves the rest of the timetable by `time` (s), so that waiting at a signal costs no points.
    fn delay(&mut self, time: f32) {
        for stop in &mut self.stops[self.at..] {
            stop.arrive += time;
            stop.depart += time;
        }
        self.notify(Notice::Delayed);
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

/// Everything as it was when the train last left a station, for another try from there.
#[derive(Resource, Default)]
pub struct LastDeparture(Option<Departure>);

struct Departure {
    service: Service,
    signals: Signals,
    crowd: Option<Crowd>,
    head_s: f32,
    reverser_index: usize,
}

/// Advances the service and the signals by the step the train has just made, and lets a red
/// signal brake the train.
fn advance(
    service: &mut Service,
    signals: &mut Signals,
    controls: &mut Controls,
    input: &ServiceInput,
    route: &Route,
    train: &Train,
    step: &Step,
) {
    service.update(input, route, train, step);
    let events = signals.update(service, train, step);
    if let Some(time) = events.delay {
        service.delay(time);
    }
    if events.passed_red {
        service.passed_red(events.penalty);
        controls.trip_emergency();
    }
}

/// Something different every time, to draw a situation with.
fn clock_seed() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |t| t.as_millis() as u32)
}

/// Reads the service keys (Q/E doors, Enter continue, left/right choice of run, Backspace back to the last station, with
/// Shift to the start of the leg) and advances the
/// service by the step the train has just made.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn update_service(
    keys: Res<ButtonInput<KeyCode>>,
    route: Res<Route>,
    mut step: ResMut<Step>,
    mut service: ResMut<Service>,
    mut signals: ResMut<Signals>,
    mut train: ResMut<Train>,
    mut controls: ResMut<Controls>,
    mut rig: ResMut<CameraRig>,
    (track, timetable, mut crowd, mut last): (
        Option<Res<Track>>,
        Option<ResMut<Timetable>>,
        Option<ResMut<Crowd>>,
        ResMut<LastDeparture>,
    ),
) {
    let confirm = keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]);
    let whole_leg = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    if keys.just_pressed(KeyCode::Backspace)
        && !whole_leg
        && let Some(departure) = &last.0
    {
        // The other train follows the clock, and so is back where it was too.
        *service = departure.service.clone();
        service.went_back = true;
        *signals = departure.signals.clone();
        if let (Some(crowd), Some(before)) = (&mut crowd, &departure.crowd) {
            **crowd = before.clone();
        }
        *train = Train {
            head_s: departure.head_s,
            speed: 0.0,
        };
        *controls = Controls {
            reverser_index: departure.reverser_index,
            ..default()
        };
        *step = Step::default();
        rig.cut();
        return;
    }
    if keys.just_pressed(KeyCode::Backspace) {
        if let Some(fresh) = Service::new(&route, service.section, service.leg) {
            last.0 = None;
            train.head_s = fresh.stop().head_s;
            train.speed = 0.0;
            *service = fresh;
            *controls = Controls::default();
            *step = Step::default();
            // The same situation again, so that a leg can be practised. The other train follows
            // the clock, and so runs again as it did.
            *signals = Signals::new(signals.situations);
            signals.update(&service, &train, &step);
            if let Some(mut crowd) = crowd {
                crowd.restart();
            }
            rig.cut();
        }
        return;
    }
    let right = keys.just_pressed(KeyCode::ArrowRight);
    if service.phase == Phase::Briefing && (right || keys.just_pressed(KeyCode::ArrowLeft)) {
        let section = service.section.next(&Section::offered(&route), right);
        if let Some(chosen) = Service::new(&route, section, service.leg) {
            *service = chosen;
            *train = Train {
                head_s: service.stop().head_s,
                speed: 0.0,
            };
            *step = Step::default();
            *signals = Signals::default();
            signals.update(&service, &train, &step);
            last.0 = None;
            if let Some(mut timetable) = timetable {
                timetable.begin(section);
            }
            if let (Some(mut crowd), Some(track)) = (crowd, track) {
                crowd.begin_leg(&service, &track, clock_seed());
            }
            rig.cut();
        }
        return;
    }
    if service.phase == Phase::Finished && confirm {
        // Straight on in the other direction, from where the train stands.
        if let Some(mut next) = Service::new(&route, service.section, service.leg.other()) {
            next.phase = Phase::Boarding;
            *service = next;
            last.0 = None;
            let seed = clock_seed();
            *signals = Signals::new(Situations::draw(service.leg, seed));
            if let Some(mut timetable) = timetable {
                timetable.draw(service.section, service.leg, seed);
            }
            if let (Some(mut crowd), Some(track)) = (crowd, track) {
                crowd.begin_leg(&service, &track, seed);
            }
            signals.update(&service, &train, &Step::default());
        }
        return;
    }
    let input = ServiceInput {
        left: keys.just_pressed(KeyCode::KeyQ),
        right: keys.just_pressed(KeyCode::KeyE),
        confirm,
        emergency: controls.emergency,
    };
    let closing = service.phase == Phase::Closing;
    advance(
        &mut service,
        &mut signals,
        &mut controls,
        &input,
        &route,
        &train,
        &step,
    );
    if closing && service.phase == Phase::Running {
        last.0 = Some(Departure {
            service: service.clone(),
            signals: signals.clone(),
            crowd: crowd.as_deref().cloned(),
            head_s: train.head_s,
            reverser_index: controls.reverser_index,
        });
    }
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
pub fn clock_text(time: TimeOfDay, clock: f32) -> String {
    let t = (time.clock_zero() + clock).max(0.0) as u32;
    format!("{:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
}

#[cfg(test)]
pub mod test_util {
    use std::path::Path;

    use super::*;
    use crate::route::{ASSET_DIR, Station, load_route};

    pub const FAR_STATIONS: [&str; 5] = ["Skeiane", "Ganddal", "Øksnavadporten", "Klepp", "Bryne"];

    /// The real route as far as Sandnes, whatever comes after it.
    pub fn short_route() -> Route {
        let (_, mut route) = load_route(Path::new(ASSET_DIR)).expect("route data");
        route.stations.truncate(6);
        let end = route.stations[5].s + 300.0;
        route.platforms.retain(|p| p.s0 < end);
        route
    }

    /// With made-up stations from Sandnes to Bryne, 2 km apart.
    pub fn long_route() -> Route {
        let mut route = short_route();
        for (i, name) in FAR_STATIONS.into_iter().enumerate() {
            let s = 17_000.0 + 2000.0 * i as f32;
            let name = name.to_string();
            route.stations.push(Station { name, s });
            route.platforms.push(Platform {
                s0: s - 80.0,
                s1: s + 80.0,
                side: if i % 2 == 0 { 1.0 } else { -1.0 },
                inner: 1.7,
                outer: 5.0,
            });
        }
        route
    }

    /// Made-up times for all of them: 200 s from one station to the next, with 25 s of stop.
    pub(super) fn long_times(test: impl FnOnce(&Times)) {
        let outbound: Vec<_> = (0..11).map(|i| 200.0 * i as f32).collect();
        let back: Vec<_> = outbound.iter().map(|t| 2000.0 - t).collect();
        let stop = |t: Vec<f32>| t.iter().map(|t| (*t, t + 25.0)).collect::<Vec<_>>();
        test(&Times {
            outbound: &stop(outbound),
            back: &stop(back),
            back_later: 3000.0,
        });
    }

    /// A leg on the made-up line.
    pub fn long_service(section: Section, leg: Leg) -> Service {
        let mut service = None;
        long_times(|times| service = Service::at_times(&long_route(), section, leg, times));
        service.expect("all stations and times are there")
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::LazyLock;

    use super::test_util::{long_route, long_service, long_times, short_route};
    use super::*;
    use crate::controls::Inputs;
    use crate::oncoming::{Oncoming, departures};
    use crate::passengers::test_util::real_areas;
    use crate::physics::{Grip, Reverser, WET_GRIP, full_traction};
    use crate::route::{ASSET_DIR, load_route};
    use crate::signals::test_util::signal_at;
    use crate::signals::{
        DistantAspect, MainAspect, MainSignal, PARTS, SIGNALS, Situation, hold_delay, part_of,
        varying,
    };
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
        let mut s = Service::new(route, Section::North, leg).unwrap();
        (s.phase, s.doors, s.at) = (Phase::Running, 0.0, at);
        s.clock = s.stops[at].arrive;
        s
    }

    #[test]
    fn stops_fit_their_platforms_in_both_directions() {
        let (_, route) = real();
        let out = Service::new(&route, Section::Full, Leg::Outbound).unwrap();
        let back = Service::new(&route, Section::Full, Leg::Return).unwrap();
        let heads: Vec<f32> = out.stops.iter().map(|s| s.head_s).collect();
        let wanted = [
            130.5, 1390.25, 4166.65, 7261.1, 8959.7, 14673.2, 15368.0, 18122.7, 22541.8, 24674.1,
            29505.0,
        ];
        assert_eq!(heads.len(), wanted.len());
        for (h, want) in heads.iter().zip(wanted) {
            assert!((h - want).abs() < 0.1, "{h} vs {want}");
        }
        let mut back_heads: Vec<f32> = back.stops.iter().map(|s| s.head_s).collect();
        back_heads.reverse();
        assert_eq!(heads, back_heads);
        for service in [out, back] {
            for stop in &service.stops {
                let mut s = running(&route, service.leg, 0);
                s.stops[0] = stop.clone();
                assert_eq!(s.alignment(&standing(s.stop().head_s)), Alignment::Full);
            }
        }
    }

    #[test]
    fn stavanger_uses_the_nearer_platform_and_accepts_both_sides() {
        let (_, route) = real();
        let stops = stop_points(&route);
        assert_eq!(stops[0].platform.side, 1.0);
        assert!(stops[0].both_sides && stops[1..].iter().all(|s| !s.both_sides));
        // Right at Paradis, Gausel, Skeiane and Klepp, left at the others.
        let sides: Vec<f32> = stops[1..].iter().map(|s| s.platform.side).collect();
        assert_eq!(
            sides,
            [1.0, -1.0, -1.0, 1.0, -1.0, 1.0, -1.0, -1.0, 1.0, -1.0]
        );
    }

    #[test]
    fn no_service_without_stations() {
        assert!(Service::new(&Route::default(), Section::Whole, Leg::Outbound).is_none());
    }

    #[test]
    fn a_run_is_offered_once_its_stations_and_times_are_there() {
        use Section::{Far, Full, North, South, Whole};
        let (short, long) = (short_route(), long_route());
        assert_eq!(Section::offered(&short), [North, South, Whole]);
        long_times(|times| {
            assert_eq!(Section::offered_at(&short, times), [North, South, Whole]);
            let all = [North, South, Far, Whole, Full];
            assert_eq!(Section::offered_at(&long, times), all);
            // Times for one direction only, or not all the way.
            let few = Times {
                back: &times.back[..10],
                ..*times
            };
            assert_eq!(Section::offered_at(&long, &few), [North, South, Whole]);
            // One platform that is too short stops only the runs past it, and moves no times.
            let mut gap = long_route();
            let ganddal = gap.stations[7].s;
            let platform = gap.platforms.iter_mut().find(|p| p.s1 > ganddal).unwrap();
            platform.s1 = platform.s0 + 87.0;
            assert_eq!(Section::offered_at(&gap, times), [North, South, Whole]);
            assert_eq!(stop_points(&gap)[7].station, 8);
        });
        assert!(Section::offered(&Route::default()).is_empty());
        assert!(Service::first(&Route::default(), Whole).is_none());
    }

    #[test]
    fn all_five_runs_are_offered_in_order_on_the_real_line() {
        let (_, route) = real();
        assert_eq!(Section::offered(&route), Section::ALL);
        for section in Section::ALL {
            assert_eq!(Service::first(&route, section).unwrap().section, section);
        }
    }

    #[test]
    fn the_clock_keeps_time_at_any_frame_rate() {
        let (_, route) = real();
        for fps in [30.0_f32, 60.0, 144.0, 240.0] {
            let mut s = Service::new(&route, Section::Full, Leg::Return).unwrap();
            let (begin, dt) = (s.clock, 1.0 / fps);
            // Here one frame is so few steps of the clock that rounding shows.
            assert!(begin > 2048.0);
            let frames = (2000.0 * fps) as usize;
            (0..frames).for_each(|_| s.tick(dt));
            let passed = frames as f64 * f64::from(dt);
            let shown = f64::from(s.clock) - f64::from(begin);
            assert!((shown - passed).abs() < 0.01, "{shown} s for {passed} s");
            // The other train goes by a finer time than the steps of the clock.
            let before = s.since(begin);
            s.tick(dt);
            assert!((s.since(begin) - before - dt).abs() < 0.2 * dt, "{fps}");
        }
    }

    #[test]
    fn a_saved_run_that_is_not_offered_gives_the_usual_one() {
        let route = short_route();
        let first = |wanted| Service::first(&route, wanted).unwrap().section;
        assert_eq!(first(Section::South), Section::South);
        assert_eq!(first(Section::Far), Section::Whole);
        assert_eq!(first(Section::Full), Section::Whole);
        let only = [Section::North];
        assert_eq!(Section::Full.or_usual(&only), Some(Section::North));
    }

    #[test]
    fn choosing_goes_round_the_offered_runs_both_ways() {
        use Section::{Far, Full, North, South, Whole};
        let three = vec![North, South, Whole];
        for offered in [Section::ALL.to_vec(), three] {
            let n = offered.len();
            for (i, run) in offered.iter().enumerate() {
                assert_eq!(run.next(&offered, true), offered[(i + 1) % n]);
                assert_eq!(run.next(&offered, false), offered[(i + n - 1) % n]);
            }
        }
        assert_eq!(Far.next(&[North, South, Whole], true), Whole);
        assert_eq!(Full.next(&[Full], false), Full);
    }

    #[test]
    fn every_run_of_the_long_line_has_its_stops_both_ways() {
        let names: Vec<String> = long_route().stations.into_iter().map(|s| s.name).collect();
        for (section, first, last) in [
            (Section::North, "Stavanger", "Mariero"),
            (Section::South, "Mariero", "Sandnes sentrum"),
            (Section::Far, "Sandnes sentrum", "Bryne"),
            (Section::Whole, "Stavanger", "Sandnes sentrum"),
            (Section::Full, "Stavanger", "Bryne"),
        ] {
            let index = |name| names.iter().position(|n| n == name).unwrap();
            let mut want = names[index(first)..=index(last)].to_vec();
            for leg in [Leg::Outbound, Leg::Return] {
                let service = long_service(section, leg);
                let stops: Vec<_> = service.stops.iter().map(|s| s.name.clone()).collect();
                assert_eq!(stops, want, "{section:?} {leg:?}");
                for stop in &service.stops {
                    assert_eq!(names[stop.station], stop.name);
                }
                // Always forward in time, and from a stop before the leg's first departure.
                assert_eq!(service.clock, service.stops[0].depart - LEAD_IN);
                let on = |w: &[StopPoint]| w[0].depart < w[1].arrive;
                assert!(service.stops.windows(2).all(on));
                want.reverse();
            }
        }
        // Sandnes is on the way now.
        let sandnes = &long_service(Section::Full, Leg::Outbound).stops[5];
        assert_eq!((sandnes.arrive, sandnes.depart), (1000.0, 1025.0));
        // The way back is later as a whole.
        let bryne = &long_service(Section::Far, Leg::Return).stops[0];
        assert_eq!((bryne.arrive, bryne.depart), (3000.0, 3025.0));
    }

    #[test]
    fn ten_stops_give_up_to_a_thousand_points() {
        let route = long_route();
        for (leg, missed) in [(Leg::Outbound, None), (Leg::Return, Some(8))] {
            let mut s = long_service(Section::Full, leg);
            s.phase = Phase::Running;
            for at in 1..=10 {
                s.at = at;
                s.phase = Phase::Running;
                s.ride = Ride::default();
                s.clock = s.stop().arrive;
                let mark = s.stop().head_s;
                if missed == Some(at) {
                    let past = Train {
                        head_s: mark + 300.0 * leg.dir(),
                        speed: 20.0 * leg.dir(),
                    };
                    s.update(&NONE, &route, &past, &still(DT));
                    assert_eq!(s.notice.unwrap().0, Notice::Missed(at));
                    continue;
                }
                let halt = Step {
                    stopped: true,
                    ..still(DT)
                };
                let input = if s.platform_side() > 0.0 { RIGHT } else { LEFT };
                s.update(&input, &route, &standing(mark), &halt);
                assert_eq!(s.phase, Phase::Opening, "{at}");
            }
            assert!(s.at_terminus());
            while s.phase != Phase::Finished {
                let there = standing(s.stop().head_s);
                s.update(&NONE, &route, &there, &still(DT));
            }
            let points = if missed.is_some() { 900 } else { 1000 };
            assert_eq!(s.total(), (points, 1000));
            assert_eq!(s.results.len(), 10);
        }
    }

    #[test]
    fn the_real_timetable_has_room_for_every_run() {
        let (_, route) = real();
        for section in Section::offered(&route) {
            let out = Service::new(&route, section, Leg::Outbound).unwrap();
            let back = Service::new(&route, section, Leg::Return).unwrap();
            for leg in [&out, &back] {
                let on = |w: &[StopPoint]| w[0].depart < w[1].arrive;
                assert!(leg.stops.windows(2).all(on), "{section:?}");
                assert!(leg.stops.iter().all(|s| s.arrive <= s.depart));
            }
            // The clock must not go back, even after some held signals.
            let most = |part| {
                let here = varying(Leg::Outbound)
                    .iter()
                    .filter(|i| part_of(**i) == part);
                here.map(|i| hold_delay(*i)).fold(0.0, f32::max)
            };
            let held: f32 = parts(section).map(most).sum();
            let arrived = out.stops[out.stops.len() - 1].arrive + held + 600.0;
            assert!(
                back.clock > arrived,
                "{section:?}: {} {arrived}",
                back.clock
            );
            // The other train's departures have been chosen.
            for leg in [Leg::Outbound, Leg::Return] {
                assert_ne!(departures(section, leg), [0.0; 3], "{section:?}");
            }
        }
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
        let mut s = Service::new(&route, Section::North, Leg::Outbound).unwrap();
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
    fn the_doors_wait_for_the_passengers() {
        let (_, route) = real();
        let mut s = running(&route, Leg::Outbound, 1);
        let train = standing(s.stop().head_s);
        s.clock = s.stop().depart;
        s.update(&RIGHT, &route, &train, &still(DT));
        s.holding = 3;
        for _ in 0..(30.0 / DT) as usize {
            s.update(&RIGHT, &route, &train, &still(DT));
        }
        assert_eq!((s.phase, s.doors), (Phase::Boarding, 1.0));
        s.holding = 0;
        s.update(&NONE, &route, &train, &still(DT));
        assert_eq!(s.phase, Phase::Ready);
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
        assert_eq!(clock_text(TimeOfDay::Day, -20.0), "11:59:40");
        assert_eq!(clock_text(TimeOfDay::Night, 100.5), "22:01:40");
    }

    #[test]
    fn keys_start_restart_and_begin_the_return() {
        use bevy::ecs::system::RunSystemOnce;
        let (_, route) = real();
        let mut world = World::new();
        world.insert_resource(Service::new(&route, Section::North, Leg::Outbound).unwrap());
        world.insert_resource(route);
        world.insert_resource(standing(start_head()));
        world.insert_resource(still(DT));
        world.init_resource::<Signals>();
        world.init_resource::<LastDeparture>();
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
        // Its signals are on, those of the outbound leg dark.
        let lit = |world: &World| {
            let main = world.resource::<Signals>().main;
            main.map(|m| m != MainAspect::Dark)
        };
        let back = SIGNALS.map(|s| s.leg == Leg::Return);
        assert_eq!(lit(&world), back);

        // Restarting the return goes back to Mariero, not to Stavanger.
        press(&mut world, KeyCode::Backspace);
        assert!((world.resource::<Train>().head_s - 4166.65).abs() < 0.1);
    }

    #[test]
    fn backspace_goes_back_to_the_last_departure_and_with_shift_to_the_start() {
        use bevy::ecs::system::RunSystemOnce;
        let (track, route) = real();
        let mut world = World::new();
        // At Jåttåvågen on the way back, with a held signal ahead and doors about to close.
        let mut service = Service::new(&route, Section::Whole, Leg::Return).unwrap();
        (service.at, service.phase, service.doors) = (2, Phase::Closing, 0.0);
        service.clock = service.stop().depart + 7.0;
        for name in ["Gausel", "Jåttåvågen"] {
            service.results.push(StopResult {
                name: name.to_string(),
                missed: false,
                error_m: 1.0,
                late: 3.0,
                points: score(1.0, Some(0.3), 3.0, 0.0),
            });
        }
        let start_s = service.stops[0].head_s;
        let head_s = service.stop().head_s + 1.0;
        world.insert_resource(Crowd::new(real_areas(), &service, &track, 4));
        world.insert_resource(service);
        world.insert_resource(route);
        world.insert_resource(track);
        world.insert_resource(Signals::new(Situation::Held(signal_at(
            Leg::Return,
            5500.0,
        ))));
        world.insert_resource(standing(head_s));
        world.insert_resource(still(DT));
        world.insert_resource(Controls {
            reverser_index: 2,
            ..default()
        });
        world.init_resource::<LastDeparture>();
        world.init_resource::<CameraRig>();
        world.init_resource::<ButtonInput<KeyCode>>();
        world.run_system_once(update_service).unwrap();
        let state = |world: &World| {
            let s = world.resource::<Service>();
            let crowd = world.resource::<Crowd>();
            (
                (s.clock, s.at, s.phase, s.total(), s.stop().arrive),
                world.resource::<Signals>().clone(),
                (
                    world.resource::<Train>().head_s,
                    world.resource::<Train>().speed,
                ),
                crowd
                    .people
                    .iter()
                    .map(|p| (p.id, p.pos))
                    .collect::<Vec<_>>(),
                world.resource::<Controls>().reverser_index,
            )
        };
        let left = state(&world);
        assert_eq!((left.0.1, left.0.2), (3, Phase::Running));

        // Past the distant signal and the red one, which delays, trips the brake and costs points.
        for front in [6460.0, 6400.0, 5510.0, 5490.0] {
            world.insert_resource(Train {
                head_s: front + train_length(),
                speed: -20.0,
            });
            world.run_system_once(update_service).unwrap();
        }
        world.resource_mut::<Crowd>().people.clear();
        assert!(world.resource::<Controls>().emergency);
        assert_ne!(state(&world), left);
        let press = |world: &mut World, held: &[KeyCode]| {
            let mut keys = ButtonInput::<KeyCode>::default();
            for key in held {
                keys.press(*key);
            }
            world.insert_resource(keys);
            world.run_system_once(update_service).unwrap();
        };
        // As often as one likes, also after a crash.
        for _ in 0..2 {
            press(&mut world, &[KeyCode::Backspace]);
            assert_eq!(state(&world), left);
            assert!(world.resource::<Service>().went_back);
            assert!(!world.resource::<Controls>().emergency);
            assert_eq!(world.resource::<Service>().ride.penalty, 0.0);
            world.resource_mut::<Service>().phase = Phase::Failed;
        }
        press(&mut world, &[KeyCode::ShiftLeft, KeyCode::Backspace]);
        let service = world.resource::<Service>();
        assert_eq!((service.at, service.results.len()), (0, 0));
        assert!(!service.went_back);
        assert_eq!(world.resource::<Train>().head_s, start_s);
        // Nothing to go back to before the first departure.
        press(&mut world, &[KeyCode::Backspace]);
        assert_eq!(world.resource::<Service>().at, 0);
    }

    #[test]
    fn the_run_is_chosen_before_the_start_only() {
        use bevy::ecs::system::RunSystemOnce;
        let (track, route) = real();
        let service = Service::new(&route, Section::default(), Leg::Outbound).unwrap();
        let mut world = World::new();
        world.insert_resource(Timetable::new(&route, &track, Section::default()).unwrap());
        world.insert_resource(Crowd::new(real_areas(), &service, &track, 4));
        world.insert_resource(standing(service.stop().head_s));
        world.insert_resource(service);
        world.insert_resource(route);
        world.insert_resource(track);
        world.insert_resource(still(DT));
        world.init_resource::<Signals>();
        world.init_resource::<LastDeparture>();
        world.init_resource::<Controls>();
        world.init_resource::<CameraRig>();
        let press = |world: &mut World, key: KeyCode| {
            let mut keys = ButtonInput::<KeyCode>::default();
            keys.press(key);
            world.insert_resource(keys);
            world.run_system_once(update_service).unwrap();
            let s = world.resource::<Service>();
            let train = world.resource::<Train>();
            assert_eq!(train.head_s, s.stop().head_s);
            let waiting = world.resource::<Crowd>().people.iter();
            let here = waiting.filter(|p| p.is_out());
            let places = here.map(|p| (p.pos.x as i32, p.pos.z as i32));
            let number = places.collect::<std::collections::HashSet<_>>().len();
            assert!(number > 0, "nobody waits");
            let ends = (
                s.stops[0].name.clone(),
                s.stops[s.stops.len() - 1].name.clone(),
            );
            let departure = world.resource::<Timetable>().departure;
            assert_eq!(departure, departures(s.section, Leg::Outbound)[1]);
            (ends.0, ends.1, s.phase)
        };
        let run = |a: &str, b: &str, phase| (a.to_string(), b.to_string(), phase);
        let (sta, mar, san, bry) = ("Stavanger", "Mariero", "Sandnes sentrum", "Bryne");
        for (key, want) in [
            (KeyCode::ArrowRight, run(sta, bry, Phase::Briefing)),
            (KeyCode::ArrowRight, run(sta, mar, Phase::Briefing)),
            (KeyCode::ArrowRight, run(mar, san, Phase::Briefing)),
            (KeyCode::ArrowRight, run(san, bry, Phase::Briefing)),
            (KeyCode::ArrowRight, run(sta, san, Phase::Briefing)),
            (KeyCode::ArrowLeft, run(san, bry, Phase::Briefing)),
            (KeyCode::ArrowLeft, run(mar, san, Phase::Briefing)),
            (KeyCode::Enter, run(mar, san, Phase::Boarding)),
            // Too late to change.
            (KeyCode::ArrowRight, run(mar, san, Phase::Boarding)),
            // Until the leg is restarted.
            (KeyCode::Backspace, run(mar, san, Phase::Briefing)),
            (KeyCode::ArrowLeft, run(sta, mar, Phase::Briefing)),
        ] {
            assert_eq!(press(&mut world, key), want, "{key:?}");
        }
    }

    /// A player in the automated runs. The default one is careful.
    #[derive(Clone, Copy, Debug)]
    struct Driver {
        section: Section,
        leg: Leg,
        situations: Situations,
        dt: f32,
        /// Drives past this signal whatever it shows.
        ignores: Option<usize>,
        /// Stops this far from a red signal at first (m), and after half a minute moves up.
        first_halt: f32,
        /// Does not stop at Paradis.
        skips_paradis: bool,
        /// Leaves the first station this late (s).
        late: f32,
        /// On wet rails this driver stays below what makes the wheels slip.
        grip: Grip,
    }

    /// Where a careful driver stops in front of a red signal (m).
    const HALT: f32 = 30.0;

    impl Driver {
        /// On the northern section.
        fn new(leg: Leg, situations: impl Into<Situations>, fps: f32) -> Self {
            Self {
                section: Section::North,
                leg,
                situations: situations.into(),
                dt: 1.0 / fps,
                ignores: None,
                first_halt: HALT,
                skips_paradis: false,
                late: 0.0,
                grip: Grip::Dry,
            }
        }
    }

    /// A finished run.
    #[derive(Debug)]
    struct Run {
        service: Service,
        /// Every notice, once for each time it came up.
        notices: Vec<Notice>,
        /// Longest wait before a red signal at one spot (s) and how far it was (m).
        waits: Vec<(f32, f32)>,
        /// (clock, head, speed) after every step.
        trace: Vec<(f32, f32, f32)>,
        slipped: bool,
    }

    impl Run {
        fn count(&self, notice: Notice) -> usize {
            self.notices.iter().filter(|n| **n == notice).count()
        }
    }

    /// Drives a whole leg.
    fn drive(driver: Driver) -> Run {
        static REAL: LazyLock<(Track, Route)> = LazyLock::new(real);
        let (track, route) = &*REAL;
        let Driver {
            section, leg, dt, ..
        } = driver;
        let dir = leg.dir();
        let mut service = Service::new(route, section, leg).unwrap();
        let mut signals = Signals::new(driver.situations);
        let mut crowd = Crowd::new(real_areas(), &service, track, 4);
        let mut controls = Controls::default();
        let mut train = standing(service.stop().head_s);
        let mut notices = Vec::new();
        let mut waits: Vec<(f32, f32)> = Vec::new();
        let mut waited = 0.0;
        let mut halted = None;
        let mut trace = Vec::new();
        let mut slipped = false;
        let mut rest = 0.0;
        for _ in 0..(4000.0 / dt) as usize {
            if matches!(service.phase, Phase::Finished | Phase::Failed) {
                break;
            }
            let v = train.speed.abs();
            let skips = driver.skips_paradis && service.at == 1;
            let target = &service.stops[service.at + usize::from(skips)];
            let mut d = (target.head_s - train.head_s) * dir;
            if let Some((DistantAspect::ExpectStop, ahead)) = signals.ahead(leg, &train) {
                let at = train.leading_s(dir) + ahead * dir;
                let ignored = driver
                    .ignores
                    .is_some_and(|i| (SIGNALS[i].s - at).abs() < 1.0);
                let halt = if waited < 30.0 {
                    driver.first_halt
                } else {
                    HALT
                };
                if !ignored && ahead - halt < d {
                    d = ahead - halt;
                    if v == 0.0 && service.phase == Phase::Running {
                        waited += dt;
                        match waits.last_mut() {
                            Some(w) if halted == Some(train.head_s) => w.0 += dt,
                            _ => waits.push((dt, ahead)),
                        }
                        halted = Some(train.head_s);
                    }
                }
            }
            let d = d.max(0.05);
            let limit = 0.95 * route.limit_at(&train).unwrap() / 3.6;
            // Braking needed for the stop, and for a lower limit further on.
            let mut needed = v * v / (2.0 * d);
            if let Some((next, ahead)) = route.next_limit(&train, dir) {
                let slower = 0.95 * next / 3.6;
                needed = needed.max((v * v - slower * slower) / (2.0 * ahead.max(1.0)));
            }
            let (throttle, brake): (f32, f32) = if needed > 0.5 || v > limit {
                (0.0, needed.clamp(0.2, 1.0))
            } else if v < 0.95 * limit && needed < 0.4 {
                (1.0, 0.0)
            } else {
                (0.0, 0.0)
            };
            let (throttle, brake) = match driver.grip {
                Grip::Dry => (throttle, brake),
                Grip::Wet => {
                    let most = 0.98 * WET_GRIP;
                    (throttle.min(most / full_traction(v)), brake.min(most))
                }
            };
            // Ease off just before the halt.
            let brake = if v < 0.5 && brake > 0.0 { 0.2 } else { brake };
            controls.update(&Inputs::default(), dt, train.speed);
            let input = service.interlock(DriveInput {
                throttle,
                brake: if d <= 0.3 { 0.3 } else { brake },
                emergency: controls.emergency,
                reverser: if leg == Leg::Outbound {
                    Reverser::Forward
                } else {
                    Reverser::Reverse
                },
            });
            let step = step_train(track, &mut train, &input, driver.grip, &mut rest, dt);
            slipped |= step.slips;
            let at_mark = train.speed == 0.0 && service.distance_to_mark(&train) < 2.0;
            let right = service.platform_side() > 0.0;
            let ready = service.phase == Phase::Ready
                && (service.at > 0 || service.clock >= service.stop().depart + driver.late);
            let doors = ready || at_mark && !skips && service.phase == Phase::Running;
            let input = ServiceInput {
                left: doors && !right,
                right: doors && right,
                confirm: true,
                emergency: controls.emergency,
            };
            let notice = service.notice;
            advance(
                &mut service,
                &mut signals,
                &mut controls,
                &input,
                route,
                &train,
                &step,
            );
            crowd.step(&service, &train, track, dt, &|_| false);
            service.holding = crowd.holding();
            if matches!(service.phase, Phase::Closing | Phase::Running) {
                assert_eq!(service.holding, 0, "somebody in a closing door");
            }
            if let Some((new, left)) = service.notice
                && notice.is_none_or(|(old, before)| old != new || left > before)
            {
                notices.push(new);
            }
            trace.push((service.clock, train.head_s, train.speed));
        }
        Run {
            service,
            notices,
            waits,
            trace,
            slipped,
        }
    }

    /// The parts of the line that a section covers.
    fn parts(section: Section) -> std::ops::Range<usize> {
        match section {
            Section::North => 0..1,
            Section::South => 1..2,
            Section::Whole => 0..2,
            Section::Far => 2..3,
            Section::Full => 0..PARTS,
        }
    }

    /// Every situation of a leg. There are too many on the whole line, so that has each one
    /// alone, and those with a held signal on every part.
    fn situations(section: Section, leg: Leg) -> Vec<Situations> {
        let mut all = vec![Situations::default()];
        for part in parts(section) {
            let here = varying(leg).iter().filter(|i| part_of(**i) == part);
            let red = here.flat_map(|&i| [Situation::OpensOnApproach(i), Situation::Held(i)]);
            for situation in red.collect::<Vec<_>>() {
                let before = all.iter().filter(|s| s.0[part] == Situation::Clear);
                let more = before.map(|s| {
                    let mut with = *s;
                    with.0[part] = situation;
                    with
                });
                all.extend(more.collect::<Vec<_>>());
            }
        }
        if section == Section::Full {
            let red = |s: &Situations| s.0.iter().filter(|s| **s != Situation::Clear).count();
            all.retain(|s| red(s) < 2 || held(*s) == PARTS);
        }
        all
    }

    fn held(situations: Situations) -> usize {
        let held = |s: &&Situation| matches!(s, Situation::Held(_));
        situations.0.iter().filter(held).count()
    }

    fn check_leg(section: Section, leg: Leg, grip: Grip) {
        // The combinations do not depend on each other.
        let all = situations(section, leg);
        std::thread::scope(|threads| {
            for part in all.chunks(all.len().div_ceil(4)) {
                threads.spawn(|| part.iter().for_each(|s| check_run(section, leg, *s, grip)));
            }
        });
    }

    fn check_run(section: Section, leg: Leg, situations: Situations, grip: Grip) {
        let runs = [30.0, 144.0].map(|fps| {
            drive(Driver {
                section,
                grip,
                ..Driver::new(leg, situations, fps)
            })
        });
        for run in &runs {
            let s = &run.service;
            assert_eq!(s.phase, Phase::Finished, "{s:?}");
            assert!(!run.slipped);
            assert_eq!(s.results.len(), s.stops.len() - 1);
            for r in &s.results {
                assert!(!r.missed && r.error_m.abs() < 2.0, "{r:?}");
                assert!(
                    r.late < 10.0,
                    "timetable too tight: {leg:?} {situations:?} {r:?}"
                );
                assert!(
                    r.late > -40.0,
                    "timetable too slack: {leg:?} {situations:?} {r:?}"
                );
                assert!(r.points.total() >= 90, "{r:?}");
                assert_eq!(r.points.penalty, 0.0, "speeding: {r:?}");
            }
            assert_eq!(run.count(Notice::PassedRed), 0);
            assert_eq!(run.count(Notice::Delayed), held(situations));
            // Only a held signal is worth a halt.
            assert_eq!(run.waits.len(), held(situations), "{:?}", run.waits);
        }
        // Per stop.
        let (a, b) = (runs[0].service.total().0, runs[1].service.total().0);
        let stops = runs[0].service.results.len() as u32;
        assert!(a.abs_diff(b) <= 3 * stops, "30 fps {a}, 144 fps {b}");
    }

    #[test]
    fn complete_outbound_run() {
        check_leg(Section::Whole, Leg::Outbound, Grip::Dry);
    }

    #[test]
    fn complete_return_run() {
        check_leg(Section::Whole, Leg::Return, Grip::Dry);
    }

    #[test]
    fn complete_runs_north_of_mariero() {
        check_leg(Section::North, Leg::Outbound, Grip::Dry);
        check_leg(Section::North, Leg::Return, Grip::Dry);
    }

    #[test]
    fn complete_runs_south_of_mariero() {
        check_leg(Section::South, Leg::Outbound, Grip::Dry);
        check_leg(Section::South, Leg::Return, Grip::Dry);
    }

    #[test]
    fn complete_outbound_run_in_rain_the_whole_line() {
        check_leg(Section::Whole, Leg::Outbound, Grip::Wet);
    }

    #[test]
    fn complete_return_run_in_rain_the_whole_line() {
        check_leg(Section::Whole, Leg::Return, Grip::Wet);
    }

    #[test]
    fn complete_outbound_run_in_rain_north_of_mariero() {
        check_leg(Section::North, Leg::Outbound, Grip::Wet);
    }

    #[test]
    fn complete_return_run_in_rain_north_of_mariero() {
        check_leg(Section::North, Leg::Return, Grip::Wet);
    }

    #[test]
    fn complete_outbound_run_in_rain_south_of_mariero() {
        check_leg(Section::South, Leg::Outbound, Grip::Wet);
    }

    #[test]
    fn complete_return_run_in_rain_south_of_mariero() {
        check_leg(Section::South, Leg::Return, Grip::Wet);
    }

    #[test]
    fn complete_outbound_run_to_bryne() {
        check_leg(Section::Far, Leg::Outbound, Grip::Dry);
    }

    #[test]
    fn complete_return_run_from_bryne() {
        check_leg(Section::Far, Leg::Return, Grip::Dry);
    }

    #[test]
    fn complete_outbound_run_in_rain_to_bryne() {
        check_leg(Section::Far, Leg::Outbound, Grip::Wet);
    }

    #[test]
    fn complete_return_run_in_rain_from_bryne() {
        check_leg(Section::Far, Leg::Return, Grip::Wet);
    }

    #[test]
    fn complete_outbound_run_all_the_way_to_bryne() {
        check_leg(Section::Full, Leg::Outbound, Grip::Dry);
    }

    #[test]
    fn complete_return_run_all_the_way_from_bryne() {
        check_leg(Section::Full, Leg::Return, Grip::Dry);
    }

    #[test]
    fn complete_outbound_run_in_rain_all_the_way_to_bryne() {
        check_leg(Section::Full, Leg::Outbound, Grip::Wet);
    }

    #[test]
    fn complete_return_run_in_rain_all_the_way_from_bryne() {
        check_leg(Section::Full, Leg::Return, Grip::Wet);
    }

    #[test]
    fn distant_signals_stand_far_enough_ahead_for_the_speed_there() {
        for leg in [Leg::Outbound, Leg::Return] {
            let run = drive(Driver {
                section: Section::Full,
                ..Driver::new(leg, Situation::Clear, 30.0)
            });
            // The end signal at Mariero has 695 m, as a hill hides it from further away. All
            // trains have to stop at Mariero before it.
            let mariero = |s: &MainSignal| s.leg == Leg::Outbound && s.s == 4215.0;
            for signal in (SIGNALS.iter()).filter(|s| s.leg == leg && !mariero(s)) {
                let Some(distant) = signal.distant else {
                    continue;
                };
                let passes = |&&(_, head_s, _): &&(f32, f32, f32)| {
                    let front = standing(head_s).leading_s(leg.dir());
                    (front - distant) * leg.dir() >= 0.0
                };
                let speed = run.trace.iter().find(passes).unwrap().2.abs();
                // This driver stays 5 % below the limit, others may not.
                let way = (speed / 0.95).powi(2) / (2.0 * 0.5);
                let room = (signal.s - distant).abs();
                println!(
                    "{:.0}: {:.0} km/h, {way:.0} of {room:.0} m",
                    signal.s,
                    speed * 3.6
                );
                assert!(way < room, "{signal:?}: {way} m from {speed} m/s");
            }
        }
    }

    /// Runs `driver` at both frame rates and checks that the leg could be finished.
    fn finish(driver: Driver) -> [Run; 2] {
        [30.0, 144.0].map(|fps| {
            let run = drive(Driver {
                dt: 1.0 / fps,
                ..driver
            });
            assert_eq!(run.service.phase, Phase::Finished, "{driver:?}");
            assert_eq!(run.service.results.len(), 2, "{driver:?}");
            run
        })
    }

    #[test]
    fn ignoring_a_held_signal_costs_30_points_once() {
        for (leg, signal, stop) in [
            (Leg::Outbound, 2700.0, 1),
            (Leg::Return, 2650.0, 0),
            (Leg::Return, 620.0, 1),
        ] {
            let signal = signal_at(leg, signal);
            let mut driver = Driver::new(leg, Situation::Held(signal), 30.0);
            driver.ignores = Some(signal);
            for run in finish(driver) {
                assert_eq!(run.count(Notice::PassedRed), 1, "{:?}", run.notices);
                for (i, r) in run.service.results.iter().enumerate() {
                    let here = i == stop;
                    let penalty = if here { RED_SIGNAL_PENALTY } else { 0.0 };
                    assert_eq!(r.points.penalty, penalty, "{r:?}");
                    assert_eq!(r.points.smoothness == 0.0, here, "{r:?}");
                }
            }
        }
    }

    #[test]
    fn a_held_signal_waits_for_a_train_that_stops_short_to_move_up() {
        for leg in [Leg::Outbound, Leg::Return] {
            for &signal in varying(leg).iter().filter(|i| part_of(**i) == 0) {
                let mut driver = Driver::new(leg, Situation::Held(signal), 30.0);
                driver.first_halt = 250.0;
                for run in finish(driver) {
                    assert_eq!(run.count(Notice::PassedRed), 0);
                    let [(far_time, far), (near_time, near)] = run.waits[..] else {
                        panic!("{:?}", run.waits)
                    };
                    assert!((far - 250.0).abs() < 3.0 && far_time > 29.0);
                    assert!((near - HALT).abs() < 3.0 && (near_time - 10.0).abs() < 0.5);
                }
            }
        }
    }

    #[test]
    fn a_late_departure_meets_no_red_departure_signals() {
        for leg in [Leg::Outbound, Leg::Return] {
            for situation in situations(Section::North, leg) {
                let mut driver = Driver::new(leg, situation, 30.0);
                driver.late = 200.0;
                for run in finish(driver) {
                    assert_eq!(run.count(Notice::PassedRed), 0);
                    assert_eq!(run.waits.len(), held(situation), "{:?}", run.waits);
                }
            }
        }
    }

    #[test]
    fn a_missed_paradis_never_leaves_the_train_at_a_red_signal() {
        for (leg, signal) in [(Leg::Outbound, 1460.0), (Leg::Return, 1215.0)] {
            let signal = signal_at(leg, signal);
            for situation in situations(Section::North, leg) {
                let mut driver = Driver::new(leg, situation, 30.0);
                driver.skips_paradis = true;
                // On time it has to wait for the departure time, late it need not.
                for (late, ignores, reds) in
                    [(0.0, None, 0), (200.0, None, 0), (0.0, Some(signal), 1)]
                {
                    let driver = Driver {
                        late,
                        ignores,
                        ..driver
                    };
                    for run in finish(driver) {
                        assert_eq!(run.count(Notice::PassedRed), reds, "{driver:?}");
                        assert_eq!(run.count(Notice::Missed(1)), 1);
                        let r = &run.service.results;
                        assert!(r[0].missed && !r[1].missed && r[1].points.penalty == 0.0);
                    }
                }
            }
        }
    }

    #[test]
    fn a_train_past_the_end_signal_can_back_up_to_the_platform() {
        let (track, route) = real();
        for dt in [1.0 / 30.0, 1.0 / 144.0] {
            let mut service = running(&route, Leg::Outbound, 2);
            let mut signals = Signals::default();
            let mut controls = Controls::default();
            let mut train = Train {
                head_s: 4180.0,
                speed: 12.0,
            };
            let mut furthest: f32 = 0.0;
            let mut rest = 0.0;
            for _ in 0..(120.0 / dt) as usize {
                let mark = service.distance_to_mark(&train);
                let stood = train.speed == 0.0;
                if stood && mark < -10.0 {
                    controls.reverser_index = 2;
                }
                let backing = controls.reverser() == Reverser::Reverse;
                let keys = Inputs {
                    throttle_up: backing && mark < -15.0 && train.speed > -3.0,
                    throttle_down: mark > -15.0 || train.speed < -3.0,
                    brake: backing && mark > -10.0,
                    ..default()
                };
                controls.update(&keys, dt, train.speed);
                let drive = service.interlock(controls.drive_input());
                let step = step_train(&track, &mut train, &drive, Grip::Dry, &mut rest, dt);
                furthest = furthest.max(train.head_s);
                let doors = stood && backing && mark > -10.0;
                let input = ServiceInput {
                    left: doors,
                    emergency: controls.emergency,
                    ..NONE
                };
                advance(
                    &mut service,
                    &mut signals,
                    &mut controls,
                    &input,
                    &route,
                    &train,
                    &step,
                );
            }
            assert!(furthest > 4220.0, "{furthest}");
            assert_eq!(service.phase, Phase::Finished, "{train:?} {controls:?}");
            let points = service.results[0].points;
            assert_eq!((points.penalty, points.smoothness), (30.0, 0.0));
        }
    }

    #[test]
    fn a_red_signal_trips_the_brake_and_a_restart_resets_everything() {
        use bevy::ecs::system::RunSystemOnce;
        let (_, route) = real();
        let mut world = World::new();
        world.insert_resource(running(&route, Leg::Outbound, 2));
        world.insert_resource(route);
        let held = Situation::Held(signal_at(Leg::Outbound, 2700.0));
        world.insert_resource(Signals::new(held));
        world.init_resource::<LastDeparture>();
        world.insert_resource(standing(1890.0));
        world.insert_resource(still(DT));
        world.init_resource::<Controls>();
        world.init_resource::<CameraRig>();
        world.init_resource::<ButtonInput<KeyCode>>();
        let at = |world: &mut World, head_s: f32| {
            world.insert_resource(Train {
                head_s,
                speed: 20.0,
            });
            world.run_system_once(update_service).unwrap();
        };
        at(&mut world, 1890.0);
        at(&mut world, 1901.0);
        assert_eq!(world.resource::<Service>().stop().arrive, 365.0);
        at(&mut world, 2699.0);
        assert!(!world.resource::<Controls>().emergency);
        at(&mut world, 2701.0);
        assert!(world.resource::<Controls>().emergency);
        assert_eq!(world.resource::<Service>().ride.penalty, RED_SIGNAL_PENALTY);

        let mut keys = ButtonInput::<KeyCode>::default();
        keys.press(KeyCode::Backspace);
        world.insert_resource(keys);
        world.run_system_once(update_service).unwrap();
        let fresh = {
            let mut signals = Signals::new(held);
            let service = world.resource::<Service>();
            assert_eq!(service.stops[2].arrive, 315.0);
            signals.update(service, world.resource::<Train>(), &Step::default());
            signals
        };
        assert_eq!(*world.resource::<Signals>(), fresh);
        assert!(!world.resource::<Controls>().emergency);
    }

    /// Where and how the trains pass: the front ends on our line (m), the clock (s) and the
    /// speeds of ours and the other (km/h).
    #[derive(Clone, Copy, Debug)]
    struct Meeting {
        s: f32,
        clock: f32,
        speeds: [f32; 2],
    }

    /// The other train beside our track: its ends as distances along ours.
    fn beside(track: &Track, route: &Route, other: &Oncoming) -> (f32, f32) {
        let second = route.second_track.as_ref().unwrap();
        let on_ours = |s: f32| track.nearest(second.position(s)).0;
        (on_ours(other.front_s), on_ours(other.tail_s()))
    }

    /// Every time in a run that the leading ends of the two trains come past each other.
    fn meetings(track: &Track, route: &Route, times: &Timetable, run: &Run) -> Vec<Meeting> {
        let leg = run.service.leg;
        let mut service = Service::new(route, run.service.section, leg).unwrap();
        service.phase = Phase::Running;
        let mut found = Vec::new();
        let mut apart = None;
        for &(clock, head_s, speed) in run.trace.iter().step_by(6) {
            service.clock = clock;
            let other = times.at(&service);
            let (front, tail) = beside(track, route, &other);
            let (ours, theirs) = match leg {
                Leg::Outbound => (head_s, front),
                Leg::Return => (head_s - train_length(), tail),
            };
            let now = (theirs - ours) * leg.dir() > 0.0;
            if apart.replace(now).is_some_and(|before| before != now) {
                found.push(Meeting {
                    s: ours,
                    clock,
                    speeds: [speed, other.speed].map(|v| v.abs() * 3.6),
                });
            }
        }
        found
    }

    /// Checks every leg of a section, in every situation and with every departure.
    fn check_meetings(section: Section) {
        let (track, route) = real();
        let times = Timetable::new(&route, &track, section).unwrap();
        for leg in [Leg::Outbound, Leg::Return] {
            let all = situations(section, leg);
            std::thread::scope(|threads| {
                for part in all.chunks(all.len().div_ceil(4)) {
                    let (track, route, mut times) = (&track, &route, times.clone());
                    threads.spawn(move || {
                        for &situations in part {
                            let run = drive(Driver {
                                section,
                                ..Driver::new(leg, situations, 30.0)
                            });
                            for departure in departures(section, leg) {
                                times.departure = departure;
                                let met = meetings(track, route, &times, &run);
                                check_meeting(&run, situations, departure, &met);
                            }
                        }
                    });
                }
            });
        }
    }

    fn check_meeting(run: &Run, situations: Situations, departure: f32, met: &[Meeting]) {
        let what = format!("{:?} {situations:?} {departure}: {met:?}", run.service.leg);
        let [met] = met else { panic!("{what}") };
        // On the way, not at either terminus.
        assert!(met.clock > run.trace[0].0 + 60.0, "{what}");
        let stops = &run.service.stops;
        let (a, b) = (stops[0].head_s, stops[stops.len() - 1].head_s);
        assert!(
            (a.min(b) + 260.0..a.max(b) - 150.0).contains(&met.s),
            "{what}"
        );
        let first = departure == departures(run.service.section, Leg::Outbound)[1];
        if first && run.service.leg == Leg::Outbound && situations == Situations::default() {
            assert!(met.speeds[0] + met.speeds[1] > 150.0, "{what}");
        }
    }

    #[test]
    fn the_trains_meet_once_north_of_mariero() {
        check_meetings(Section::North);
    }

    #[test]
    fn the_trains_meet_once_south_of_mariero() {
        check_meetings(Section::South);
    }

    #[test]
    fn the_trains_meet_once_on_the_whole_line() {
        check_meetings(Section::Whole);
    }

    #[test]
    fn the_trains_meet_once_on_the_way_to_bryne() {
        check_meetings(Section::Full);
    }

    #[test]
    fn the_other_train_stands_at_skeiane_while_ours_passes() {
        let (track, route) = real();
        let section = Section::Far;
        let mut times = Timetable::new(&route, &track, section).unwrap();
        for leg in [Leg::Outbound, Leg::Return] {
            for (situation, grip) in situations(section, leg)
                .into_iter()
                .flat_map(|s| [(s, Grip::Dry), (s, Grip::Wet)])
            {
                let run = drive(Driver {
                    section,
                    grip,
                    ..Driver::new(leg, situation, 30.0)
                });
                let mut service = Service::new(&route, section, leg).unwrap();
                service.phase = Phase::Running;
                for departure in departures(section, leg) {
                    times.departure = departure;
                    let mut stood = 0;
                    for &(clock, head_s, _) in run.trace.iter().step_by(6) {
                        service.clock = clock;
                        let other = times.at(&service);
                        let (front, tail) = beside(&track, &route, &other);
                        if head_s > front && head_s - train_length() < tail {
                            assert_eq!(other.speed, 0.0, "{leg:?} {situation:?} {departure}");
                            assert!((front - 15_248.0).abs() < 10.0, "{front}");
                            stood += 1;
                        }
                    }
                    assert!(stood > 100, "{leg:?} {situation:?} {departure}: {stood}");
                }
            }
        }
    }

    #[test]
    fn the_other_train_never_jumps_in_view() {
        let (track, route) = real();
        let mut times = Timetable::new(&route, &track, Section::North).unwrap();
        let mut closest = f32::INFINITY;
        let legs = [Leg::Outbound, Leg::Return];
        for (section, leg) in Section::ALL.into_iter().flat_map(|s| legs.map(|l| (s, l))) {
            let next = Service::new(&route, section, leg.other()).unwrap();
            for situation in situations(section, leg) {
                let run = drive(Driver {
                    section,
                    ..Driver::new(leg, situation, 30.0)
                });
                let stands = standing(run.trace[run.trace.len() - 1].1);
                let mut away = |other: Oncoming| {
                    let (front, tail) = beside(&track, &route, &other);
                    let gap = (front - stands.head_s).max(stands.leading_s(-1.0) - tail);
                    closest = closest.min(gap);
                };
                let mut places = Vec::new();
                for (service, leg) in [(&run.service, leg), (&next, leg.other())] {
                    for departure in departures(section, leg) {
                        times.departure = departure;
                        places.push(times.at(service));
                    }
                }
                // It may be near if it just goes on standing there.
                let stays = |p: &Oncoming| (p.front_s - places[0].front_s).abs() < 0.01;
                if !places.iter().all(stays) {
                    places.into_iter().for_each(&mut away);
                }
            }
        }
        println!("closest when the leg changes: {closest} m");
        assert!(closest > 700.0, "{closest}");
    }

    #[test]
    fn a_restart_repeats_the_other_train_and_a_new_leg_draws_one() {
        use bevy::ecs::system::RunSystemOnce;
        let (track, route) = real();
        let mut world = World::new();
        world.insert_resource(Timetable::new(&route, &track, Section::North).unwrap());
        world.insert_resource(running(&route, Leg::Outbound, 2));
        world.insert_resource(route);
        world.insert_resource(standing(2000.0));
        world.insert_resource(still(DT));
        world.init_resource::<Signals>();
        world.init_resource::<LastDeparture>();
        world.init_resource::<Controls>();
        world.init_resource::<CameraRig>();
        let press = |world: &mut World, key: KeyCode| {
            let mut keys = ButtonInput::<KeyCode>::default();
            keys.press(key);
            world.insert_resource(keys);
            world.run_system_once(update_service).unwrap();
            world.resource::<Timetable>().departure
        };
        assert_eq!(press(&mut world, KeyCode::Backspace), -565.0);
        // New legs, some milliseconds apart.
        let mut seen = Vec::new();
        for _ in 0..200 {
            world.resource_mut::<Service>().phase = Phase::Finished;
            let drawn = press(&mut world, KeyCode::Enter);
            let leg = world.resource::<Service>().leg;
            assert!(departures(Section::North, leg).contains(&drawn));
            assert_eq!(press(&mut world, KeyCode::Backspace), drawn);
            if !seen.contains(&(leg, drawn)) {
                seen.push((leg, drawn));
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(seen.len(), 6, "{seen:?}");
    }
}
