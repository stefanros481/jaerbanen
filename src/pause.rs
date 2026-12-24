//! Pausing during a leg: time stands still, no key gets through to the game, and all sound
//! stops until the player goes on. See `docs/plan-pause-results.md`.

use bevy::prelude::*;
use bevy::window::WindowFocused;

use crate::service::{Phase, Service};
use crate::settings::{Menu, read_menu};

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Paused(pub bool);

/// Run condition of everything that belongs to the game itself.
pub fn is_running(paused: Res<Paused>) -> bool {
    !paused.0
}

const TEXT: &str = "PAUSED\n\nEsc, Enter: go on\nBackspace: last station again\nShift+Backspace: whole run again\nO: settings\nQ: quit";

#[derive(Component)]
struct Panel;

pub fn plugin(app: &mut App) {
    app.init_resource::<Paused>()
        .add_systems(Startup, spawn_panel)
        .add_systems(
            Update,
            (show_panel.after(read_menu), hold_sounds).after(read_pause),
        );
}

/// Pauses with Esc, or when the window loses the focus, and reads the keys of the pause. Has to
/// run before the systems of the game, so that Backspace reaches them in the same frame.
/// Before the start and in the results nothing can be lost, and Esc quits.
pub fn read_pause(
    keys: Res<ButtonInput<KeyCode>>,
    service: Option<Res<Service>>,
    menu: Res<Menu>,
    mut focus: MessageReader<WindowFocused>,
    mut paused: ResMut<Paused>,
    mut time: ResMut<Time<Virtual>>,
    mut exit: MessageWriter<AppExit>,
) {
    let left = focus.read().any(|f| !f.focused);
    // The settings are only open while the game stands still anyway.
    if menu.took_keys {
        return;
    }
    let esc = keys.just_pressed(KeyCode::Escape);
    if paused.0 {
        if keys.just_pressed(KeyCode::KeyQ) {
            exit.write(AppExit::Success);
        } else if !left
            && (esc
                || keys.any_just_pressed([
                    KeyCode::Enter,
                    KeyCode::NumpadEnter,
                    KeyCode::Backspace,
                ]))
        {
            paused.0 = false;
            time.unpause();
        }
        return;
    }
    let under_way = service.is_none_or(|s| !matches!(s.phase, Phase::Briefing | Phase::Finished));
    if under_way && (esc || left) {
        paused.0 = true;
        time.pause();
    } else if esc {
        exit.write(AppExit::Success);
    }
}

fn spawn_panel(mut commands: Commands) {
    commands
        .spawn((
            Panel,
            Visibility::Hidden,
            GlobalZIndex(1),
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.35)),
        ))
        .with_child((
            Node {
                padding: UiRect::axes(Val::Px(28.0), Val::Px(20.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.8)),
            Text::new(TEXT),
            TextFont::from_font_size(24.0),
            TextColor(Color::WHITE),
        ));
}

fn show_panel(
    paused: Res<Paused>,
    menu: Res<Menu>,
    mut panel: Single<&mut Visibility, With<Panel>>,
) {
    panel.set_if_neq(if paused.0 && !menu.open {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });
}

/// Every frame of the pause, as a sound gets its sink some time after it is spawned.
fn hold_sounds(paused: Res<Paused>, sinks: Query<&AudioSink>) {
    if paused.0 {
        sinks.iter().for_each(|sink| sink.pause());
    } else if paused.is_changed() {
        sinks.iter().for_each(|sink| sink.play());
    }
}
