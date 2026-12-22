//! How finely and how far the sun's shadows are drawn. The sun itself is set up elsewhere.
//!
//! Bevy's own biases and its Gaussian filter are kept on purpose: less normal bias draws
//! stripes on slopes in the low sun, and the other filters are coarser or need TAA.
//!
//! If frames take too long, lower `REACH` first (fewer things to draw), then `MAP_SIZE`.

use bevy::light::{CascadeShadowConfig, CascadeShadowConfigBuilder, DirectionalLightShadowMap};
use bevy::prelude::*;

use crate::camera::{self, CameraRig, CameraView};

/// Side of each of the shadow maps in pixels, a power of two.
const MAP_SIZE: usize = 4096;
/// Number of shadow maps, each covering a longer stretch than the one before.
const MAPS: usize = 4;
/// Shadows end this far from the camera (m). There is no fade, so it has to be far enough
/// for the end to go unnoticed.
const REACH: f32 = 500.0;
/// How far the finest shadow map reaches (m).
const NEAR_OUTSIDE: f32 = 12.0;
/// The same in the cab, where the levers and the desk are within arm's length.
const NEAR_CAB: f32 = 4.0;

pub fn plugin(app: &mut App) {
    app.insert_resource(DirectionalLightShadowMap { size: MAP_SIZE })
        .add_systems(Update, fit_to_view.after(camera::read_camera_input));
}

fn cascades(view: CameraView) -> CascadeShadowConfig {
    CascadeShadowConfigBuilder {
        num_cascades: MAPS,
        first_cascade_far_bound: match view {
            CameraView::Cab => NEAR_CAB,
            _ => NEAR_OUTSIDE,
        },
        maximum_distance: REACH,
        ..default()
    }
    .build()
}

/// Divides the shadow maps anew when the view changes, which is a cut in the picture anyway.
fn fit_to_view(
    rig: Res<CameraRig>,
    mut fitted: Local<Option<CameraView>>,
    mut suns: Query<&mut CascadeShadowConfig, With<DirectionalLight>>,
) {
    if *fitted == Some(rig.view) {
        return;
    }
    for mut config in &mut suns {
        *config = cascades(rig.view);
        *fitted = Some(rig.view);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_size_is_a_power_of_two() {
        // Otherwise shadows would crawl while the train moves.
        assert!(MAP_SIZE.is_power_of_two());
    }

    #[test]
    fn shadow_maps_follow_the_view() {
        let mut app = App::new();
        app.init_resource::<CameraRig>()
            .add_systems(Update, fit_to_view);
        let sun = app.world_mut().spawn(DirectionalLight::default()).id();
        for _ in 0..4 {
            app.update();
            let view = app.world().resource::<CameraRig>().view;
            let bounds = &app.world().get::<CascadeShadowConfig>(sun).unwrap().bounds;
            let near = if view == CameraView::Cab {
                NEAR_CAB
            } else {
                NEAR_OUTSIDE
            };
            assert_eq!(bounds.len(), MAPS);
            assert!((bounds[0] - near).abs() < 1e-3, "{view:?}: {bounds:?}");
            assert!((bounds[MAPS - 1] - REACH).abs() < 0.1, "{bounds:?}");
            app.world_mut().resource_mut::<CameraRig>().cycle_view();
        }
    }
}
