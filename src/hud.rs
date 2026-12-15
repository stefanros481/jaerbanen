//! Minimal text HUD: speed, throttle, brake, reverser and the curve speed warning.
//! Only ASCII is used because Bevy's bundled font covers little else.

use bevy::prelude::*;

use crate::controls::Controls;
use crate::physics::{
    CurveWarning, Reverser, curve_speed_limit, curve_warning, upcoming_min_radius,
};
use crate::track::Track;
use crate::train::Train;

const AMBER: Color = Color::srgb(1.0, 0.75, 0.1);
const RED: Color = Color::srgb(1.0, 0.25, 0.25);

#[derive(Component)]
pub struct StatusText;

#[derive(Component)]
pub struct WarningText;

pub fn spawn_hud(mut commands: Commands) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(16.0),
                top: Val::Px(16.0),
                padding: UiRect::all(Val::Px(12.0)),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.0),
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.55)),
        ))
        .with_children(|hud| {
            hud.spawn((
                Text::new(""),
                TextFont::from_font_size(22.0),
                TextColor(Color::WHITE),
                StatusText,
            ));
            hud.spawn((
                Text::new(""),
                TextFont::from_font_size(22.0),
                TextColor(AMBER),
                WarningText,
            ));
        });
}

/// ASCII bar such as `######----` for a 0..=1 value.
pub fn bar(value: f32, width: usize) -> String {
    let filled = (value.clamp(0.0, 1.0) * width as f32).round() as usize;
    format!("{}{}", "#".repeat(filled), "-".repeat(width - filled))
}

pub fn reverser_label(r: Reverser) -> &'static str {
    match r {
        Reverser::Forward => "FWD",
        Reverser::Neutral => "NEU",
        Reverser::Reverse => "REV",
    }
}

pub fn status_text(speed: f32, controls: &Controls) -> String {
    let brake = if controls.emergency {
        "EMERGENCY".to_string()
    } else {
        format!(
            "[{}] {:>3.0}%",
            bar(controls.brake, 10),
            controls.brake * 100.0
        )
    };
    format!(
        "{:>4.0} km/h\nThrottle [{}] {:>3.0}%\nBrake    {}\nReverser {}",
        speed.abs() * 3.6,
        bar(controls.throttle, 10),
        controls.throttle * 100.0,
        brake,
        reverser_label(controls.reverser()),
    )
}

/// Warning line text and colour; empty text means no warning.
pub fn warning_text(warning: CurveWarning, limit_ms: f32) -> (String, Color) {
    let limit = format!("CURVE LIMIT {:.0} km/h", limit_ms * 3.6);
    match warning {
        CurveWarning::Ok => (String::new(), AMBER),
        CurveWarning::Caution => (limit, AMBER),
        CurveWarning::Overspeed => (format!("OVERSPEED - {limit}"), RED),
    }
}

pub fn update_hud(
    train: Res<Train>,
    track: Res<Track>,
    controls: Res<Controls>,
    mut status: Single<&mut Text, (With<StatusText>, Without<WarningText>)>,
    mut warning: Single<(&mut Text, &mut TextColor), With<WarningText>>,
) {
    status.0 = status_text(train.speed, &controls);

    let dir = if train.speed.abs() > 0.5 {
        train.speed.signum()
    } else if controls.reverser() == Reverser::Reverse {
        -1.0
    } else {
        1.0
    };
    let radius = upcoming_min_radius(&track, train.leading_s(dir), dir);
    let (text, color) = warning_text(
        curve_warning(train.speed, radius),
        curve_speed_limit(radius),
    );
    let (warning_text_component, warning_color) = &mut *warning;
    warning_text_component.0 = text;
    warning_color.0 = color;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_fills_proportionally_and_clamps() {
        assert_eq!(bar(0.0, 10), "----------");
        assert_eq!(bar(0.6, 10), "######----");
        assert_eq!(bar(1.0, 10), "##########");
        assert_eq!(bar(2.0, 10), "##########");
        assert_eq!(bar(-1.0, 10), "----------");
    }

    #[test]
    fn status_text_shows_speed_in_kmh_and_levers() {
        let controls = Controls {
            throttle: 0.6,
            ..default()
        };
        let text = status_text(25.0, &controls);
        assert!(text.contains(" 90 km/h"), "{text}");
        assert!(text.contains("[######----]  60%"), "{text}");
        assert!(text.contains("FWD"), "{text}");
        // Reverse speed is shown as a positive number.
        assert!(status_text(-10.0, &controls).contains(" 36 km/h"));
    }

    #[test]
    fn status_text_flags_emergency() {
        let controls = Controls {
            emergency: true,
            ..default()
        };
        assert!(status_text(10.0, &controls).contains("EMERGENCY"));
    }

    #[test]
    fn hud_text_is_ascii_only() {
        let controls = Controls::default();
        assert!(status_text(12.0, &controls).is_ascii());
        for w in [
            CurveWarning::Ok,
            CurveWarning::Caution,
            CurveWarning::Overspeed,
        ] {
            assert!(warning_text(w, 24.5).0.is_ascii());
        }
    }

    #[test]
    fn warning_text_levels() {
        assert!(warning_text(CurveWarning::Ok, 24.5).0.is_empty());
        let (caution, c1) = warning_text(CurveWarning::Caution, 24.5);
        assert_eq!(caution, "CURVE LIMIT 88 km/h");
        let (over, c2) = warning_text(CurveWarning::Overspeed, 24.5);
        assert_eq!(over, "OVERSPEED - CURVE LIMIT 88 km/h");
        assert_ne!(c1, c2);
    }
}
