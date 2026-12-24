//! Development aid: render one frame to a PNG and exit, for checking scenery without
//! screen-capturing the desktop. Inactive unless `TRAIN_SIM_SHOT` is set:
//!
//! `TRAIN_SIM_SHOT=out.png TRAIN_SIM_HEAD_S=1300 TRAIN_SIM_VIEW=trackside cargo run --release`
//!
//! `TRAIN_SIM_RUN` chooses the run: `north`, `south`, `far` (Sandnes - Bryne), `whole` (Stavanger -
//! Sandnes, the default) or `full` (Stavanger - Bryne).
//! `TRAIN_SIM_STATE` picks the moment of the service: `running` (the default when a position
//! is given), `doors` (boarding at the second station) or `summary` (sample results at the end).
//! `TRAIN_SIM_BOARDING` lets this many seconds of boarding pass at once when the doors are open;
//! `TRAIN_SIM_OFFSET` stops the train this far past the mark (m).
//! `TRAIN_SIM_SITUATION` puts a signal against the train: `clear` (the default), `approach`
//! or `held`. `TRAIN_SIM_SPEED` gives the train a speed to start with, in km/h.
//! `TRAIN_SIM_LOOK=30,-10` turns the driver's head (degrees right, up) in the cab view;
//! `TRAIN_SIM_THROTTLE` and `TRAIN_SIM_BRAKE` hold the levers (0 to 1), and
//! `TRAIN_SIM_EMERGENCY=1` the emergency brake.
//! `TRAIN_SIM_LEG=return` looks the way the return leg goes, from the last carriage; the head
//! position is still that of the locomotive.
//! `TRAIN_SIM_ONCOMING_S` puts the other train where its leading end is beside this distance
//! along our line, going the way it does on that leg, and keeps it there; at most as far as
//! where its track joins ours after Skeiane. Otherwise it is where the clock of the service puts
//! it.
//! `TRAIN_SIM_ASPECT` (`stop`, `reduced`, `go` or `dark`) makes all signals show this, with
//! the matching distant aspect; flashing lamps stay lit.
//!
//! `TRAIN_SIM_TIME` (`day`, `dusk`, `night`) and `TRAIN_SIM_WEATHER` (`clear`, `rain`, `fog`)
//! set the conditions.
//!
//! `TRAIN_SIM_QUALITY=fast` draws the picture as that setting does.
//!
//! `TRAIN_SIM_WIPERS` (`off`, `slow`, `fast`) switches the wiper on the windscreen.
//!
//! `TRAIN_SIM_STATE=start` shows the choice of run before the start, and `paused` a pause under
//! way; `settings` and `paused-settings` open the settings there. `TRAIN_SIM_BEST=431` makes this the best result of every run; none is read or saved.
//!
//! `TRAIN_SIM_BENCH=1` with the settings above takes no picture, but prints how long the game
//! took to start and the mean time per frame without a frame limit.
//!
//! `TRAIN_SIM_SIZE=2880x1864` sets the size of the picture in pixels.

use std::time::{Duration, Instant};

use bevy::app::{AppExit, PluginGroupBuilder, ScheduleRunnerPlugin};
use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk};
use bevy::window::ExitCondition;
use bevy::winit::WinitPlugin;

use crate::best::BestResults;
use crate::camera::{CameraRig, CameraView};
use crate::conditions::Conditions;
use crate::controls::{self, Controls};
use crate::oncoming::{self, Pinned};
use crate::passengers::Ahead;
use crate::pause::Paused;
use crate::route::Route;
use crate::service::{Leg, Phase, Section, Service, StopResult, score};
use crate::settings::{Menu, Picture, Settings};
use crate::signal_masts::ForcedAspect;
use crate::signals::{DistantAspect, MainAspect, Signals, Situation, varying};
use crate::track::Track;
use crate::train::Train;
use crate::wipers::{Setting, Wipers};

/// Frames to let the scene settle (assets uploaded, camera caught up) before capturing.
const SETTLE_FRAMES: u32 = 120;
/// Gives up if there is no picture this many frames after it was asked for.
const GIVE_UP_AFTER: u32 = 1800;
/// Frames that are timed with `TRAIN_SIM_BENCH`.
const BENCH_FRAMES: u32 = 600;
/// Picture size in pixels, at two pixels per UI unit, unless `TRAIN_SIM_SIZE` is set.
const SIZE: (u32, u32) = (2560, 1440);

#[derive(Resource)]
struct ShotRequest {
    path: String,
    head_s: Option<f32>,
    view: Option<CameraView>,
    state: Option<String>,
    situation: Option<Situation>,
    speed: Option<f32>,
    leg: Leg,
    oncoming_s: Option<f32>,
    offset: f32,
    look: Option<(f32, f32)>,
    throttle: Option<f32>,
    brake: Option<f32>,
    emergency: bool,
    size: (u32, u32),
    target: RenderTarget,
    frame: u32,
}

fn parse_view(s: &str) -> Option<CameraView> {
    match s.to_ascii_lowercase().as_str() {
        "chase" => Some(CameraView::Chase),
        "cab" => Some(CameraView::Cab),
        "trackside" => Some(CameraView::Trackside),
        "orbit" => Some(CameraView::Orbit),
        _ => None,
    }
}

/// The game starts with the outbound leg, so the situation concerns its varying signal.
fn parse_situation(s: &str) -> Option<Situation> {
    let signal = varying(Leg::Outbound)[0];
    match s.to_ascii_lowercase().as_str() {
        "clear" => Some(Situation::Clear),
        "approach" => Some(Situation::OpensOnApproach(signal)),
        "held" => Some(Situation::Held(signal)),
        _ => None,
    }
}

fn parse_section(s: &str) -> Option<Section> {
    match s.to_ascii_lowercase().as_str() {
        "north" => Some(Section::North),
        "south" => Some(Section::South),
        "whole" => Some(Section::Whole),
        "far" => Some(Section::Far),
        "full" => Some(Section::Full),
        _ => None,
    }
}

fn parse_aspect(s: &str) -> Option<ForcedAspect> {
    let (main, distant) = match s.to_ascii_lowercase().as_str() {
        "stop" => (MainAspect::Stop, DistantAspect::ExpectStop),
        "reduced" => (MainAspect::Reduced, DistantAspect::ExpectReduced),
        "go" => (MainAspect::Go, DistantAspect::ExpectGo),
        "dark" => (MainAspect::Dark, DistantAspect::Dark),
        _ => return None,
    };
    Some(ForcedAspect { main, distant })
}

fn parse_size(s: &str) -> Option<(u32, u32)> {
    let (width, height) = s.split_once('x')?;
    let size = (width.trim().parse().ok()?, height.trim().parse().ok()?);
    (size.0 > 0 && size.1 > 0).then_some(size)
}

fn benchmark() -> bool {
    std::env::var_os("TRAIN_SIM_BENCH").is_some()
}

/// Prints the times of a start and of a frame, then ends the game.
fn time_frames(
    mut frame: Local<u32>,
    mut times: Local<Option<(Duration, Instant)>>,
    time: Res<Time<Real>>,
    mut exit: MessageWriter<AppExit>,
) {
    *frame += 1;
    if *frame == 1 {
        *times = Some((time.startup().elapsed(), Instant::now()));
    }
    let Some((start, since)) = &mut *times else {
        return;
    };
    if *frame == SETTLE_FRAMES {
        *since = Instant::now();
    }
    if *frame == SETTLE_FRAMES + BENCH_FRAMES {
        let ms = since.elapsed().as_secs_f32() * 1000.0 / BENCH_FRAMES as f32;
        println!("start {:.2} s, frame {ms:.2} ms", start.as_secs_f32());
        exit.write(AppExit::Success);
    }
}

/// True when the game only runs to take a screenshot.
pub fn requested() -> bool {
    std::env::var_os("TRAIN_SIM_SHOT").is_some() || benchmark()
}

/// Bevy's default plugins with the game window, or without any window for a screenshot:
/// nothing is drawn while macOS cannot show the window, e.g. with the screen locked.
pub fn default_plugins(window: Window) -> PluginGroupBuilder {
    if !requested() {
        return DefaultPlugins.set(WindowPlugin {
            primary_window: Some(window),
            ..default()
        });
    }
    DefaultPlugins
        .set(WindowPlugin {
            primary_window: None,
            exit_condition: ExitCondition::DontExit,
            ..default()
        })
        .disable::<WinitPlugin>()
        .add(ScheduleRunnerPlugin::run_loop(if benchmark() {
            Duration::ZERO
        } else {
            Duration::from_secs_f32(1.0 / 60.0)
        }))
}

/// Adds the screenshot system when `TRAIN_SIM_SHOT` is set, or the measurement.
pub fn plugin(app: &mut App) {
    if !requested() {
        return;
    }
    let path = std::env::var("TRAIN_SIM_SHOT").unwrap_or_default();
    if benchmark() {
        app.add_systems(Last, time_frames);
    }
    let env = |k: &str| std::env::var(k).ok();
    if let Some(aspect) = env("TRAIN_SIM_ASPECT").and_then(|v| parse_aspect(&v)) {
        app.insert_resource(aspect);
    }
    if let Some(time) = env("TRAIN_SIM_BOARDING").and_then(|v| v.parse().ok()) {
        app.insert_resource(Ahead(time));
    }
    app.insert_resource(Conditions::parse(
        env("TRAIN_SIM_TIME").as_deref(),
        env("TRAIN_SIM_WEATHER").as_deref(),
    ));
    if let Some(setting) = env("TRAIN_SIM_WIPERS").and_then(|v| Setting::parse(&v)) {
        app.insert_resource(Wipers::switched(setting));
    }
    let picture = match env("TRAIN_SIM_QUALITY").as_deref() {
        Some("fast") => Picture::Fast,
        _ => Picture::default(),
    };
    let section = env("TRAIN_SIM_RUN").and_then(|v| parse_section(&v));
    app.insert_resource(Settings::for_shot(picture, section.unwrap_or_default()));
    if let Some(points) = env("TRAIN_SIM_BEST").and_then(|v| v.parse().ok()) {
        app.insert_resource(BestResults::sample(points));
    }
    app.insert_resource(ShotRequest {
        path,
        head_s: env("TRAIN_SIM_HEAD_S").and_then(|v| v.parse().ok()),
        view: env("TRAIN_SIM_VIEW").and_then(|v| parse_view(&v)),
        state: env("TRAIN_SIM_STATE"),
        situation: env("TRAIN_SIM_SITUATION").and_then(|v| parse_situation(&v)),
        speed: env("TRAIN_SIM_SPEED").and_then(|v| v.parse().ok()),
        leg: match env("TRAIN_SIM_LEG").as_deref() {
            Some("return") => Leg::Return,
            _ => Leg::Outbound,
        },
        oncoming_s: env("TRAIN_SIM_ONCOMING_S").and_then(|v| v.parse().ok()),
        offset: (env("TRAIN_SIM_OFFSET").and_then(|v| v.parse().ok())).unwrap_or(0.0),
        look: env("TRAIN_SIM_LOOK").and_then(|v| {
            let (yaw, pitch) = v.split_once(',')?;
            Some((yaw.trim().parse().ok()?, pitch.trim().parse().ok()?))
        }),
        throttle: env("TRAIN_SIM_THROTTLE").and_then(|v| v.parse().ok()),
        brake: env("TRAIN_SIM_BRAKE").and_then(|v| v.parse().ok()),
        emergency: env("TRAIN_SIM_EMERGENCY").is_some(),
        size: (env("TRAIN_SIM_SIZE").and_then(|v| parse_size(&v))).unwrap_or(SIZE),
        target: RenderTarget::default(),
        frame: 0,
    })
    .add_systems(Update, take_shot.before(controls::read_keyboard));
}

/// Puts the service and the train in the requested situation.
fn set_scene(state: &str, service: &mut Service, train: &mut Train) {
    if matches!(state, "start" | "settings") {
        return;
    }
    let (at, phase, doors) = match state {
        "doors" => (1, Phase::Boarding, 1.0),
        "summary" => (service.stops.len() - 1, Phase::Finished, 1.0),
        _ => {
            let ahead = |s: &crate::service::StopPoint| s.head_s > train.head_s;
            let at = service
                .stops
                .iter()
                .position(ahead)
                .unwrap_or(service.stops.len() - 1);
            (at.max(1), Phase::Running, 0.0)
        }
    };
    (service.at, service.phase, service.doors) = (at, phase, doors);
    service.clock = service.stop().arrive;
    service.door_side = service.stop().platform.side;
    if phase != Phase::Running {
        train.head_s = service.stop().head_s;
    }
    if phase == Phase::Finished {
        for i in 1..service.stops.len() {
            let (error_m, decel, late) = [(1.5, 0.2, 4.0), (-7.0, 1.0, 20.0)][(i + 1) % 2];
            service.results.push(StopResult {
                name: service.stops[i].name.clone(),
                missed: false,
                error_m,
                late,
                points: score(error_m, Some(decel), late, 0.0),
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn take_shot(
    mut commands: Commands,
    mut req: ResMut<ShotRequest>,
    mut train: ResMut<Train>,
    mut rig: ResMut<CameraRig>,
    mut controls: ResMut<Controls>,
    service: Option<ResMut<Service>>,
    mut signals: ResMut<Signals>,
    mut exit: MessageWriter<AppExit>,
    camera: Single<(Entity, &Transform), With<Camera3d>>,
    mut images: ResMut<Assets<Image>>,
    (track, route): (Res<Track>, Option<Res<Route>>),
) {
    let (camera_id, camera) = *camera;
    req.frame += 1;
    if req.frame == 1 {
        let format = TextureFormat::Rgba8UnormSrgb;
        let handle = images.add(Image::new_target_texture(
            req.size.0, req.size.1, format, None,
        ));
        req.target = RenderTarget::Image(ImageRenderTarget {
            handle,
            scale_factor: 2.0,
        });
        commands
            .entity(camera_id)
            .insert((req.target.clone(), IsDefaultUiCamera));
        if let Some(s) = req.head_s {
            train.head_s = s;
        }
        let state = req.state.as_deref().or(req.head_s.map(|_| "running"));
        if let (Some(state), Some(mut service)) = (state, service) {
            set_scene(state, &mut service, &mut train);
            train.head_s += req.offset;
        }
        if let Some(situation) = req.situation {
            *signals = Signals::new(situation);
        }
        if let Some(kmh) = req.speed {
            train.speed = kmh / 3.6;
        }
        if req.leg == Leg::Return {
            // Forward, neutral, reverse: the camera looks the way the reverser points.
            controls.reverser_index = 2;
        }
        let second = route.as_ref().and_then(|r| oncoming::track(r));
        if let (Some(s), Some(second)) = (req.oncoming_s, second) {
            commands.insert_resource(Pinned::new(second, &track, s, req.leg));
        }
        if let Some(view) = req.view {
            while rig.view != view {
                rig.cycle_view();
            }
        }
    }
    // Held like keys and mouse, as they would spring back.
    if let Some((yaw, pitch)) = req.look {
        rig.look(yaw.to_radians(), pitch.to_radians());
    }
    controls.throttle = req.throttle.unwrap_or(controls.throttle);
    controls.brake = req.brake.unwrap_or(controls.brake);
    controls.emergency |= req.emergency;
    if benchmark() {
        return;
    }
    let state = req.state.as_deref().unwrap_or_default();
    if req.frame == SETTLE_FRAMES - 5 && state.starts_with("paused") {
        commands.insert_resource(Paused(true));
    }
    if req.frame == SETTLE_FRAMES - 5 && state.ends_with("settings") {
        commands.insert_resource(Menu::opened());
    }
    if req.frame == SETTLE_FRAMES {
        info!(
            "devshot: head_s {:.1}, camera at {:.1} looking {:.2}",
            train.head_s,
            camera.translation,
            camera.forward().as_vec3()
        );
        // `Screenshot::image` would assume a scale factor of 1 and so miss this target.
        commands
            .spawn(Screenshot(req.target.clone()))
            .observe(save_to_disk(req.path.clone()))
            .observe(
                |_: On<ScreenshotCaptured>, mut exit: MessageWriter<AppExit>| {
                    exit.write(AppExit::Success);
                },
            );
    }
    if req.frame == SETTLE_FRAMES + GIVE_UP_AFTER {
        error!("devshot: no picture");
        exit.write(AppExit::error());
    }
}
