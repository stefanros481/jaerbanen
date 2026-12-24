//! Time of day and weather: what the player can choose, and how each combination looks.
//! They are chosen before the start and stay the same until the next choice.
//! See `docs/plan-weather.md`.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::physics::Grip;
use crate::service::{Phase, Service};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeOfDay {
    #[default]
    Day,
    Dusk,
    Night,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Weather {
    #[default]
    Clear,
    Rain,
    Fog,
}

/// Changes only on the start screen, so systems can wait for `resource_changed`.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Conditions {
    pub time: TimeOfDay,
    pub weather: Weather,
}

/// How far one sees in clear weather (m): before the edge of the terrain.
pub const CLEAR_REACH: f32 = 4500.0;

/// The sky, its light and the haze. Colours are linear light, in units where 1 is a white wall
/// in full daylight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// Towards the sun or the moon.
    pub to_sun: Vec3,
    pub sun_colour: Color,
    pub illuminance: f32,
    pub shadows: bool,
    /// Added to the sky where the sun or the moon itself is.
    pub disc: Vec3,
    pub haze: Vec3,
    pub zenith: Vec3,
    /// Extra light in the haze towards the sun.
    pub glow: Vec3,
    /// How fast the haze gives way to the sky above the horizon; 0 for never.
    pub clearing: f32,
    pub cloud_lit: Vec3,
    pub cloud_shade: Vec3,
    /// Noise from which there is some cloud, and full cloud. Lower gives more.
    pub cloud_from: (f32, f32),
    pub stars: f32,
    /// What the ground sends back up, for the underside of things.
    pub ground: Vec3,
    /// Where the haze starts, and where it hides everything (m).
    pub haze_start: f32,
    pub reach: f32,
}

impl TimeOfDay {
    fn next(self) -> Self {
        match self {
            Self::Day => Self::Dusk,
            Self::Dusk => Self::Night,
            Self::Night => Self::Day,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Day => "DAY",
            Self::Dusk => "DUSK",
            Self::Night => "NIGHT",
        }
    }

    /// Clock time that timetable times count from (s after midnight).
    pub fn clock_zero(self) -> f32 {
        3600.0
            * match self {
                Self::Day => 12.0,
                Self::Dusk => 18.0,
                Self::Night => 22.0,
            }
    }
}

impl Weather {
    fn next(self) -> Self {
        match self {
            Self::Clear => Self::Rain,
            Self::Rain => Self::Fog,
            Self::Fog => Self::Clear,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Clear => "CLEAR",
            Self::Rain => "RAIN",
            Self::Fog => "FOG",
        }
    }
}

impl Conditions {
    #[cfg(test)]
    pub fn all() -> impl Iterator<Item = Self> {
        [TimeOfDay::Day, TimeOfDay::Dusk, TimeOfDay::Night]
            .into_iter()
            .flat_map(|time| {
                [Weather::Clear, Weather::Rain, Weather::Fog].map(|weather| Self { time, weather })
            })
    }

    /// Both by name, as in "night" and "rain".
    pub fn parse(time: Option<&str>, weather: Option<&str>) -> Self {
        Self {
            time: match time.map(str::to_ascii_lowercase).as_deref() {
                Some("dusk") => TimeOfDay::Dusk,
                Some("night") => TimeOfDay::Night,
                _ => TimeOfDay::Day,
            },
            weather: match weather.map(str::to_ascii_lowercase).as_deref() {
                Some("rain") => Weather::Rain,
                Some("fog") => Weather::Fog,
                _ => Weather::Clear,
            },
        }
    }

    /// How the rails hold: only rain makes them slippery.
    pub fn grip(self) -> Grip {
        match self.weather {
            Weather::Rain => Grip::Wet,
            Weather::Clear | Weather::Fog => Grip::Dry,
        }
    }

    pub fn look(self) -> Look {
        let clear = match self.time {
            TimeOfDay::Day => DAY,
            TimeOfDay::Dusk => DUSK,
            TimeOfDay::Night => NIGHT,
        };
        // Light through a closed layer of cloud: grey, from everywhere, without shadows.
        let (light, haze, illuminance) = match self.time {
            TimeOfDay::Day => (1.0, Vec3::new(0.62, 0.68, 0.74), 1_400.0),
            TimeOfDay::Dusk => (0.30, Vec3::new(0.19, 0.18, 0.23), 300.0),
            TimeOfDay::Night => (0.07, Vec3::new(0.034, 0.042, 0.060), 130.0),
        };
        let tint = haze / haze.max_element() * light;
        let closed = Look {
            illuminance,
            shadows: false,
            disc: Vec3::ZERO,
            haze,
            glow: clear.glow * 0.04,
            stars: 0.0,
            ground: tint * 0.14,
            ..clear
        };
        match self.weather {
            Weather::Clear => clear,
            Weather::Rain => Look {
                zenith: tint * 0.42,
                cloud_lit: tint * 0.74,
                cloud_shade: tint * 0.40,
                cloud_from: (0.15, 0.62),
                haze_start: 60.0,
                reach: 2000.0,
                ..closed
            },
            Weather::Fog => Look {
                haze: haze * 1.1,
                zenith: haze * 1.1,
                clearing: 0.0,
                cloud_from: (2.0, 3.0),
                haze_start: 5.0,
                reach: 400.0,
                ..closed
            },
        }
    }
}

/// Afternoon, with the sun low in the west.
const DAY: Look = Look {
    to_sun: Vec3::new(-60.0, 35.0, 25.0),
    sun_colour: Color::srgb(1.0, 0.91, 0.76),
    illuminance: 10_500.0,
    shadows: true,
    disc: Vec3::new(9.0, 8.2, 6.5),
    haze: Vec3::new(0.78, 0.92, 1.08),
    zenith: Vec3::new(0.12, 0.33, 0.80),
    glow: Vec3::new(0.55, 0.40, 0.20),
    clearing: 2.6,
    cloud_lit: Vec3::new(1.75, 1.68, 1.55),
    cloud_shade: Vec3::new(0.70, 0.78, 0.90),
    cloud_from: (0.50, 0.74),
    stars: 0.0,
    ground: Vec3::new(0.23, 0.23, 0.19),
    haze_start: 700.0,
    reach: CLEAR_REACH,
};

/// The sun is about to set in a red haze.
const DUSK: Look = Look {
    to_sun: Vec3::new(-60.0, 7.0, 25.0),
    sun_colour: Color::srgb(1.0, 0.56, 0.30),
    illuminance: 3_600.0,
    disc: Vec3::new(7.0, 3.6, 1.4),
    haze: Vec3::new(0.34, 0.27, 0.32),
    zenith: Vec3::new(0.05, 0.08, 0.22),
    glow: Vec3::new(0.95, 0.42, 0.10),
    clearing: 2.2,
    cloud_lit: Vec3::new(0.95, 0.42, 0.30),
    cloud_shade: Vec3::new(0.17, 0.16, 0.24),
    stars: 0.12,
    ground: Vec3::new(0.06, 0.055, 0.055),
    ..DAY
};

/// Brighter than a real night, so that the line can be read outside the headlights.
const NIGHT: Look = Look {
    to_sun: Vec3::new(40.0, 42.0, 34.0),
    sun_colour: Color::srgb(0.62, 0.76, 1.0),
    illuminance: 480.0,
    shadows: false,
    disc: Vec3::new(1.6, 1.6, 1.5),
    haze: Vec3::new(0.034, 0.048, 0.080),
    zenith: Vec3::new(0.007, 0.013, 0.034),
    glow: Vec3::new(0.025, 0.032, 0.042),
    cloud_lit: Vec3::new(0.085, 0.10, 0.14),
    cloud_shade: Vec3::new(0.018, 0.024, 0.040),
    stars: 1.0,
    ground: Vec3::new(0.008, 0.010, 0.012),
    ..DAY
};

/// Up changes the time and Down the weather, before the start only.
pub fn choose(
    keys: Res<ButtonInput<KeyCode>>,
    service: Res<Service>,
    mut conditions: ResMut<Conditions>,
) {
    if service.phase != Phase::Briefing {
        return;
    }
    if keys.just_pressed(KeyCode::ArrowUp) {
        conditions.time = conditions.time.next();
    }
    if keys.just_pressed(KeyCode::ArrowDown) {
        conditions.weather = conditions.weather.next();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::route::{ASSET_DIR, load_route};
    use crate::service::{Leg, Section};
    use bevy::ecs::system::RunSystemOnce;

    #[test]
    fn conditions_are_chosen_before_the_start_only() {
        let (_, route) = load_route(std::path::Path::new(ASSET_DIR)).unwrap();
        let mut world = World::new();
        world.insert_resource(Service::new(&route, Section::North, Leg::Outbound).unwrap());
        world.init_resource::<Conditions>();
        let press = |world: &mut World, key| {
            let mut keys = ButtonInput::<KeyCode>::default();
            keys.press(key);
            world.insert_resource(keys);
            world.run_system_once(choose).unwrap();
            let c = world.resource::<Conditions>();
            (c.time.label(), c.weather.label())
        };
        let (up, down) = (KeyCode::ArrowUp, KeyCode::ArrowDown);
        for (key, want) in [
            (up, ("DUSK", "CLEAR")),
            (down, ("DUSK", "RAIN")),
            (up, ("NIGHT", "RAIN")),
            (down, ("NIGHT", "FOG")),
            (up, ("DAY", "FOG")),
            (down, ("DAY", "CLEAR")),
        ] {
            assert_eq!(press(&mut world, key), want);
        }
        world.resource_mut::<Service>().phase = Phase::Boarding;
        for key in [up, down] {
            assert_eq!(press(&mut world, key), ("DAY", "CLEAR"));
        }
    }

    #[test]
    fn it_gets_darker_and_the_view_shorter() {
        let look = |time, weather| Conditions { time, weather }.look();
        for weather in [Weather::Clear, Weather::Rain, Weather::Fog] {
            let [day, dusk, night] =
                [TimeOfDay::Day, TimeOfDay::Dusk, TimeOfDay::Night].map(|t| look(t, weather));
            for (a, b) in [(day, dusk), (dusk, night)] {
                assert!(a.illuminance > b.illuminance);
                assert!(a.haze.element_sum() > b.haze.element_sum());
            }
        }
        for c in Conditions::all() {
            let look = c.look();
            assert!(look.haze_start < look.reach && look.reach <= CLEAR_REACH);
            assert_eq!(look.reach == CLEAR_REACH, c.weather == Weather::Clear);
        }
    }
}
