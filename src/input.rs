//! What the keys do. The systems decide when to listen, so the same press can, for
//! example, both end a pause and take the train back to the last station.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

pub enum Action {
    ThrottleUp,
    ThrottleDown,
    Brake,
    EmergencyBrake,
    Reverser,
    LeftDoors,
    RightDoors,
    ChangeView,
    Wipers,
    Horn,
    Mute,
    GoBack,
    WholeRun,
    Confirm,
    Cancel,
    Quit,
    Settings,
    PreviousRun,
    NextRun,
    ChangeTime,
    ChangeWeather,
    MenuUp,
    MenuDown,
    Decrease,
    Increase,
}

#[derive(SystemParam)]
pub struct Keyboard<'w> {
    keys: Res<'w, ButtonInput<KeyCode>>,
}

impl Keyboard<'_> {
    /// The levers and the modifier work while held. Everything else acts once per press.
    pub fn active(&self, action: Action) -> bool {
        use Action::*;
        let keys = &self.keys;
        match action {
            ThrottleUp => keys.any_pressed([KeyCode::KeyW, KeyCode::ArrowUp]),
            ThrottleDown => keys.any_pressed([KeyCode::KeyS, KeyCode::ArrowDown]),
            Brake => keys.pressed(KeyCode::Space),
            WholeRun => keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]),

            EmergencyBrake => keys.just_pressed(KeyCode::KeyB),
            Reverser => keys.just_pressed(KeyCode::KeyR),
            LeftDoors | Quit => keys.just_pressed(KeyCode::KeyQ),
            RightDoors => keys.just_pressed(KeyCode::KeyE),
            ChangeView => keys.just_pressed(KeyCode::KeyC),
            Wipers => keys.just_pressed(KeyCode::KeyV),
            Horn => keys.just_pressed(KeyCode::KeyH),
            Mute => keys.just_pressed(KeyCode::KeyM),
            GoBack => keys.just_pressed(KeyCode::Backspace),
            Confirm => keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]),
            Cancel => keys.just_pressed(KeyCode::Escape),
            Settings => keys.just_pressed(KeyCode::KeyO),
            PreviousRun | Decrease => keys.just_pressed(KeyCode::ArrowLeft),
            NextRun | Increase => keys.just_pressed(KeyCode::ArrowRight),
            ChangeTime | MenuUp => keys.just_pressed(KeyCode::ArrowUp),
            ChangeWeather | MenuDown => keys.just_pressed(KeyCode::ArrowDown),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::input::ButtonState::{Pressed, Released};

    #[test]
    fn holding_up_raises_the_throttle_but_steps_only_once_in_a_menu() {
        use Action::*;
        let mut world = World::new();
        world.init_resource::<ButtonInput<KeyCode>>();
        let mut frame = |changes: &[_]| {
            let mut keys = world.resource_mut::<ButtonInput<KeyCode>>();
            keys.clear();
            for change in changes {
                match change {
                    Pressed => keys.press(KeyCode::ArrowUp),
                    Released => keys.release(KeyCode::ArrowUp),
                }
            }
            world
                .run_system_once(|keys: Keyboard| {
                    [ThrottleUp, ChangeTime, MenuUp].map(|a| keys.active(a))
                })
                .unwrap()
        };
        assert_eq!(frame(&[Pressed]), [true, true, true]);
        assert_eq!(frame(&[]), [true, false, false]);
        assert_eq!(frame(&[Pressed]), [true, false, false]);
        assert_eq!(frame(&[Released]), [false, false, false]);
        assert_eq!(frame(&[Pressed, Released]), [false, true, true]);
    }
}
