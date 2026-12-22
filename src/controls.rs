//! Driver controls: throttle lever, brake, emergency brake and reverser.
//! `Controls::update` is pure so the lever behaviour is unit tested without a window.

use bevy::app::AppExit;
use bevy::prelude::*;

use crate::physics::{BRAKE_INTERLOCK, DriveInput, MAX_DT, Reverser};
use crate::train::Train;

const THROTTLE_UP_RATE: f32 = 0.5;
const THROTTLE_DOWN_RATE: f32 = 0.7;
const BRAKE_APPLY_RATE: f32 = 1.5;
const BRAKE_RELEASE_RATE: f32 = 2.0;
/// Reverser can only be moved below this speed (m/s).
const REVERSER_MAX_SPEED: f32 = 0.5;
/// Below this speed (m/s) the brake counts as having stopped the train.
const STOPPED_SPEED: f32 = 0.01;
/// Forward -> Neutral -> Reverse -> Neutral -> Forward.
const REVERSER_CYCLE: [Reverser; 4] = [
    Reverser::Forward,
    Reverser::Neutral,
    Reverser::Reverse,
    Reverser::Neutral,
];

/// What the driver is pressing this frame.
#[derive(Default, Clone, Copy, Debug)]
pub struct Inputs {
    pub throttle_up: bool,
    pub throttle_down: bool,
    pub brake: bool,
    pub emergency_pressed: bool,
    pub reverser_pressed: bool,
}

#[derive(Resource, Debug, Default)]
pub struct Controls {
    /// Throttle lever, 0..=1.
    pub throttle: f32,
    /// Service brake level, 0..=1.
    pub brake: f32,
    /// Emergency brake, latched until the train has stopped.
    pub emergency: bool,
    pub(crate) reverser_index: usize,
}

impl Controls {
    pub fn reverser(&self) -> Reverser {
        REVERSER_CYCLE[self.reverser_index]
    }

    pub fn drive_input(&self) -> DriveInput {
        DriveInput {
            throttle: self.throttle,
            brake: self.brake,
            emergency: self.emergency,
            reverser: self.reverser(),
        }
    }

    /// Triggers the emergency brake for the driver, as passing a red signal does.
    pub fn trip_emergency(&mut self) {
        self.emergency = true;
    }

    /// Applies one frame of key input. `speed` is the current signed train speed (m/s).
    pub fn update(&mut self, input: &Inputs, dt: f32, speed: f32) {
        let dt = dt.clamp(0.0, MAX_DT);

        if input.reverser_pressed && speed.abs() < REVERSER_MAX_SPEED {
            self.reverser_index = (self.reverser_index + 1) % REVERSER_CYCLE.len();
        }

        if input.emergency_pressed {
            self.trip_emergency();
        }
        // Only at an exact stand, where the holding brake takes over: any earlier and a
        // descent would set the train rolling again.
        if self.emergency && speed == 0.0 {
            self.emergency = false;
            self.brake = 0.0;
        }

        if self.emergency {
            self.throttle = 0.0;
            self.brake = 1.0;
            return;
        }

        let mut lever = 0.0;
        if input.throttle_up {
            lever += THROTTLE_UP_RATE;
        }
        if input.throttle_down {
            lever -= THROTTLE_DOWN_RATE;
        }
        self.throttle = (self.throttle + lever * dt).clamp(0.0, 1.0);

        let brake_rate = if input.brake {
            BRAKE_APPLY_RATE
        } else {
            -BRAKE_RELEASE_RATE
        };
        self.brake = (self.brake + brake_rate * dt).clamp(0.0, 1.0);

        // Braked to a stand: close the throttle, or the train would drive off by itself
        // as soon as the brake is released.
        if speed.abs() < STOPPED_SPEED && self.brake > BRAKE_INTERLOCK {
            self.throttle = 0.0;
        }
    }
}

/// Maps keys to `Inputs`: W/Up and S/Down throttle, Space brake, B emergency, R reverser, Esc quit.
pub fn read_keyboard(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    train: Res<Train>,
    mut controls: ResMut<Controls>,
    mut exit: MessageWriter<AppExit>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
    }
    let input = Inputs {
        throttle_up: keys.any_pressed([KeyCode::KeyW, KeyCode::ArrowUp]),
        throttle_down: keys.any_pressed([KeyCode::KeyS, KeyCode::ArrowDown]),
        brake: keys.pressed(KeyCode::Space),
        emergency_pressed: keys.just_pressed(KeyCode::KeyB),
        reverser_pressed: keys.just_pressed(KeyCode::KeyR),
    };
    controls.update(&input, time.delta_secs(), train.speed);
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.02;

    fn hold(controls: &mut Controls, input: Inputs, seconds: f32, speed: f32) {
        let steps = (seconds / DT).round() as usize;
        for _ in 0..steps {
            controls.update(&input, DT, speed);
        }
    }

    fn up() -> Inputs {
        Inputs {
            throttle_up: true,
            ..default()
        }
    }

    fn down() -> Inputs {
        Inputs {
            throttle_down: true,
            ..default()
        }
    }

    #[test]
    fn starts_idle_in_forward() {
        let c = Controls::default();
        assert_eq!((c.throttle, c.brake, c.emergency), (0.0, 0.0, false));
        assert_eq!(c.reverser(), Reverser::Forward);
    }

    #[test]
    fn throttle_rises_at_half_per_second_and_clamps() {
        let mut c = Controls::default();
        hold(&mut c, up(), 1.0, 0.0);
        assert!((c.throttle - 0.5).abs() < 0.02, "{}", c.throttle);
        hold(&mut c, up(), 5.0, 0.0);
        assert_eq!(c.throttle, 1.0);
    }

    #[test]
    fn throttle_falls_faster_and_clamps_at_zero() {
        let mut c = Controls::default();
        hold(&mut c, up(), 3.0, 0.0);
        assert_eq!(c.throttle, 1.0);
        hold(&mut c, down(), 0.5, 0.0);
        assert!((c.throttle - 0.65).abs() < 0.02, "{}", c.throttle);
        hold(&mut c, down(), 5.0, 0.0);
        assert_eq!(c.throttle, 0.0);
    }

    #[test]
    fn lever_holds_position_with_no_keys() {
        let mut c = Controls::default();
        hold(&mut c, up(), 1.0, 0.0);
        let t = c.throttle;
        hold(&mut c, Inputs::default(), 2.0, 0.0);
        assert_eq!(c.throttle, t);
    }

    #[test]
    fn brake_builds_and_releases() {
        let mut c = Controls::default();
        let brake = Inputs {
            brake: true,
            ..default()
        };
        hold(&mut c, brake, 0.5, 10.0);
        assert!((c.brake - 0.75).abs() < 0.03, "{}", c.brake);
        hold(&mut c, brake, 2.0, 10.0);
        assert_eq!(c.brake, 1.0);
        hold(&mut c, Inputs::default(), 0.25, 10.0);
        assert!((c.brake - 0.5).abs() < 0.03, "{}", c.brake);
        hold(&mut c, Inputs::default(), 2.0, 10.0);
        assert_eq!(c.brake, 0.0);
    }

    #[test]
    fn brake_interlock_shows_in_drive_input() {
        let mut c = Controls::default();
        hold(&mut c, up(), 2.0, 10.0);
        let brake = Inputs {
            brake: true,
            ..default()
        };
        hold(&mut c, brake, 0.2, 10.0);
        assert!(c.drive_input().brake > crate::physics::BRAKE_INTERLOCK);
        assert!(c.drive_input().throttle > 0.0, "lever stays where it was");
    }

    #[test]
    fn braking_to_a_stand_closes_the_throttle() {
        let mut c = Controls::default();
        hold(&mut c, up(), 1.0, 10.0);
        let brake = Inputs {
            brake: true,
            ..default()
        };
        hold(&mut c, brake, 0.5, 0.0);
        hold(&mut c, Inputs::default(), 2.0, 0.0);
        assert_eq!((c.throttle, c.brake), (0.0, 0.0));
        // Pulling away from a stand still works.
        hold(&mut c, up(), 1.0, 0.0);
        assert!(c.throttle > 0.4);
    }

    #[test]
    fn emergency_zeroes_throttle_and_latches_until_stopped() {
        let mut c = Controls::default();
        hold(&mut c, up(), 2.0, 20.0);
        let press = Inputs {
            emergency_pressed: true,
            ..default()
        };
        c.update(&press, DT, 20.0);
        assert!(c.emergency);
        assert_eq!(c.throttle, 0.0);
        assert_eq!(c.brake, 1.0);

        // Throttle keys are ignored while latched and moving.
        hold(&mut c, up(), 2.0, 5.0);
        assert!(c.emergency);
        assert_eq!(c.throttle, 0.0);

        // Stopped: latch releases.
        c.update(&Inputs::default(), DT, 0.0);
        assert!(!c.emergency);
        assert_eq!(c.brake, 0.0);
    }

    #[test]
    fn reverser_cycles_only_when_nearly_stopped() {
        let mut c = Controls::default();
        let press = Inputs {
            reverser_pressed: true,
            ..default()
        };
        c.update(&press, DT, 5.0);
        assert_eq!(c.reverser(), Reverser::Forward, "ignored while moving");

        let expected = [
            Reverser::Neutral,
            Reverser::Reverse,
            Reverser::Neutral,
            Reverser::Forward,
            Reverser::Neutral,
        ];
        for e in expected {
            c.update(&press, DT, 0.0);
            assert_eq!(c.reverser(), e);
        }
    }

    #[test]
    fn reverser_is_blocked_when_creeping_backwards_too() {
        let mut c = Controls::default();
        let press = Inputs {
            reverser_pressed: true,
            ..default()
        };
        c.update(&press, DT, -3.0);
        assert_eq!(c.reverser(), Reverser::Forward);
    }
}
