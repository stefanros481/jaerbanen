//! Minimal text HUD: speed, throttle, brake, reverser, next station and warnings.
//! Only ASCII is used because Bevy's bundled font covers little else.

use bevy::prelude::*;

use crate::camera::{CameraRig, CameraView};
use crate::controls::Controls;
use crate::physics::{
    CurveWarning, Reverser, curve_speed_limit, curve_warning, upcoming_min_radius,
};
use crate::route::Route;
use crate::track::Track;
use crate::train::{Train, at_buffer_stop};

type StatusFilter = (With<StatusText>, Without<WarningText>, Without<StationText>);

const AMBER: Color = Color::srgb(1.0, 0.75, 0.1);
const RED: Color = Color::srgb(1.0, 0.25, 0.25);

#[derive(Component)]
pub struct StatusText;

#[derive(Component)]
pub struct WarningText;

#[derive(Component)]
pub struct StationText;

const ATTRIBUTION: &str =
    "Map data (c) OpenStreetMap contributors (ODbL), terrain (c) Kartverket (CC BY 4.0)";
/// Within this distance of a station the HUD says "At" instead of "Next".
const AT_STATION: f32 = 60.0;

const KEY_HINT: &str = "W/S throttle   Space brake   B emergency   R reverser   C camera   Mouse drag look   Scroll zoom   Esc quit";

pub fn spawn_hud(mut commands: Commands) {
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(16.0),
            bottom: Val::Px(16.0),
            padding: UiRect::axes(Val::Px(10.0), Val::Px(5.0)),
            ..default()
        },
        BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.45)),
        children![(
            Text::new(KEY_HINT),
            TextFont::from_font_size(15.0),
            TextColor(Color::srgb(0.85, 0.85, 0.85)),
        )],
    ));
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            right: Val::Px(12.0),
            top: Val::Px(8.0),
            ..default()
        },
        children![(
            Text::new(ATTRIBUTION),
            TextFont::from_font_size(12.0),
            TextColor(Color::srgba(1.0, 1.0, 1.0, 0.75)),
        )],
    ));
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
                TextColor(Color::srgb(0.6, 0.85, 1.0)),
                StationText,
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

pub fn status_text(speed: f32, controls: &Controls, view: CameraView) -> String {
    let brake = if controls.emergency {
        "EMERGENCY".to_string()
    } else {
        format!(
            "[{}] {:>3.0}%",
            bar(controls.brake, 10),
            controls.brake * 100.0
        )
    };
    let kmh = speed.abs() * 3.6;
    // Tenths at walking pace, where releasing the brake at the right moment matters.
    let kmh = if kmh < 9.95 {
        format!("{kmh:>4.1}")
    } else {
        format!("{kmh:>4.0}")
    };
    format!(
        "{kmh} km/h\nThrottle [{}] {:>3.0}%\nBrake    {}\nReverser {}\nCamera   {}",
        bar(controls.throttle, 10),
        controls.throttle * 100.0,
        brake,
        reverser_label(controls.reverser()),
        view.label(),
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

/// Spells Norwegian letters the bundled font lacks in ASCII (e.g. "Jattavagen").
fn ascii_name(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            'å' | 'Å' => if c == 'å' { "aa" } else { "Aa" }.to_string(),
            'ø' => "o".into(),
            'Ø' => "O".into(),
            'æ' => "ae".into(),
            'Æ' => "Ae".into(),
            c if c.is_ascii() => c.to_string(),
            _ => "?".into(),
        })
        .collect()
}

/// "Next     Mariero 1.2 km", "At       Paradis", or empty past the last station.
pub fn station_text(next: Option<(&str, f32)>) -> String {
    let next = next.map(|(name, d)| (ascii_name(name), d));
    let next = next.as_ref().map(|(n, d)| (n.as_str(), *d));
    match next {
        None => String::new(),
        Some((name, d)) if d.abs() <= AT_STATION => format!("At       {name}"),
        Some((name, d)) if d >= 1000.0 => format!("Next     {name} {:.1} km", d / 1000.0),
        Some((name, d)) => format!("Next     {name} {:.0} m", (d / 10.0).round() * 10.0),
    }
}

pub const BUFFER_STOP_TEXT: &str = "BUFFER STOP - use the reverser";

#[allow(clippy::too_many_arguments)]
pub fn update_hud(
    train: Res<Train>,
    track: Res<Track>,
    controls: Res<Controls>,
    rig: Res<CameraRig>,
    route: Option<Res<Route>>,
    mut status: Single<&mut Text, StatusFilter>,
    mut station: Single<&mut Text, (With<StationText>, Without<WarningText>)>,
    mut warning: Single<(&mut Text, &mut TextColor), With<WarningText>>,
) {
    status.0 = status_text(train.speed, &controls, rig.view);

    let dir = if train.speed.abs() > 0.5 {
        train.speed.signum()
    } else if controls.reverser() == Reverser::Reverse {
        -1.0
    } else {
        1.0
    };
    station.0 = station_text(
        route
            .as_ref()
            .and_then(|r| r.next_station(train.leading_s(dir), dir))
            .map(|(st, d)| (st.name.as_str(), d)),
    );

    let radius = upcoming_min_radius(&track, train.leading_s(dir), dir);
    let (text, color) = if at_buffer_stop(&track, train.head_s) {
        (BUFFER_STOP_TEXT.to_string(), RED)
    } else {
        warning_text(
            curve_warning(train.speed, radius),
            curve_speed_limit(radius),
        )
    };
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
        let text = status_text(25.0, &controls, CameraView::Chase);
        assert!(text.contains(" 90 km/h"), "{text}");
        assert!(text.contains("[######----]  60%"), "{text}");
        assert!(text.contains("FWD"), "{text}");
        assert!(text.contains("Camera   CHASE"), "{text}");
        assert!(status_text(0.5, &controls, CameraView::Chase).contains(" 1.8 km/h"));
        // Reverse speed is shown as a positive number.
        assert!(status_text(-10.0, &controls, CameraView::Chase).contains(" 36 km/h"));
    }

    #[test]
    fn status_text_flags_emergency() {
        let controls = Controls {
            emergency: true,
            ..default()
        };
        assert!(status_text(10.0, &controls, CameraView::Chase).contains("EMERGENCY"));
    }

    #[test]
    fn status_text_names_every_camera_view() {
        let controls = Controls::default();
        for view in [
            CameraView::Chase,
            CameraView::Cab,
            CameraView::Trackside,
            CameraView::Orbit,
        ] {
            let text = status_text(0.0, &controls, view);
            assert!(text.contains(view.label()), "{text}");
        }
    }

    #[test]
    fn key_hint_is_ascii_and_mentions_the_camera_key() {
        assert!(KEY_HINT.is_ascii());
        assert!(KEY_HINT.contains("C camera"));
    }

    #[test]
    fn hud_text_is_ascii_only() {
        let controls = Controls::default();
        assert!(status_text(12.0, &controls, CameraView::Chase).is_ascii());
        for w in [
            CurveWarning::Ok,
            CurveWarning::Caution,
            CurveWarning::Overspeed,
        ] {
            assert!(warning_text(w, 24.5).0.is_ascii());
        }
    }

    #[test]
    fn station_text_formats_distance() {
        assert_eq!(station_text(None), "");
        assert_eq!(
            station_text(Some(("Mariero", 1234.0))),
            "Next     Mariero 1.2 km"
        );
        assert_eq!(
            station_text(Some(("Paradis", 347.0))),
            "Next     Paradis 350 m"
        );
        assert_eq!(station_text(Some(("Paradis", 30.0))), "At       Paradis");
        assert_eq!(station_text(Some(("Paradis", -40.0))), "At       Paradis");
        assert!(ATTRIBUTION.is_ascii() && BUFFER_STOP_TEXT.is_ascii());
        assert_eq!(
            station_text(Some(("Jåttåvågen", 30.0))),
            "At       Jaattaavaagen"
        );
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
