//! Signals along the line: where they stand and what they show.
//! See `docs/plan-signals.md` for the reasoning behind the positions.
#![allow(dead_code)]

use bevy::prelude::*;

use crate::service::Leg;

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
pub const SIGNALS: [MainSignal; 8] = [
    main_signal(255.0, Leg::Outbound, true, None),
    main_signal(1460.0, Leg::Outbound, false, Some(660.0)),
    main_signal(2700.0, Leg::Outbound, false, Some(1900.0)),
    main_signal(4215.0, Leg::Outbound, false, Some(3415.0)),
    main_signal(4005.0, Leg::Return, false, None),
    main_signal(2650.0, Leg::Return, false, Some(3450.0)),
    main_signal(1215.0, Leg::Return, false, Some(2015.0)),
    // The distant signal shares the mast of the main signal at 1215 m.
    main_signal(620.0, Leg::Return, false, Some(1215.0)),
];

/// What every signal shows now, by index in [`SIGNALS`].
#[derive(Resource, Debug, Default)]
pub struct Signals {
    pub main: [MainAspect; SIGNALS.len()],
    /// The distant signal of each main signal; dark where there is none.
    pub distant: [DistantAspect; SIGNALS.len()],
}
