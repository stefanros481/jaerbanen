//! Development aid: render one frame to a PNG and exit, for checking scenery without
//! screen-capturing the desktop. Inactive unless `TRAIN_SIM_SHOT` is set:
//!
//! `TRAIN_SIM_SHOT=out.png TRAIN_SIM_HEAD_S=1300 TRAIN_SIM_VIEW=trackside cargo run --release`
//!
//! `TRAIN_SIM_STATE` picks the moment of the service: `running` (the default when a position
//! is given), `doors` (boarding at Paradis) or `summary` (sample results at Mariero).

use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};

use crate::camera::{CameraRig, CameraView};
use crate::controls;
use crate::service::{Phase, Service, StopResult, score};
use crate::train::Train;

/// Frames to let the scene settle (assets uploaded, camera caught up) before capturing.
const SETTLE_FRAMES: u32 = 120;
const EXIT_AFTER: u32 = 30;

#[derive(Resource)]
struct ShotRequest {
    path: String,
    head_s: Option<f32>,
    view: Option<CameraView>,
    state: Option<String>,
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

/// Adds the screenshot system when `TRAIN_SIM_SHOT` is set.
pub fn plugin(app: &mut App) {
    let Ok(path) = std::env::var("TRAIN_SIM_SHOT") else {
        return;
    };
    let env = |k: &str| std::env::var(k).ok();
    app.insert_resource(ShotRequest {
        path,
        head_s: env("TRAIN_SIM_HEAD_S").and_then(|v| v.parse().ok()),
        view: env("TRAIN_SIM_VIEW").and_then(|v| parse_view(&v)),
        state: env("TRAIN_SIM_STATE"),
        frame: 0,
    })
    .add_systems(Update, take_shot.before(controls::read_keyboard));
}

/// Puts the service and the train in the requested situation.
fn set_scene(state: &str, service: &mut Service, train: &mut Train) {
    let (at, phase, doors) = match state {
        "doors" => (1, Phase::Boarding, 1.0),
        "summary" => (2, Phase::Finished, 1.0),
        _ => {
            let ahead = |s: &crate::service::StopPoint| s.head_s > train.head_s;
            let at = service.stops.iter().position(ahead).unwrap_or(2);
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
        for (i, error_m, decel, late) in [(1, 1.5, 0.2, 4.0), (2, -7.0, 1.0, 20.0)] {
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

fn take_shot(
    mut commands: Commands,
    mut req: ResMut<ShotRequest>,
    mut train: ResMut<Train>,
    mut rig: ResMut<CameraRig>,
    service: Option<ResMut<Service>>,
    mut exit: MessageWriter<AppExit>,
    camera: Single<&Transform, With<Camera3d>>,
) {
    req.frame += 1;
    if req.frame == 1 {
        if let Some(s) = req.head_s {
            train.head_s = s;
        }
        let state = req.state.as_deref().or(req.head_s.map(|_| "running"));
        if let (Some(state), Some(mut service)) = (state, service) {
            set_scene(state, &mut service, &mut train);
        }
        if let Some(view) = req.view {
            while rig.view != view {
                rig.cycle_view();
            }
        }
    }
    if req.frame == SETTLE_FRAMES {
        info!(
            "devshot: head_s {:.1}, camera at {:.1} looking {:.2}",
            train.head_s,
            camera.translation,
            camera.forward().as_vec3()
        );
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(req.path.clone()));
    }
    if req.frame == SETTLE_FRAMES + EXIT_AFTER {
        exit.write(AppExit::Success);
    }
}
