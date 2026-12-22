//! The other train: it shuttles on the second track, opposite to the player's. See
//! `docs/plan-oncoming-train.md`.

use bevy::prelude::*;

use crate::route::Route;
use crate::track::Track;
use crate::train::train_length;

/// Where the other train is. Missing when the route has no second track.
///
/// Distances are along [`Route::second_track`], which has its own zero. The locomotive is
/// always at the Stavanger end, so the train reaches from `front_s` to `front_s` plus
/// [`train_length`], whichever way it goes.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct Oncoming {
    /// Front of the locomotive: the end of the train nearest to Stavanger (m).
    pub front_s: f32,
    /// Along increasing distance (m/s): negative towards Stavanger.
    pub speed: f32,
}

impl Oncoming {
    /// The end of the train nearest to Mariero (m).
    pub fn tail_s(&self) -> f32 {
        self.front_s + train_length()
    }

    /// Velocity in the world at the place `s` on its track.
    pub fn velocity(&self, track: &Track, s: f32) -> Vec3 {
        track.tangent(s) * self.speed
    }

    /// The place on the train nearest to `p`, as a distance along its track.
    pub fn nearest_s(&self, track: &Track, p: Vec3) -> f32 {
        track.nearest(p).0.clamp(self.front_s, self.tail_s())
    }
}

/// The track the other train runs on, if there is one.
pub fn track(route: &Route) -> Option<&Track> {
    route.second_track.as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_place_is_on_the_train() {
        let track = Track::open_line(&[Vec3::ZERO, Vec3::Z * -200.0, Vec3::Z * -600.0]);
        let train = Oncoming {
            front_s: 200.0,
            speed: -20.0,
        };
        for (z, s) in [(-50.0, 200.0), (-250.0, 250.0), (-500.0, train.tail_s())] {
            let at = train.nearest_s(&track, Vec3::new(4.5, 2.0, z));
            assert!((at - s).abs() < 0.5, "{at} for {z}");
        }
        let v = train.velocity(&track, 200.0);
        assert!(v.distance(Vec3::Z * 20.0) < 0.1, "{v}");
    }
}
