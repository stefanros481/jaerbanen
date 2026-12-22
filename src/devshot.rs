//! Development aid: render one frame to a PNG and exit, for checking scenery without
//! screen-capturing the desktop. Inactive unless `TRAIN_SIM_SHOT` is set:
//!
//! `TRAIN_SIM_SHOT=out.png TRAIN_SIM_HEAD_S=1300 TRAIN_SIM_VIEW=trackside cargo run --release`

use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};

use crate::camera::{CameraRig, CameraView};
use crate::train::Train;

/// Frames to let the scene settle (assets uploaded, camera caught up) before capturing.
const SETTLE_FRAMES: u32 = 120;
const EXIT_AFTER: u32 = 30;

#[derive(Resource)]
struct ShotRequest {
    path: String,
    head_s: Option<f32>,
    view: Option<CameraView>,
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
        frame: 0,
    })
    .add_systems(Update, take_shot);
}

fn take_shot(
    mut commands: Commands,
    mut req: ResMut<ShotRequest>,
    mut train: ResMut<Train>,
    mut rig: ResMut<CameraRig>,
    mut exit: MessageWriter<AppExit>,
    camera: Single<&Transform, With<Camera3d>>,
) {
    req.frame += 1;
    if req.frame == 1 {
        if let Some(s) = req.head_s {
            train.head_s = s;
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
