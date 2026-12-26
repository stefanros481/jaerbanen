//! Minimal text HUD: speed, throttle, brake, reverser, next station and warnings.
//! Only ASCII is used because Bevy's bundled font covers little else.

use bevy::prelude::*;

use crate::best::{BestResults, Outcome, most_points};
use crate::camera::{CameraRig, CameraView};
use crate::conditions::{Conditions, TimeOfDay};
use crate::controls::Controls;
use crate::input::{Action, Keyboard};
use crate::physics::Reverser;
use crate::route::Route;
use crate::service::{Alignment, Leg, Notice, Phase, Service, clock_text, is_speeding, stars};
use crate::signals::{DistantAspect, Signals};
use crate::track::Track;
use crate::train::{Step, Train, at_buffer_stop};

type StatusFilter = (With<StatusText>, Without<WarningText>, Without<StationText>);

const AMBER: Color = Color::srgb(1.0, 0.75, 0.1);
const RED: Color = Color::srgb(1.0, 0.25, 0.25);

#[derive(Component)]
pub struct StatusText;

#[derive(Component)]
pub struct WarningText;

#[derive(Component)]
pub struct StationText;

/// The panel with speed, levers and next stop.
#[derive(Component)]
pub struct DrivingPanel;

const ATTRIBUTION: &str =
    "Map data (c) OpenStreetMap contributors (ODbL), terrain (c) Kartverket (CC BY 4.0)";
/// Within this distance of a station the HUD says "At" instead of "Next".
const AT_STATION: f32 = 60.0;

/// The results stand this far above the bottom, clear of the key hint (UI pixels). With ten
/// stops they are too high for the driving panel, which is hidden meanwhile.
const RESULTS_BOTTOM: f32 = 64.0;
const RESULTS_FONT: f32 = 20.0;
/// Space around the texts of the service, across and up (UI pixels).
const SERVICE_PADDING: Vec2 = Vec2::new(16.0, 10.0);
/// Letters for a station in the results: "Oksnavadporten" and some room.
const NAME_WIDTH: usize = 16;

/// In the cab view the desk fills the bottom of the picture, so the key hint and the prompt are
/// at the top, right of the driving panel (UI pixels).
const CAB_HINT_TOP: f32 = 30.0;
const CAB_PROMPT_TOP: f32 = 92.0;
/// Right of the driving panel at its widest, with a coming limit.
const CAB_PROMPT_LEFT: f32 = 476.0;
/// Scrolling does nothing there.
const CAB_KEY_HINT: &str = "W/S throttle   Space brake   B emergency   R reverser   C camera\nMouse drag look   V wipers   H horn   M sound   Esc pause";

const KEY_HINT: &str = "W/S throttle   Space brake   B emergency   R reverser   C camera   Mouse drag look   Scroll zoom   H horn   M sound   Esc pause";

/// Texts at the bottom that make room for the desk in the cab view.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub enum Movable {
    KeyHint,
    Prompt,
}

fn place(node: &mut Node, text: Movable, in_cab: bool) {
    let px = Val::Px;
    match (text, in_cab) {
        (Movable::KeyHint, false) => {
            (node.left, node.right) = (px(16.0), Val::Auto);
            (node.top, node.bottom) = (Val::Auto, px(16.0));
        }
        (Movable::KeyHint, true) => {
            (node.left, node.right) = (Val::Auto, px(12.0));
            (node.top, node.bottom) = (px(CAB_HINT_TOP), Val::Auto);
        }
        (Movable::Prompt, false) => {
            (node.top, node.bottom) = (Val::Auto, px(64.0));
            node.justify_content = JustifyContent::Center;
            node.padding = UiRect::ZERO;
        }
        (Movable::Prompt, true) => {
            (node.top, node.bottom) = (px(CAB_PROMPT_TOP), Val::Auto);
            node.justify_content = JustifyContent::FlexEnd;
            node.padding = UiRect::new(px(CAB_PROMPT_LEFT), px(12.0), px(0.0), px(0.0));
        }
    }
}

/// Moves the texts when the view changes to or from the cab.
pub fn arrange_hud(
    rig: Res<CameraRig>,
    mut was_in_cab: Local<bool>,
    mut texts: Query<(&Movable, &mut Node, &Children)>,
    mut words: Query<&mut Text>,
) {
    let in_cab = rig.view == CameraView::Cab;
    if in_cab != *was_in_cab {
        *was_in_cab = in_cab;
        for (text, mut node, children) in &mut texts {
            place(&mut node, *text, in_cab);
            if *text == Movable::KeyHint
                && let Ok(mut hint) = words.get_mut(children[0])
            {
                hint.0 = if in_cab { CAB_KEY_HINT } else { KEY_HINT }.to_string();
            }
        }
    }
}

pub fn spawn_hud(mut commands: Commands) {
    let mut hint = Node {
        position_type: PositionType::Absolute,
        padding: UiRect::axes(Val::Px(10.0), Val::Px(5.0)),
        ..default()
    };
    place(&mut hint, Movable::KeyHint, false);
    commands.spawn((
        Movable::KeyHint,
        hint,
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
            DrivingPanel,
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

/// "UP 8 o/oo", "DOWN 3 o/oo" or "LEVEL" for a slope seen in the direction of travel
/// (metres of rise per metre). The font lacks the per mille sign.
pub fn slope_text(gradient: f32) -> String {
    let per_mille = gradient * 1000.0;
    if per_mille.abs() < 1.0 {
        "LEVEL".to_string()
    } else {
        let way = if per_mille > 0.0 { "UP" } else { "DOWN" };
        format!("{way} {:.0} o/oo", per_mille.abs())
    }
}

/// `gradient` is seen in the direction of travel. The desk in the cab shows the speed and the
/// controls itself.
pub fn status_text(speed: f32, gradient: f32, controls: &Controls, view: CameraView) -> String {
    let rest = format!(
        "Slope    {}\nCamera   {}",
        slope_text(gradient),
        view.label()
    );
    if view == CameraView::Cab {
        return rest;
    }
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
        "{kmh} km/h\nThrottle [{}] {:>3.0}%\nBrake    {}\nReverser {}\n{rest}",
        bar(controls.throttle, 10),
        controls.throttle * 100.0,
        brake,
        reverser_label(controls.reverser()),
    )
}

/// Distance ahead, finer the closer it gets: "640 m", "42 m".
fn ahead_text(d: f32) -> String {
    let d = d.max(0.0);
    if d >= 100.0 {
        format!("{:.0} m", (d / 10.0).round() * 10.0)
    } else {
        format!("{d:.0} m")
    }
}

/// "Limit    40 km/h  (100 in 380 m)"; `next` is the coming limit and its distance.
pub fn limit_text(limit: f32, next: Option<(f32, f32)>) -> String {
    let next = next.map_or(String::new(), |(kmh, d)| {
        format!("  ({kmh:.0} in {})", ahead_text(d))
    });
    format!("Limit    {limit:.0} km/h{next}")
}

/// "Signal   EXPECT STOP 640 m": what the last distant signal shows now and the distance to
/// its main signal. Only the label before the first one, so that the panel keeps its height.
pub fn signal_text(ahead: Option<(DistantAspect, f32)>) -> String {
    let expect = match ahead {
        Some((DistantAspect::ExpectStop, _)) => "EXPECT STOP",
        Some((DistantAspect::ExpectReduced, _)) => "EXPECT REDUCED SPEED",
        Some((DistantAspect::ExpectGo, _)) => "EXPECT GO",
        Some((DistantAspect::Dark, _)) | None => return "Signal".to_string(),
    };
    let distance = ahead.map_or(String::new(), |(_, d)| ahead_text(d));
    format!("Signal   {expect} {distance}")
}

/// Warning line text and colour for a speed (m/s) and limit (km/h); empty text means no
/// warning. It is red when the speeding costs points.
pub fn warning_text(speed: f32, limit: f32) -> (String, Color) {
    let over = speed.abs() * 3.6 - limit;
    if over <= 0.0 {
        return (String::new(), AMBER);
    }
    let color = if is_speeding(speed, limit) {
        RED
    } else {
        AMBER
    };
    (format!("SPEED LIMIT {limit:.0}"), color)
}

/// Adds that the wheels slip to a warning, on the same line so that the panel keeps its height.
pub fn with_slip((text, color): (String, Color), slips: bool) -> (String, Color) {
    match (slips, text.is_empty()) {
        (false, _) => (text, color),
        (true, true) => (SLIP_TEXT.to_string(), AMBER),
        (true, false) => (format!("{text}   {SLIP_TEXT}"), color),
    }
}

/// Spells Norwegian letters the bundled font lacks in ASCII (e.g. "Jattavagen").
/// Leaves out "sentrum", which no other station needs to be told apart by.
fn ascii_name(name: &str) -> String {
    name.trim_end_matches(" sentrum")
        .chars()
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

/// Distance to the stopping mark, finer the closer it gets.
fn mark_text(d: f32) -> String {
    let a = d.abs();
    let amount = match a {
        _ if a >= 1000.0 => format!("{:.1} km", a / 1000.0),
        _ if a >= 100.0 => format!("{:.0} m", (a / 10.0).round() * 10.0),
        _ if a >= 10.0 => format!("{a:.0} m"),
        _ => format!("{a:.1} m"),
    };
    if d < 0.0 && a >= 0.05 {
        format!("PAST MARK {amount}")
    } else if a < 100.0 {
        format!("STOP IN {amount}")
    } else {
        amount
    }
}

/// Clock, next stop and platform side for the status panel.
pub fn service_text(service: &Service, train: &Train, time: TimeOfDay) -> String {
    let stop = service.stop();
    let name = ascii_name(&stop.name);
    let clock = format!("Time     {}", clock_text(time, service.clock));
    if service.phase != Phase::Running {
        return format!("{clock}\nAt       {name}");
    }
    let side = match (stop.both_sides, service.platform_side() > 0.0) {
        (true, _) => "BOTH SIDES",
        (_, true) => "RIGHT",
        (_, false) => "LEFT",
    };
    format!(
        "{clock}\nNext     {name} {}\nArrive   {}\nPlatform {side}",
        mark_text(service.distance_to_mark(train)),
        clock_text(time, stop.arrive),
    )
}

/// What the player should do now, shown large at the bottom. Empty when just driving.
pub fn prompt_text(
    service: &Service,
    train: &Train,
    conditions: Conditions,
    reverser: Reverser,
    wants_to_go: bool,
) -> (String, Color) {
    let info = |s: String| (s, Color::WHITE);
    let alert = |s: String| (s, AMBER);
    let stop = service.stop();
    if service.phase == Phase::Running
        && let Some((notice, _)) = service.notice
    {
        return match notice {
            Notice::WrongSide => alert(format!(
                "WRONG SIDE - platform is on the {}",
                if service.platform_side() > 0.0 {
                    "right"
                } else {
                    "left"
                }
            )),
            Notice::Missed(i) => (
                format!(
                    "MISSED {}   Backspace: last station",
                    ascii_name(&service.stops[i].name).to_uppercase()
                ),
                RED,
            ),
            Notice::BufferTouched => ("TOUCHED THE BUFFER STOP".to_string(), RED),
            Notice::PassedRed => ("PASSED A RED SIGNAL".to_string(), RED),
            Notice::Delayed => alert(format!(
                "DELAYED - arrive {}",
                clock_text(conditions.time, stop.arrive)
            )),
        };
    }
    let wrong_gear = reverser.direction() != service.leg.dir();
    let gear = match service.leg {
        Leg::Outbound => "FWD",
        Leg::Return => "REV",
    };
    match service.phase {
        Phase::Briefing => {
            let name = |i: usize| ascii_name(&service.stops[i].name).to_uppercase();
            let last = service.stops.len() - 1;
            let time = service.stops[last].arrive - service.stops[0].depart;
            info(format!(
                "< {} - {}, {:.0} min >   Left, Right: choose   Enter: start\nUp: {}   Down: {}   O: settings   Esc: quit",
                name(0),
                name(last),
                time / 60.0,
                conditions.time.label(),
                conditions.weather.label(),
            ))
        }
        Phase::Finished => info(String::new()),
        Phase::Failed => (
            "HIT THE BUFFER STOP   Backspace: last station   Shift+Backspace: restart".to_string(),
            RED,
        ),
        _ if service.holds_train() && wants_to_go => {
            alert("DOORS OPEN - traction locked".to_string())
        }
        Phase::Opening => info("DOORS OPENING".to_string()),
        Phase::Closing => info("DOORS CLOSING".to_string()),
        Phase::Boarding if service.at_terminus() => info("ARRIVED".to_string()),
        Phase::Boarding if wrong_gear => alert(format!(
            "BOARDING   Departs {}   Set the reverser to {gear} (R)",
            clock_text(conditions.time, stop.depart)
        )),
        Phase::Boarding if service.holding > 0 => info(format!(
            "BOARDING   Departs {}   {} getting on or off",
            clock_text(conditions.time, stop.depart),
            service.holding
        )),
        Phase::Boarding => info(format!(
            "BOARDING   Departs {}",
            clock_text(conditions.time, stop.depart)
        )),
        Phase::Ready => info("READY - press Q or E to close doors".to_string()),
        Phase::Running if train.speed != 0.0 => info(String::new()),
        Phase::Running => match service.alignment(train) {
            Alignment::Full if stop.both_sides => info("Press Q or E to open doors".to_string()),
            Alignment::Full if service.platform_side() > 0.0 => {
                info("Press E to open doors (right)".to_string())
            }
            Alignment::Full => info("Press Q to open doors (left)".to_string()),
            Alignment::Partly(d) => alert(format!(
                "NOT FULLY AT PLATFORM - {} {:.0} m",
                if d > 0.0 { "move forward" } else { "back up" },
                d.abs().ceil()
            )),
            Alignment::Away if wrong_gear && service.distance_to_mark(train) > 0.0 => {
                alert(format!("Set the reverser to {gear} (R)"))
            }
            Alignment::Away => info(String::new()),
        },
    }
}

/// "462 / 500 [***]" for some points.
fn points_text(points: u32, max: u32) -> String {
    let n = stars(points, max);
    format!("{points} / {max} [{}{}]", "*".repeat(n), "-".repeat(3 - n))
}

/// The best results so far of the run and the weather that are chosen.
fn best_text(service: &Service, conditions: Conditions, results: &BestResults) -> String {
    let max = most_points(service);
    let best = |leg| {
        results
            .get(service.section, leg, conditions.weather, max)
            .map_or("none yet".to_string(), |p| points_text(p, max))
    };
    format!(
        "Best: {}   Return: {}",
        best(Leg::Outbound),
        best(Leg::Return)
    )
}

fn outcome_text(outcome: Outcome) -> String {
    match outcome {
        Outcome::NewBest { was, saved } => format!(
            "NEW BEST{}{}",
            was.map_or(String::new(), |p| format!(", was {p}")),
            if saved { "" } else { " (not saved)" }
        ),
        Outcome::Kept(best) => format!("Best {best}"),
        Outcome::NotCounted => "Not counted: went back to a station".to_string(),
    }
}

/// Score table at the end of a leg.
pub fn results_text(service: &Service, outcome: Option<Outcome>) -> String {
    let mut out = format!(
        "{} - RUN COMPLETE\n\n{:<NAME_WIDTH$}{:>8}{:>10}{:>8}{:>8}{:>8}{:>9}{:>7}\n",
        ascii_name(&service.stop().name).to_uppercase(),
        "",
        "Stop",
        "Accuracy",
        "Smooth",
        "Late",
        "Time",
        "Penalty",
        "Total"
    );
    for r in &service.results {
        let name = ascii_name(&r.name);
        if r.missed {
            out += &format!("{name:<NAME_WIDTH$}{:>8}{:>50}\n", "MISSED", 0);
            continue;
        }
        let p = &r.points;
        out += &format!(
            "{name:<NAME_WIDTH$}{:>8}{:>10}{:>8}{:>8}{:>8}{:>9}{:>7}\n",
            format!("{:+.1} m", r.error_m),
            format!("{:.0}/40", p.accuracy),
            format!("{:.0}/30", p.smoothness),
            format!("{:.0} s", r.late.max(0.0)),
            format!("{:.0}/30", p.punctuality),
            format!("{:.0}", -p.penalty + 0.0),
            p.total(),
        );
    }
    let (points, max) = service.total();
    let outcome = outcome.map_or(String::new(), |o| format!("   {}", outcome_text(o)));
    out += &format!(
        "\nTOTAL {}{outcome}\n\nEnter: {} run   Backspace: last stop again\nShift+Backspace: whole run again   Esc: quit",
        points_text(points, max),
        match service.leg {
            Leg::Outbound => "return",
            Leg::Return => "outbound",
        }
    );
    out
}

#[derive(Component)]
pub enum ServiceText {
    Prompt,
    Results,
}

/// Prompt line and results panel; both are hidden while empty.
pub fn spawn_service_hud(mut commands: Commands) {
    let mut panel = |marker: ServiceText, node: Node, size: f32| {
        let movable = matches!(marker, ServiceText::Prompt);
        let mut row = commands.spawn(Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            ..node
        });
        if movable {
            row.insert(Movable::Prompt);
        }
        row.with_children(|row| {
            row.spawn((
                marker,
                Node {
                    padding: UiRect::axes(Val::Px(SERVICE_PADDING.x), Val::Px(SERVICE_PADDING.y)),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.7)),
                Visibility::Hidden,
                Text::new(""),
                TextFont::from_font_size(size),
                TextColor(Color::WHITE),
            ));
        });
    };
    let mut prompt = Node::default();
    place(&mut prompt, Movable::Prompt, false);
    panel(ServiceText::Prompt, prompt, 24.0);
    panel(
        ServiceText::Results,
        Node {
            bottom: Val::Px(RESULTS_BOTTOM),
            ..default()
        },
        RESULTS_FONT,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn update_service_hud(
    keys: Keyboard,
    service: Option<Res<Service>>,
    train: Res<Train>,
    controls: Res<Controls>,
    conditions: Res<Conditions>,
    best: Res<BestResults>,
    mut texts: Query<(&ServiceText, &mut Text, &mut TextColor, &mut Visibility)>,
    mut panel: Query<&mut Visibility, (With<DrivingPanel>, Without<ServiceText>)>,
) {
    let Some(service) = service else { return };
    for mut visibility in &mut panel {
        visibility.set_if_neq(if service.phase == Phase::Finished {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        });
    }
    let wants_to_go = keys.active(Action::ThrottleUp);
    for (kind, mut text, mut color, mut visibility) in &mut texts {
        let (new, tint) = match kind {
            ServiceText::Prompt if service.phase == Phase::Briefing => {
                let (text, tint) =
                    prompt_text(&service, &train, *conditions, controls.reverser(), false);
                let best = best_text(&service, *conditions, &best);
                (format!("{text}\n{best}"), tint)
            }
            ServiceText::Prompt => prompt_text(
                &service,
                &train,
                *conditions,
                controls.reverser(),
                wants_to_go,
            ),
            ServiceText::Results if service.phase == Phase::Finished => {
                (results_text(&service, best.outcome), Color::WHITE)
            }
            ServiceText::Results => (String::new(), Color::WHITE),
        };
        visibility.set_if_neq(if new.is_empty() {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        });
        text.set_if_neq(Text(new));
        color.set_if_neq(TextColor(tint));
    }
}

const SLIP_TEXT: &str = "WHEELS SLIP";
pub const BUFFER_STOP_TEXT: &str = "BUFFER STOP - use the reverser";

#[allow(clippy::too_many_arguments)]
pub fn update_hud(
    train: Res<Train>,
    track: Res<Track>,
    controls: Res<Controls>,
    rig: Res<CameraRig>,
    route: Option<Res<Route>>,
    service: Option<Res<Service>>,
    signals: Option<Res<Signals>>,
    (conditions, step): (Res<Conditions>, Res<Step>),
    mut status: Single<&mut Text, StatusFilter>,
    mut station: Single<&mut Text, (With<StationText>, Without<WarningText>)>,
    mut warning: Single<(&mut Text, &mut TextColor), With<WarningText>>,
) {
    let dir = if train.speed.abs() > 0.5 {
        train.speed.signum()
    } else if controls.reverser() == Reverser::Reverse {
        -1.0
    } else {
        1.0
    };
    status.0 = status_text(
        train.speed,
        train.gradient(&track) * dir,
        &controls,
        rig.view,
    );
    let limit = route.as_ref().and_then(|r| r.limit_at(&train));
    if let (Some(route), Some(limit)) = (&route, limit) {
        status.0 += "\n";
        status.0 += &limit_text(limit, route.next_limit(&train, dir));
    }
    if let (Some(service), Some(signals)) = (&service, &signals) {
        status.0 += "\n";
        status.0 += &signal_text(signals.ahead(service.leg, &train));
    }
    station.0 = if let Some(service) = &service {
        service_text(service, &train, conditions.time)
    } else {
        station_text(
            route
                .as_ref()
                .and_then(|r| r.next_station(train.leading_s(dir), dir))
                .map(|(st, d)| (st.name.as_str(), d)),
        )
    };

    let (text, color) = if at_buffer_stop(&track, train.head_s) {
        (BUFFER_STOP_TEXT.to_string(), RED)
    } else {
        let speeding = limit.map_or((String::new(), AMBER), |l| warning_text(train.speed, l));
        with_slip(speeding, step.slips)
    };
    let (warning_text_component, warning_color) = &mut *warning;
    warning_text_component.0 = text;
    warning_color.0 = color;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::test_util::{FAR_STATIONS, long_service};
    use crate::service::{Section, StopResult, score};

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
        let text = status_text(25.0, 0.0, &controls, CameraView::Chase);
        assert!(text.contains(" 90 km/h"), "{text}");
        assert!(text.contains("[######----]  60%"), "{text}");
        assert!(text.contains("FWD"), "{text}");
        assert!(text.contains("Camera   CHASE"), "{text}");
        assert!(status_text(0.5, 0.0, &controls, CameraView::Chase).contains(" 1.8 km/h"));
        // Reverse speed is shown as a positive number.
        assert!(status_text(-10.0, 0.0, &controls, CameraView::Chase).contains(" 36 km/h"));
    }

    #[test]
    fn slope_text_names_the_way_and_the_per_mille() {
        assert_eq!(slope_text(0.0081), "UP 8 o/oo");
        assert_eq!(slope_text(-0.0098), "DOWN 10 o/oo");
        assert_eq!(slope_text(0.001), "UP 1 o/oo");
        assert_eq!(slope_text(0.00099), "LEVEL");
        assert_eq!(slope_text(-0.00099), "LEVEL");
        let text = status_text(10.0, 0.008, &Controls::default(), CameraView::Chase);
        assert!(text.contains("\nSlope    UP 8 o/oo\n"), "{text}");
        assert!(text.is_ascii());
    }

    #[test]
    fn slope_is_seen_in_the_direction_of_travel() {
        use bevy::ecs::system::RunSystemOnce;
        let shown = |speed: f32| {
            let mut world = World::new();
            let dir = std::path::Path::new(crate::route::ASSET_DIR);
            world.insert_resource(crate::route::load_route(dir).unwrap().0);
            // On the climb towards Paradis.
            world.insert_resource(Train {
                head_s: 1300.0,
                speed,
            });
            world.init_resource::<Controls>();
            world.init_resource::<CameraRig>();
            world.init_resource::<Conditions>();
            world.init_resource::<Step>();
            world.run_system_once(spawn_hud).unwrap();
            world.run_system_once(update_hud).unwrap();
            let mut status = world.query_filtered::<&Text, With<StatusText>>();
            status.single(&world).unwrap().0.clone()
        };
        assert!(shown(10.0).contains("Slope    UP 8 o/oo"));
        assert!(shown(-10.0).contains("Slope    DOWN 8 o/oo"));
    }

    #[test]
    fn status_text_flags_emergency() {
        let controls = Controls {
            emergency: true,
            ..default()
        };
        assert!(status_text(10.0, 0.0, &controls, CameraView::Chase).contains("EMERGENCY"));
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
            let text = status_text(0.0, 0.0, &controls, view);
            assert!(text.contains(view.label()), "{text}");
        }
    }

    #[test]
    fn the_cab_leaves_to_the_desk_what_it_shows() {
        let text = status_text(20.0, 0.0, &Controls::default(), CameraView::Cab);
        assert_eq!(text, "Slope    LEVEL\nCamera   CAB");
    }

    #[test]
    fn texts_go_up_in_the_cab_and_back_down_after_it() {
        use bevy::prelude::*;
        let mut app = App::new();
        app.init_resource::<CameraRig>()
            .add_systems(Startup, (spawn_hud, spawn_service_hud))
            .add_systems(Update, arrange_hud);
        let nodes = |app: &mut App| {
            app.update();
            let world = app.world_mut();
            let mut texts = world.query::<(&Movable, &Node)>();
            let mut found: Vec<(Movable, Node)> =
                texts.iter(world).map(|(m, n)| (*m, n.clone())).collect();
            found.sort_by_key(|(m, _)| *m == Movable::Prompt);
            found
        };
        let before = nodes(&mut app);
        assert_eq!(before.len(), 2);
        assert!(before.iter().all(|(_, n)| n.top == Val::Auto));
        app.world_mut().resource_mut::<CameraRig>().cycle_view();
        assert!(nodes(&mut app).iter().all(|(_, n)| n.bottom == Val::Auto));
        app.world_mut().resource_mut::<CameraRig>().cycle_view();
        assert_eq!(nodes(&mut app), before);
    }

    #[test]
    fn key_hint_is_ascii_and_mentions_the_camera_key() {
        assert!(KEY_HINT.is_ascii() && CAB_KEY_HINT.is_ascii());
        assert!(KEY_HINT.contains("C camera"));
    }

    #[test]
    fn hud_text_is_ascii_only() {
        let controls = Controls::default();
        assert!(status_text(12.0, 0.0, &controls, CameraView::Chase).is_ascii());
        assert!(warning_text(30.0, 40.0).0.is_ascii());
        assert!(limit_text(40.0, Some((100.0, 380.0))).is_ascii());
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
    fn mark_text_gets_finer_near_the_mark() {
        assert_eq!(mark_text(1234.0), "1.2 km");
        assert_eq!(mark_text(847.0), "850 m");
        assert_eq!(mark_text(42.4), "STOP IN 42 m");
        assert_eq!(mark_text(3.42), "STOP IN 3.4 m");
        assert_eq!(mark_text(-3.42), "PAST MARK 3.4 m");
        assert_eq!(mark_text(-0.01), "STOP IN 0.0 m");
    }

    fn real_service(leg: Leg) -> Service {
        let dir = std::path::Path::new(crate::route::ASSET_DIR);
        let (_, route) = crate::route::load_route(dir).unwrap();
        Service::new(&route, Section::North, leg).unwrap()
    }

    #[test]
    fn prompts_cover_every_phase_and_are_ascii() {
        for leg in [Leg::Outbound, Leg::Return] {
            let mut s = real_service(leg);
            for at in 0..3 {
                s.at = at;
                let train = Train {
                    head_s: s.stop().head_s,
                    speed: 0.0,
                };
                for phase in [
                    Phase::Briefing,
                    Phase::Opening,
                    Phase::Boarding,
                    Phase::Ready,
                    Phase::Closing,
                    Phase::Running,
                    Phase::Failed,
                ] {
                    s.phase = phase;
                    let (text, _) = prompt_text(&s, &train, default(), Reverser::Forward, false);
                    assert!(!text.is_empty() && text.is_ascii(), "{phase:?}: {text}");
                    assert!(service_text(&s, &train, TimeOfDay::Dusk).is_ascii());
                }
            }
        }
        // Paradis: right on the way out, left on the way back.
        for (leg, key) in [(Leg::Outbound, "Press E"), (Leg::Return, "Press Q")] {
            let mut s = real_service(leg);
            (s.at, s.phase) = (1, Phase::Running);
            let mut train = Train {
                head_s: s.stop().head_s,
                speed: 0.0,
            };
            let prompt = |t: &Train| prompt_text(&s, t, default(), Reverser::Forward, false).0;
            assert!(prompt(&train).starts_with(key));
            train.head_s += 50.0 * leg.dir();
            assert!(
                prompt(&train).ends_with("back up 10 m"),
                "{}",
                prompt(&train)
            );
        }
    }

    #[test]
    fn results_table_lines_up() {
        let mut s = real_service(Leg::Outbound);
        s.at = 2;
        for (name, missed) in [("Jåttåvågen", true), ("Sandnes sentrum", false)] {
            s.results.push(crate::service::StopResult {
                name: name.into(),
                missed,
                error_m: -7.0,
                late: 20.0,
                points: if missed {
                    default()
                } else {
                    crate::service::score(-7.0, Some(1.0), 20.0, 5.0)
                },
            });
        }
        let text = results_text(&s, None);
        assert!(
            text.is_ascii() && text.contains("TOTAL 58 / 200 [---]"),
            "{text}"
        );
        let widths: Vec<usize> = text.lines().skip(2).take(3).map(str::len).collect();
        assert!(widths.iter().all(|w| *w == widths[0]), "{text}");
        for (outcome, wanted) in [
            (
                Outcome::NewBest {
                    was: Some(431),
                    saved: true,
                },
                "[---]   NEW BEST, was 431\n",
            ),
            (
                Outcome::NewBest {
                    was: None,
                    saved: false,
                },
                "[---]   NEW BEST (not saved)\n",
            ),
            (Outcome::Kept(480), "[---]   Best 480\n"),
            (
                Outcome::NotCounted,
                "[---]   Not counted: went back to a station\n",
            ),
        ] {
            let with = results_text(&s, Some(outcome));
            assert!(with.is_ascii() && with.contains(wanted), "{with}");
            // No higher and no wider than without it.
            assert_eq!(with.lines().count(), text.lines().count());
            assert!(with.lines().all(|l| l.len() <= widths[0]), "{with}");
        }
    }

    /// Width of a letter as a share of the font size: all are equally wide.
    const LETTER: f32 = 0.6;
    /// Height of a line as a share of the font size.
    const LINE: f32 = 1.2;
    /// The window as it starts (UI pixels).
    const WINDOW: Vec2 = Vec2::new(1280.0, 720.0);

    fn letters(text: &str) -> usize {
        text.lines().map(str::len).max().unwrap_or(0)
    }

    #[test]
    fn results_of_ten_stops_fit_in_the_window() {
        for leg in [Leg::Outbound, Leg::Return] {
            let mut s = long_service(Section::Full, leg);
            s.at = 10;
            for (i, stop) in s.stops[1..].iter().enumerate() {
                let missed = i == 3;
                // As wide as the numbers get.
                s.results.push(StopResult {
                    name: stop.name.clone(),
                    missed,
                    error_m: -64.9,
                    late: 1234.0,
                    points: if missed {
                        default()
                    } else {
                        score(0.0, Some(0.3), 0.0, 30.0)
                    },
                });
            }
            let was = Some(1000);
            let outcome = Outcome::NewBest { was, saved: false };
            for outcome in [None, Some(outcome), Some(Outcome::NotCounted)] {
                let text = results_text(&s, outcome);
                assert!(text.is_ascii(), "{text}");
                let rows: Vec<&str> = text.lines().skip(2).take(11).collect();
                assert!(rows.iter().all(|r| r.len() == rows[0].len()), "{text}");
                // Every name is whole, with a gap after it.
                for (row, stop) in rows[1..].iter().zip(&s.stops[1..]) {
                    let name = ascii_name(&stop.name);
                    assert!(row.starts_with(&format!("{name}  ")), "{row}");
                }
                assert_eq!(letters(&text), rows[0].len(), "{text}");
                let size = Vec2::new(
                    letters(&text) as f32 * LETTER,
                    text.lines().count() as f32 * LINE,
                ) * RESULTS_FONT
                    + 2.0 * SERVICE_PADDING;
                assert!(size.x < WINDOW.x - 32.0, "{size}");
                // Below the key hint of the cab view as well.
                let top = WINDOW.y - RESULTS_BOTTOM - size.y;
                assert!(top > CAB_PROMPT_TOP, "{size}");
            }
        }
    }

    #[test]
    fn new_stations_have_names_that_the_font_can_show() {
        let names = FAR_STATIONS.map(ascii_name);
        let want = ["Skeiane", "Ganddal", "Oksnavadporten", "Klepp", "Bryne"];
        assert_eq!(names, want);
        assert!(names.iter().all(|n| n.len() < NAME_WIDTH));
    }

    #[test]
    fn long_names_leave_room_for_the_prompt_in_the_cab() {
        // The panel begins 16 from the left and has 12 around its text, in letters of 22.
        let panel = |text: &str| 16.0 + 24.0 + letters(text) as f32 * LETTER * 22.0;
        for leg in [Leg::Outbound, Leg::Return] {
            let mut s = long_service(Section::Full, leg);
            s.phase = Phase::Running;
            for at in 1..=10 {
                s.at = at;
                let mark = s.stop().head_s;
                let missed = Some((Notice::Missed(at - 1), 1.0));
                for notice in [None, Some((Notice::WrongSide, 1.0)), missed] {
                    s.notice = notice;
                    // Short of, at and past the mark, and far away.
                    for off in [-1500.0, -64.0, 0.0, 64.0, 99.9, 150.0] {
                        let train = Train {
                            head_s: mark + off,
                            speed: 0.0,
                        };
                        let status = service_text(&s, &train, TimeOfDay::Day);
                        let prompt = prompt_text(&s, &train, default(), Reverser::Forward, false).0;
                        assert!(status.is_ascii() && prompt.is_ascii());
                        let wide = letters(&prompt) as f32 * LETTER * 24.0;
                        let left = WINDOW.x - 12.0 - 2.0 * SERVICE_PADDING.x - wide;
                        assert!(panel(&status) < left, "{status}\n{prompt}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_start_screen_names_every_run_and_its_length() {
        for (section, want) in [
            (Section::North, "< STAVANGER - MARIERO, 6 min >"),
            (Section::South, "< MARIERO - SANDNES, 10 min >"),
            (Section::Far, "< SANDNES - BRYNE, 16 min >"),
            (Section::Whole, "< STAVANGER - SANDNES, 16 min >"),
            (Section::Full, "< STAVANGER - BRYNE, 33 min >"),
        ] {
            let s = long_service(section, Leg::Outbound);
            let train = Train {
                head_s: s.stop().head_s,
                speed: 0.0,
            };
            let text = prompt_text(&s, &train, default(), Reverser::Forward, false).0;
            assert!(text.starts_with(want), "{text}");
            let best = best_text(&s, default(), &BestResults::sample(1000));
            let max = most_points(&s);
            let points = format!("{max} / {max} [***]");
            assert_eq!(best, format!("Best: {points}   Return: {points}"));
            let wide = letters(&text).max(letters(&best)) as f32 * LETTER * 24.0;
            assert!(wide + 2.0 * SERVICE_PADDING.x < WINDOW.x, "{text}");
        }
    }

    #[test]
    fn the_driving_panel_makes_room_for_the_results() {
        use bevy::ecs::system::RunSystemOnce;
        let mut world = World::new();
        world.insert_resource(real_service(Leg::Outbound));
        world.insert_resource(Train {
            head_s: 130.5,
            speed: 0.0,
        });
        world.init_resource::<Controls>();
        world.init_resource::<ButtonInput<KeyCode>>();
        world.init_resource::<BestResults>();
        world.init_resource::<Conditions>();
        world.run_system_once(spawn_hud).unwrap();
        world.run_system_once(spawn_service_hud).unwrap();
        for (phase, want) in [
            (Phase::Finished, Visibility::Hidden),
            (Phase::Boarding, Visibility::Inherited),
            (Phase::Failed, Visibility::Inherited),
        ] {
            world.resource_mut::<Service>().phase = phase;
            world.run_system_once(update_service_hud).unwrap();
            let mut panel = world.query_filtered::<&Visibility, With<DrivingPanel>>();
            assert_eq!(*panel.single(&world).unwrap(), want, "{phase:?}");
        }
    }

    #[test]
    fn hud_systems_run_together() {
        use bevy::ecs::system::RunSystemOnce;
        let mut world = World::new();
        let dir = std::path::Path::new(crate::route::ASSET_DIR);
        let (track, route) = crate::route::load_route(dir).unwrap();
        world.insert_resource(real_service(Leg::Outbound));
        world.insert_resource(route);
        world.insert_resource(track);
        world.insert_resource(Train {
            head_s: 130.5,
            speed: 0.0,
        });
        world.init_resource::<Controls>();
        world.init_resource::<CameraRig>();
        world.init_resource::<ButtonInput<KeyCode>>();
        world.init_resource::<Signals>();
        world.insert_resource(BestResults::sample(150));
        world.init_resource::<Conditions>();
        world.init_resource::<Step>();
        world.run_system_once(spawn_hud).unwrap();
        world.run_system_once(spawn_service_hud).unwrap();
        world.run_system_once(update_hud).unwrap();
        world.run_system_once(update_service_hud).unwrap();
        let shown: Vec<String> = world
            .query::<(&ServiceText, &Text)>()
            .iter(&world)
            .map(|(_, t)| t.0.clone())
            .collect();
        assert!(shown.contains(
            &"< STAVANGER - MARIERO, 5 min >   Left, Right: choose   Enter: start\nUp: DAY   Down: CLEAR   O: settings   Esc: quit\nBest: 150 / 200 [**-]   Return: 150 / 200 [**-]"
                .to_string()
        ));
    }

    #[test]
    fn warning_text_levels() {
        let at = |kmh: f32| warning_text(kmh / 3.6, 40.0);
        assert!(at(39.9).0.is_empty());
        assert_eq!(at(41.0), ("SPEED LIMIT 40".to_string(), AMBER));
        assert_eq!(at(44.9).1, AMBER);
        assert_eq!(at(45.1), ("SPEED LIMIT 40".to_string(), RED));
        assert_eq!(at(-45.1).1, RED);
    }

    #[test]
    fn slipping_is_shown_beside_a_speed_warning() {
        let none = || (String::new(), AMBER);
        assert_eq!(with_slip(none(), false), none());
        assert_eq!(with_slip(none(), true), ("WHEELS SLIP".to_string(), AMBER));
        let fast = warning_text(30.0, 100.0);
        assert_eq!(with_slip(fast.clone(), false), fast);
        let (text, color) = with_slip(fast, true);
        assert_eq!(text, "SPEED LIMIT 100   WHEELS SLIP");
        assert_eq!(color, RED);
        // No wider than the panel gets with a coming limit.
        assert!(text.len() < limit_text(100.0, Some((100.0, 900.0))).len());
    }

    #[test]
    fn signal_text_names_what_to_expect() {
        let text = |aspect, d| signal_text(Some((aspect, d)));
        assert_eq!(signal_text(None), "Signal");
        assert_eq!(
            text(DistantAspect::ExpectStop, 641.0),
            "Signal   EXPECT STOP 640 m"
        );
        assert_eq!(
            text(DistantAspect::ExpectReduced, 41.7),
            "Signal   EXPECT REDUCED SPEED 42 m"
        );
        assert_eq!(text(DistantAspect::ExpectGo, 0.0), "Signal   EXPECT GO 0 m");
    }

    #[test]
    fn signal_notices_are_shown_under_way() {
        let mut s = real_service(Leg::Outbound);
        (s.at, s.phase) = (2, Phase::Running);
        let train = Train {
            head_s: 2000.0,
            speed: 20.0,
        };
        s.stops[2].arrive += 50.0;
        s.notice = Some((Notice::Delayed, 1.0));
        let prompt = |s: &Service| prompt_text(s, &train, default(), Reverser::Forward, false);
        assert_eq!(prompt(&s).0, "DELAYED - arrive 12:06:05");
        s.notice = Some((Notice::PassedRed, 1.0));
        assert_eq!(prompt(&s), ("PASSED A RED SIGNAL".to_string(), RED));
    }

    #[test]
    fn limit_text_shows_the_next_limit() {
        assert_eq!(limit_text(100.0, None), "Limit    100 km/h");
        assert_eq!(
            limit_text(40.0, Some((100.0, 381.0))),
            "Limit    40 km/h  (100 in 380 m)"
        );
        assert_eq!(
            limit_text(100.0, Some((40.0, 41.7))),
            "Limit    100 km/h  (40 in 42 m)"
        );
    }
}
