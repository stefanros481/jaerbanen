//! Signals along the line: where they stand and what they show.
//! `Signals::update` is pure (no Bevy systems or wall clock) so whole runs are unit tested.
//! See `docs/plan-signals.md` for the reasoning behind the positions.

use bevy::prelude::*;

use crate::mesh_data::hash01;
use crate::service::{Leg, Service};
use crate::train::{Step, Train};

/// What a main signal shows. The names follow the signal numbers of the Norwegian rules.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MainAspect {
    /// Not in use: the signal belongs to the other leg.
    #[default]
    Dark,
    /// 20A/20B: one red light, steady at a station exit and flashing elsewhere.
    Stop,
    /// 21: one steady green light.
    Reduced,
    /// 22: two steady green lights, one above the other.
    Go,
}

/// What a distant signal shows, ahead of its main signal. All its lights flash.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DistantAspect {
    /// Not in use, or on the mast of a main signal that shows stop.
    #[default]
    Dark,
    /// 23: yellow.
    ExpectStop,
    /// 24: yellow and green, one above the other.
    ExpectReduced,
    /// 25: green.
    ExpectGo,
}

/// A main signal. It applies to trains on `leg` whose front passes `s`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MainSignal {
    pub s: f32,
    pub leg: Leg,
    /// A station exit signal shows steady red instead of flashing.
    pub exit: bool,
    /// Where its distant signal stands, if it has one.
    pub distant: Option<f32>,
}

const fn main_signal(s: f32, leg: Leg, exit: bool, distant: Option<f32>) -> MainSignal {
    MainSignal {
        s,
        leg,
        exit,
        distant,
    }
}

/// Every main signal, in the order a train meets them on each leg.
///
/// The ones from Sandnes to Bryne are made up like the rest. A distant signal stands far enough
/// ahead to stop from the speed there: 772 m from 100 km/h, 1304 m from 130.
pub const SIGNALS: [MainSignal; 34] = [
    main_signal(255.0, Leg::Outbound, true, None),
    main_signal(1460.0, Leg::Outbound, false, Some(690.0)),
    main_signal(2700.0, Leg::Outbound, false, Some(1900.0)),
    main_signal(4215.0, Leg::Outbound, false, Some(3520.0)),
    main_signal(5700.0, Leg::Outbound, false, Some(4900.0)),
    main_signal(7320.0, Leg::Outbound, false, Some(6400.0)),
    main_signal(9280.0, Leg::Outbound, false, Some(8200.0)),
    main_signal(11350.0, Leg::Outbound, false, Some(10500.0)),
    main_signal(14810.0, Leg::Outbound, false, Some(13900.0)),
    // Skeiane, whose distant signal shares the mast at Sandnes.
    main_signal(15430.0, Leg::Outbound, false, Some(14810.0)),
    main_signal(16900.0, Leg::Outbound, false, Some(15700.0)),
    // Ganddal, with its distant signal on the mast of the block signal.
    main_signal(18192.0, Leg::Outbound, false, Some(16900.0)),
    main_signal(20220.0, Leg::Outbound, false, Some(19000.0)),
    main_signal(22620.0, Leg::Outbound, false, Some(21250.0)),
    main_signal(24790.0, Leg::Outbound, false, Some(23350.0)),
    main_signal(27000.0, Leg::Outbound, false, Some(25700.0)),
    main_signal(29620.0, Leg::Outbound, false, Some(28300.0)),
    main_signal(29290.0, Leg::Return, false, None),
    main_signal(27400.0, Leg::Return, false, Some(28600.0)),
    main_signal(24465.0, Leg::Return, false, Some(25820.0)),
    main_signal(22330.0, Leg::Return, false, Some(23700.0)),
    main_signal(20900.0, Leg::Return, false, Some(22150.0)),
    main_signal(17955.0, Leg::Return, false, Some(19290.0)),
    main_signal(16420.0, Leg::Return, false, Some(17600.0)),
    // Skeiane, with its distant signal on the mast of the block signal.
    main_signal(15180.0, Leg::Return, false, Some(16420.0)),
    // Sandnes, whose distant signal shares the mast at Skeiane.
    main_signal(14455.0, Leg::Return, false, Some(15180.0)),
    main_signal(10790.0, Leg::Return, false, Some(11800.0)),
    main_signal(8730.0, Leg::Return, false, Some(9600.0)),
    main_signal(7035.0, Leg::Return, false, Some(7850.0)),
    main_signal(5500.0, Leg::Return, false, Some(6440.0)),
    main_signal(4005.0, Leg::Return, false, Some(4820.0)),
    main_signal(2650.0, Leg::Return, false, Some(3500.0)),
    main_signal(1215.0, Leg::Return, false, Some(2015.0)),
    // The distant signal shares the mast of the main signal at 1215 m.
    main_signal(620.0, Leg::Return, false, Some(1215.0)),
];

/// When a main signal lets the train pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    /// Shortly before the departure from this station, by index along the line. Never if the
    /// run ends there.
    Departure(usize),
    /// Always, unless a [`Situation`] says otherwise.
    Block,
}

/// How each signal in [`SIGNALS`] is worked, and what it shows when the train may pass.
const WORKING: [(Control, MainAspect); SIGNALS.len()] = [
    (Control::Departure(0), MainAspect::Reduced),
    (Control::Departure(1), MainAspect::Go),
    (Control::Block, MainAspect::Go),
    (Control::Departure(2), MainAspect::Go),
    (Control::Block, MainAspect::Go),
    (Control::Departure(3), MainAspect::Go),
    (Control::Departure(4), MainAspect::Go),
    (Control::Block, MainAspect::Go),
    (Control::Departure(5), MainAspect::Go),
    (Control::Departure(6), MainAspect::Go),
    (Control::Block, MainAspect::Go),
    (Control::Departure(7), MainAspect::Go),
    (Control::Block, MainAspect::Go),
    (Control::Departure(8), MainAspect::Go),
    (Control::Departure(9), MainAspect::Go),
    (Control::Block, MainAspect::Go),
    (Control::Departure(10), MainAspect::Go),
    (Control::Departure(10), MainAspect::Go),
    (Control::Block, MainAspect::Go),
    (Control::Departure(9), MainAspect::Go),
    (Control::Departure(8), MainAspect::Go),
    (Control::Block, MainAspect::Go),
    (Control::Departure(7), MainAspect::Go),
    (Control::Block, MainAspect::Go),
    (Control::Departure(6), MainAspect::Go),
    (Control::Departure(5), MainAspect::Go),
    (Control::Block, MainAspect::Go),
    (Control::Departure(4), MainAspect::Go),
    (Control::Departure(3), MainAspect::Go),
    (Control::Block, MainAspect::Go),
    (Control::Departure(2), MainAspect::Go),
    (Control::Block, MainAspect::Go),
    (Control::Departure(1), MainAspect::Go),
    (Control::Block, MainAspect::Reduced),
];

/// A departure signal clears this long before the scheduled departure (s). The doors can be
/// closed 3 s before it at the earliest, so nobody waits for the signal, however late.
const CLEAR_BEFORE_DEPARTURE: f32 = 10.0;
/// A signal that opens on approach does so within this distance (m) and speed (m/s).
const APPROACH_DISTANCE: f32 = 300.0;
const APPROACH_SPEED: f32 = 60.0 / 3.6;
/// A held signal clears once the train has stood for this long (s) this close to it (m).
/// The train has to stand as long after passing a red signal.
const HOLD_TIME: f32 = 10.0;
const HOLD_DISTANCE: f32 = 200.0;

/// Which signal is against the train on one part of the line, by index in [`SIGNALS`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Situation {
    #[default]
    Clear,
    /// Red until the train approaches slowly.
    OpensOnApproach(usize),
    /// Red until the train has stood in front of it for a while.
    Held(usize),
}

/// The signals that are red on some runs.
pub fn varying(leg: Leg) -> &'static [usize] {
    match leg {
        Leg::Outbound => &[2, 4, 7, 10, 12, 15],
        Leg::Return => &[18, 21, 23, 26, 29, 31, 33],
    }
}

/// Where one part of the line ends and the next begins (m): Mariero and Sandnes.
const PART_ENDS: [f32; 2] = [4100.0, 14_600.0];
/// The number of parts: north of Mariero, from there to Sandnes, and south of Sandnes.
pub const PARTS: usize = PART_ENDS.len() + 1;

/// The part of the line that a signal is on.
pub fn part_of(signal: usize) -> usize {
    PART_ENDS.partition_point(|end| *end < SIGNALS[signal].s)
}

/// How much longer a leg takes for a held signal (s). Beyond Sandnes the train has to stop from
/// a higher speed, and to get back to it.
pub fn hold_delay(signal: usize) -> f32 {
    if part_of(signal) < 2 { 50.0 } else { 65.0 }
}

/// The situations of a leg: at most one signal is against the train on each part of the line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Situations(pub [Situation; PARTS]);

impl From<Situation> for Situations {
    /// Only this one, and all clear on the other parts.
    fn from(situation: Situation) -> Self {
        let mut all = Self::default();
        if let Situation::OpensOnApproach(i) | Situation::Held(i) = situation {
            all.0[part_of(i)] = situation;
        }
        all
    }
}

impl Situations {
    /// The situations for a seed.
    pub fn draw(leg: Leg, seed: u32) -> Self {
        Self(std::array::from_fn(|part| Situation::draw(leg, part, seed)))
    }

    fn is_held(&self, signal: usize) -> bool {
        self.0.contains(&Situation::Held(signal))
    }

    fn opens_on_approach(&self, signal: usize) -> bool {
        self.0.contains(&Situation::OpensOnApproach(signal))
    }
}

impl Situation {
    /// The situation on a part of the line for a seed; each kind comes up about equally often.
    fn draw(leg: Leg, part: usize, seed: u32) -> Self {
        // Salt 2 is taken by the other train.
        let salted = |salt: u32| hash01(seed, salt + 3 * part as u32, 7);
        let pick = |n: usize, salt: u32| (salted(salt) * n as f32) as usize % n;
        let here = |i: &usize| part_of(*i) == part;
        let signals: Vec<usize> = varying(leg).iter().copied().filter(here).collect();
        let signal = signals[pick(signals.len(), 1)];
        match pick(3, 0) {
            0 => Situation::Clear,
            1 => Situation::OpensOnApproach(signal),
            _ => Situation::Held(signal),
        }
    }
}

/// What the train did to the signals, for the service and the brakes to act on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SignalEvents {
    /// Passed a red signal.
    pub passed_red: bool,
    /// ... and it is the first time on this leg that it was this one.
    pub penalty: bool,
    /// Passed the distant signal of a held signal: the leg will take this much longer (s).
    pub delay: Option<f32>,
}

/// What every signal shows now, by index in [`SIGNALS`].
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct Signals {
    pub main: [MainAspect; SIGNALS.len()],
    /// The distant signal of each main signal; dark where there is none.
    pub distant: [DistantAspect; SIGNALS.len()],
    /// The same for the whole leg, and again after a restart.
    pub situations: Situations,
    /// Signals the train itself has got to clear, by its approach or by standing.
    opened: [bool; SIGNALS.len()],
    /// Red signals the train has passed.
    overrun: [bool; SIGNALS.len()],
    /// Signals whose delay has been announced.
    delayed: [bool; SIGNALS.len()],
    /// How long the train has stood still (s).
    stood: f32,
    /// Where the front was at the last update; `None` at the start of a leg.
    front: Option<f32>,
}

impl Default for Signals {
    fn default() -> Self {
        Self::new(Situations::default())
    }
}

/// What a distant signal shows for its main signal.
fn expectation(main: MainAspect) -> DistantAspect {
    match main {
        MainAspect::Dark => DistantAspect::Dark,
        MainAspect::Stop => DistantAspect::ExpectStop,
        MainAspect::Reduced => DistantAspect::ExpectReduced,
        MainAspect::Go => DistantAspect::ExpectGo,
    }
}

impl Signals {
    /// Signals at the start of a leg. `update` sets what they show.
    pub fn new(situations: impl Into<Situations>) -> Self {
        Self {
            main: [MainAspect::Dark; SIGNALS.len()],
            distant: [DistantAspect::Dark; SIGNALS.len()],
            situations: situations.into(),
            opened: [false; SIGNALS.len()],
            overrun: [false; SIGNALS.len()],
            delayed: [false; SIGNALS.len()],
            stood: 0.0,
            front: None,
        }
    }

    /// Sets what the signals show after a step that has already moved the train and the
    /// service. Everything applies in the direction of the leg only.
    pub fn update(&mut self, service: &Service, train: &Train, step: &Step) -> SignalEvents {
        let (leg, dir) = (service.leg, service.leg.dir());
        let front = train.leading_s(dir);
        let before = self.front.replace(front).unwrap_or(front);
        let past = |s: f32| (front - s) * dir > 0.0;
        let crossed = |s: f32| past(s) && (before - s) * dir <= 0.0;
        let mut events = SignalEvents::default();

        self.stood = if train.speed == 0.0 {
            self.stood + step.dt
        } else {
            0.0
        };
        for (i, signal) in SIGNALS.iter().enumerate() {
            if signal.leg != leg {
                self.main[i] = MainAspect::Dark;
                continue;
            }
            // What it showed when the driver last saw it.
            if crossed(signal.s) && self.main[i] == MainAspect::Stop {
                events.passed_red = true;
                events.penalty |= !self.overrun[i];
                self.overrun[i] = true;
            }
            if self.situations.is_held(i) && !self.delayed[i] && signal.distant.is_some_and(crossed)
            {
                self.delayed[i] = true;
                events.delay = Some(hold_delay(i));
            }

            let distance = (signal.s - front) * dir;
            let stood = self.stood >= HOLD_TIME;
            self.opened[i] |= stood && self.overrun[i]
                || self.situations.opens_on_approach(i)
                    && (0.0..=APPROACH_DISTANCE).contains(&distance)
                    && train.speed.abs() <= APPROACH_SPEED
                || self.situations.is_held(i) && (0.0..=HOLD_DISTANCE).contains(&distance) && stood;
            let (control, open) = WORKING[i];
            let clear = match control {
                Control::Departure(station) => {
                    let stop = service.stops.iter().position(|s| s.station == station);
                    stop.is_some_and(|stop| {
                        let depart = service.stops[stop].depart;
                        stop + 1 < service.stops.len()
                            && (self.opened[i]
                                || service.at > stop
                                || service.clock >= depart - CLEAR_BEFORE_DEPARTURE)
                    })
                }
                Control::Block => {
                    self.opened[i]
                        || !(self.situations.is_held(i) || self.situations.opens_on_approach(i))
                }
            };
            // Red again behind the front of the train, until it has backed past the signal.
            self.main[i] = if clear && !past(signal.s) {
                open
            } else {
                MainAspect::Stop
            };
        }
        self.distant = std::array::from_fn(|i| {
            let on_red_mast = SIGNALS.iter().zip(&self.main).any(|(mast, main)| {
                SIGNALS[i].distant == Some(mast.s)
                    && mast.leg == SIGNALS[i].leg
                    && *main == MainAspect::Stop
            });
            if SIGNALS[i].distant.is_none() || on_red_mast {
                DistantAspect::Dark
            } else {
                expectation(self.main[i])
            }
        });
        events
    }

    /// What the driver should expect at the next main signal, and the distance to it (m).
    /// `None` until the train has passed its distant signal.
    pub fn ahead(&self, leg: Leg, train: &Train) -> Option<(DistantAspect, f32)> {
        let dir = leg.dir();
        let front = train.leading_s(dir);
        SIGNALS
            .iter()
            .zip(&self.main)
            .filter(|(signal, _)| signal.leg == leg)
            .filter(|(signal, _)| signal.distant.is_some_and(|d| (front - d) * dir > 0.0))
            .map(|(signal, main)| (expectation(*main), (signal.s - front) * dir))
            .find(|(_, distance)| *distance >= 0.0)
    }
}

#[cfg(test)]
pub mod test_util {
    use super::*;

    /// Index of the main signal of a leg that stands at `s`.
    pub fn signal_at(leg: Leg, s: f32) -> usize {
        let here = |signal: &MainSignal| signal.leg == leg && signal.s == s;
        SIGNALS.iter().position(here).expect("a signal there")
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::test_util::signal_at;
    use super::*;
    use crate::route::{ASSET_DIR, load_route};
    use crate::service::Phase;
    use crate::service::Section;
    use crate::train::train_length;

    const LEGS: [Leg; 2] = [Leg::Outbound, Leg::Return];

    fn service(leg: Leg) -> Service {
        let (_, route) = load_route(Path::new(ASSET_DIR)).expect("route data");
        Service::new(&route, Section::North, leg).unwrap()
    }

    /// A run with the train wherever the test wants it.
    struct Scene {
        service: Service,
        signals: Signals,
    }

    impl Scene {
        /// Under way to stop `at`, long after every departure.
        fn new(leg: Leg, at: usize, situations: impl Into<Situations>) -> Self {
            let mut service = service(leg);
            (service.phase, service.at) = (Phase::Running, at);
            service.clock = 2000.0;
            Self {
                service,
                signals: Signals::new(situations),
            }
        }

        /// Puts the front of the train at `front`, moving at `kmh` in the direction of the
        /// leg, for `dt` seconds.
        fn at(&mut self, front: f32, kmh: f32, dt: f32) -> SignalEvents {
            let dir = self.service.leg.dir();
            let train = train(self.service.leg, front, kmh / 3.6 * dir);
            let step = Step { dt, ..default() };
            self.signals.update(&self.service, &train, &step)
        }

        fn ahead(&self, front: f32) -> Option<(DistantAspect, f32)> {
            let leg = self.service.leg;
            self.signals.ahead(leg, &train(leg, front, 0.0))
        }
    }

    fn train(leg: Leg, front: f32, speed: f32) -> Train {
        let head_s = match leg {
            Leg::Outbound => front,
            Leg::Return => front + train_length(),
        };
        Train { head_s, speed }
    }

    /// Main signals of a leg by index.
    fn of(leg: Leg) -> impl Iterator<Item = usize> {
        (0..SIGNALS.len()).filter(move |&i| SIGNALS[i].leg == leg)
    }

    /// Some of the [`varying`] signals, at least one for each leg.
    fn some_varying() -> [(Leg, usize); 5] {
        [
            (Leg::Outbound, 2700.0),
            (Leg::Outbound, 20_220.0),
            (Leg::Return, 16_420.0),
            (Leg::Return, 2650.0),
            (Leg::Return, 620.0),
        ]
        .map(|(leg, s)| (leg, signal_at(leg, s)))
    }

    #[test]
    fn varying_signals_are_the_block_signals_of_their_leg() {
        for leg in LEGS {
            let blocks: Vec<usize> = of(leg)
                .filter(|&i| WORKING[i].0 == Control::Block)
                .collect();
            assert_eq!(blocks, varying(leg));
            // Each can be announced in time.
            assert!(blocks.iter().all(|&i| SIGNALS[i].distant.is_some()));
        }
    }

    #[test]
    fn signals_come_in_the_order_of_their_leg() {
        for leg in LEGS {
            let along: Vec<f32> = of(leg).map(|i| SIGNALS[i].s * leg.dir()).collect();
            assert!(along.is_sorted(), "{along:?}");
            let parts = |i: &usize| part_of(*i);
            let found: std::collections::HashSet<_> = varying(leg).iter().map(parts).collect();
            assert_eq!(found.len(), PARTS);
        }
    }

    #[test]
    fn signals_of_the_other_leg_are_dark() {
        for leg in LEGS {
            let mut scene = Scene::new(leg, 1, Situation::Clear);
            scene.at(2300.0, 50.0, 0.1);
            for i in of(leg.other()) {
                assert_eq!(scene.signals.main[i], MainAspect::Dark);
                assert_eq!(scene.signals.distant[i], DistantAspect::Dark);
            }
            for i in of(leg) {
                assert_ne!(scene.signals.main[i], MainAspect::Dark);
            }
        }
    }

    #[test]
    fn departure_signals_clear_before_the_doors_can_close() {
        for (leg, stop, i, open) in [
            (Leg::Outbound, 0, 255.0, MainAspect::Reduced),
            (Leg::Outbound, 1, 1460.0, MainAspect::Go),
            (Leg::Return, 0, 4005.0, MainAspect::Go),
            (Leg::Return, 1, 1215.0, MainAspect::Go),
        ] {
            let i = signal_at(leg, i);
            let mut scene = Scene::new(leg, stop, Situation::Clear);
            scene.service.phase = Phase::Boarding;
            let front = train_front(&scene.service, stop);
            let depart = scene.service.stops[stop].depart;
            scene.service.clock = depart - 10.1;
            scene.at(front, 0.0, 60.0);
            assert_eq!(scene.signals.main[i], MainAspect::Stop, "{i}");
            scene.service.clock = depart - 9.9;
            scene.at(front, 0.0, 0.1);
            assert_eq!(scene.signals.main[i], open, "{i}");
            // The train has gone, or never stopped here, ahead of time.
            scene.service.clock = depart - 60.0;
            scene.service.at = stop + 1;
            scene.at(front, 0.0, 0.1);
            assert_eq!(scene.signals.main[i], open, "{i}");
        }
    }

    fn train_front(service: &Service, stop: usize) -> f32 {
        let train = Train {
            head_s: service.stops[stop].head_s,
            speed: 0.0,
        };
        train.leading_s(service.leg.dir())
    }

    #[test]
    fn distant_signals_agree_with_their_main_signals() {
        for leg in LEGS {
            let mut all = vec![Situation::Clear];
            for &i in varying(leg) {
                all.extend([Situation::OpensOnApproach(i), Situation::Held(i)]);
            }
            for situation in all {
                for kmh in [40.0, 80.0] {
                    let mut scene = Scene::new(leg, 0, situation);
                    let (_, route) = load_route(Path::new(ASSET_DIR)).unwrap();
                    scene.service = Service::new(&route, Section::Full, leg).unwrap();
                    scene.service.phase = Phase::Running;
                    scene.service.clock = scene.service.stops[0].depart - 20.0;
                    for m in 0..9800 {
                        let front = match leg {
                            Leg::Outbound => 130.0 + 3.0 * m as f32,
                            Leg::Return => 29380.0 - 3.0 * m as f32,
                        };
                        scene.service.clock += 0.3;
                        scene.at(front, kmh, 0.1);
                        for i in of(leg) {
                            let (main, distant) = (scene.signals.main[i], scene.signals.distant[i]);
                            let on_red_mast = of(leg).any(|k| {
                                SIGNALS[i].distant == Some(SIGNALS[k].s)
                                    && scene.signals.main[k] == MainAspect::Stop
                            });
                            if SIGNALS[i].distant.is_none() || on_red_mast {
                                assert_eq!(distant, DistantAspect::Dark);
                            } else {
                                assert_eq!(distant, expectation(main));
                            }
                            // Red behind the front.
                            if (front - SIGNALS[i].s) * leg.dir() > 0.0 {
                                assert_eq!(main, MainAspect::Stop);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn end_signal_is_always_red() {
        let mut scene = Scene::new(Leg::Outbound, 2, Situation::Clear);
        let end = signal_at(Leg::Outbound, 4215.0);
        for front in [3300.0, 4166.0, 4214.0, 4216.0, 4214.0] {
            scene.at(front, 0.0, 60.0);
            assert_eq!(scene.signals.main[end], MainAspect::Stop);
        }
    }

    #[test]
    fn opens_on_approach_when_near_and_slow() {
        for (leg, i) in some_varying() {
            let open = WORKING[i].1;
            let mut scene = Scene::new(leg, 2, Situation::OpensOnApproach(i));
            let before = |d: f32| SIGNALS[i].s - d * leg.dir();
            for (d, kmh, want) in [
                (310.0, 0.0, MainAspect::Stop),
                (290.0, 61.0, MainAspect::Stop),
                (280.0, 59.0, open),
                // It stays open.
                (100.0, 80.0, open),
                (-1.0, 80.0, MainAspect::Stop),
            ] {
                let events = scene.at(before(d), kmh, 20.0);
                assert_eq!(scene.signals.main[i], want, "{i} at {d} m");
                assert_eq!(events, SignalEvents::default());
            }
        }
    }

    #[test]
    fn held_signal_clears_after_ten_seconds_within_200_m() {
        for (leg, i) in some_varying() {
            let mut scene = Scene::new(leg, 2, Situation::Held(i));
            let before = |d: f32| SIGNALS[i].s - d * leg.dir();
            scene.at(before(250.0), 0.0, 60.0);
            assert_eq!(scene.signals.main[i], MainAspect::Stop, "too far away");
            scene.at(before(150.0), 20.0, 0.1);
            scene.at(before(150.0), 0.0, 9.0);
            scene.at(before(140.0), 5.0, 0.1);
            scene.at(before(140.0), 0.0, 9.0);
            assert_eq!(scene.signals.main[i], MainAspect::Stop, "not in one go");
            scene.at(before(140.0), 0.0, 1.1);
            assert_eq!(scene.signals.main[i], WORKING[i].1);
        }
    }

    #[test]
    fn delay_is_announced_once_at_the_distant_signal() {
        for (leg, i) in some_varying() {
            let distant = SIGNALS[i].distant.unwrap();
            let delays = |situation| {
                let mut scene = Scene::new(leg, 2, situation);
                // Over it, back, and over it again.
                [-5.0, 5.0, 10.0, -5.0, 5.0]
                    .map(|d| scene.at(distant + d * leg.dir(), 30.0, 0.1).delay)
            };
            let held = [None, Some(hold_delay(i)), None, None, None];
            assert_eq!(delays(Situation::Held(i)), held);
            assert_eq!(delays(Situation::OpensOnApproach(i)), [None; 5]);
            assert_eq!(delays(Situation::Clear), [None; 5]);
        }
    }

    #[test]
    fn passing_red_counts_once_and_only_in_the_direction_of_the_leg() {
        for (leg, i, end) in [
            (Leg::Outbound, 2700.0, false),
            (Leg::Outbound, 4215.0, true),
            (Leg::Return, 2650.0, false),
            (Leg::Return, 620.0, false),
        ] {
            let i = signal_at(leg, i);
            let situation = if end {
                Situation::Clear
            } else {
                Situation::Held(i)
            };
            let mut scene = Scene::new(leg, 2, situation);
            let at = |d: f32| SIGNALS[i].s + d * leg.dir();
            let red = |penalty| SignalEvents {
                passed_red: true,
                penalty,
                delay: None,
            };
            let nothing = SignalEvents::default();
            assert_eq!(scene.at(at(-1.0), 30.0, 0.1), nothing);
            assert_eq!(scene.at(at(1.0), 30.0, 0.1), red(true));
            assert_eq!(scene.at(at(2.0), 30.0, 0.1), nothing);
            // Backing past it is free; passing it again brakes but costs nothing more.
            assert_eq!(scene.at(at(-1.0), -10.0, 0.1), nothing);
            assert_eq!(scene.at(at(1.0), 30.0, 0.1), red(false));
            // After ten seconds at a stand it lets the train pass, unless it is the last.
            scene.at(at(1.0), 0.0, 10.1);
            scene.at(at(-1.0), -10.0, 0.1);
            assert_eq!(scene.signals.main[i] == MainAspect::Stop, end);
            let again = scene.at(at(1.0), 30.0, 0.1);
            assert_eq!(again, if end { red(false) } else { nothing });
        }
    }

    #[test]
    fn a_passed_signal_clears_again_for_a_train_that_backs_up() {
        // Too far at Paradis, back to the platform, and off again.
        let mut scene = Scene::new(Leg::Outbound, 1, Situation::Clear);
        for (front, kmh, want) in [
            (1450.0, 20.0, MainAspect::Go),
            (1470.0, 20.0, MainAspect::Stop),
            (1390.0, -10.0, MainAspect::Go),
        ] {
            assert!(!scene.at(front, kmh, 0.1).passed_red);
            assert_eq!(scene.signals.main[1], want);
        }
    }

    #[test]
    fn ahead_is_empty_until_the_distant_signal() {
        use DistantAspect::{ExpectGo, ExpectReduced, ExpectStop};
        let mut scene = Scene::new(Leg::Outbound, 2, Situation::Held(2));
        scene.at(1890.0, 0.0, 0.1);
        assert_eq!(scene.ahead(1890.0), None);
        assert_eq!(scene.ahead(2060.0), Some((ExpectStop, 640.0)));
        scene.at(2600.0, 0.0, 11.0);
        assert_eq!(scene.ahead(2600.0), Some((ExpectGo, 100.0)));
        assert_eq!(scene.ahead(2701.0), None);
        // On the shared mast the next one takes over at once.
        let mut scene = Scene::new(Leg::Return, 2, Situation::Clear);
        scene.at(1300.0, 0.0, 0.1);
        assert_eq!(scene.ahead(1220.0), Some((ExpectGo, 5.0)));
        assert_eq!(scene.ahead(1210.0), Some((ExpectReduced, 590.0)));
    }

    #[test]
    fn situations_are_drawn_evenly_and_repeatably() {
        assert_eq!(Signals::default().situations, Situations::default());
        for leg in LEGS {
            // Seeds as close together as clock readings may be.
            let drawn: Vec<Situations> = (0..3000)
                .map(|i| Situations::draw(leg, 1_790_000_000 + i))
                .collect();
            for part in 0..PARTS {
                let count = |want: &dyn Fn(&Situation) -> bool| {
                    drawn.iter().filter(|s| want(&s.0[part])).count() as f32 / drawn.len() as f32
                };
                let third = |share: f32| (0.28..0.39).contains(&share);
                assert!(third(count(&|s| *s == Situation::Clear)));
                assert!(third(count(&|s| matches!(s, Situation::Held(_)))));
                let here = varying(leg).iter().filter(|i| part_of(**i) == part);
                let third = 1.0 / 3.0 / here.clone().count() as f32;
                for &i in here {
                    let share = count(&|s| *s == Situation::Held(i));
                    assert!(share > 0.7 * third, "{share}");
                }
            }
            // The parts do not depend on each other.
            for (a, b) in [(0, 1), (0, 2), (1, 2)] {
                let both = |s: &&Situations| [s.0[a], s.0[b]] == [Situation::Clear; 2];
                let clear = drawn.iter().filter(both).count();
                assert!((250..420).contains(&clear), "{clear}");
            }
            assert_eq!(Situations::draw(leg, 5), Situations::draw(leg, 5));
        }
    }
}
