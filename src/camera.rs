//! Camera system: chase, cab, trackside fly-by and free orbit views (C cycles them).
//! Pose maths is pure and unit tested; the Bevy systems only read input and apply it.

use std::f32::consts::{FRAC_PI_2, PI};

use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;

use crate::cab;
use crate::controls::Controls;
use crate::input::{Action, Keyboard};
use crate::physics::Reverser;
use crate::route::Route;
use crate::scenery::{Obstacles, Skyline};
use crate::settings::Settings;
use crate::terrain::Terrain;
use crate::track::Track;
use crate::track_mesh::RAIL_TOP;
use crate::train::{Train, consist_vehicles, vehicle_pose};

// Chase view (anchor-local: +X right, +Y up, forward = -Z).
const CHASE_HEIGHT: f32 = 9.0;
const CHASE_BACK: f32 = 30.0;
const CHASE_HEIGHT_PER_MS: f32 = 0.12;
const CHASE_BACK_PER_MS: f32 = 0.15;
const CHASE_TARGET: Vec3 = Vec3::new(0.0, 2.5, -30.0);
const CHASE_ZOOM_RANGE: (f32, f32) = (0.5, 2.5);
const CHASE_PITCH_RANGE: (f32, f32) = (-5.0 * PI / 180.0, 70.0 * PI / 180.0);
// Cab view.
const CAB_DOWN_TILT: f32 = 5.0 * PI / 180.0;
const CAB_YAW_LIMIT: f32 = FRAC_PI_2;
const CAB_PITCH_LIMIT: f32 = 35.0 * PI / 180.0;
const CAB_FOV: f32 = 70.0 * PI / 180.0;
// Trackside view.
const TRACKSIDE_OFFSET: f32 = 10.0;
/// The places to choose from beside two tracks, in metres to the right of ours, the best
/// first: the other train would pass in front of a camera on the right.
const TRACKSIDE_PLACES: [f32; 6] = [-10.0, -8.0, -13.0, -6.0, 18.0, 27.0];
/// Closest that the camera may be to the centre of any track (m).
const TRACKSIDE_CLEARANCE: f32 = 4.0;
const TRACKSIDE_HEIGHT: f32 = 2.5;
const TRACKSIDE_AHEAD: f32 = 60.0;
const TRACKSIDE_PASSED: f32 = 100.0;
const TRACKSIDE_RELOCATE_AHEAD: f32 = 100.0;
const TRACKSIDE_FOV_DEFAULT: f32 = 45.0 * PI / 180.0;
const TRACKSIDE_FOV_RANGE: (f32, f32) = (20.0 * PI / 180.0, 60.0 * PI / 180.0);
// Orbit view.
const ORBIT_FOCUS: Vec3 = Vec3::new(0.0, 2.5, 0.0);
const ORBIT_RADIUS_RANGE: (f32, f32) = (8.0, 80.0);
const ORBIT_PITCH_RANGE: (f32, f32) = (-10.0 * PI / 180.0, 85.0 * PI / 180.0);
// Field of view and smoothing.
const FOV_REST: f32 = 60.0 * PI / 180.0;
const FOV_FAST: f32 = 75.0 * PI / 180.0;
/// Speed at which the field of view is `FOV_FAST` (m/s); it goes on widening beyond.
const FOV_FAST_SPEED: f32 = 120.0 / 3.6;
const FOV_RATE: f32 = 4.0;
const CHASE_EYE_RATE: f32 = 5.0;
const CHASE_TARGET_RATE: f32 = 8.0;
const ORBIT_RATE: f32 = 10.0;
const CAB_RATE: f32 = 25.0;
const TRACKSIDE_TARGET_RATE: f32 = 6.0;
const LOOK_RETURN_RATE: f32 = 3.0;
// Mouse.
const MOUSE_SENSITIVITY: f32 = 0.005;
const SCROLL_ZOOM_PER_LINE: f32 = 0.1;
const SCROLL_PIXELS_PER_LINE: f32 = 40.0;
const SCROLL_FOV_PER_LINE: f32 = 2.0 * PI / 180.0;
/// Speed above which the travel direction follows the actual motion (m/s).
const DIRECTION_SPEED: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraView {
    Chase,
    Cab,
    Trackside,
    Orbit,
}

impl CameraView {
    pub fn next(self) -> Self {
        match self {
            CameraView::Chase => CameraView::Cab,
            CameraView::Cab => CameraView::Trackside,
            CameraView::Trackside => CameraView::Orbit,
            CameraView::Orbit => CameraView::Chase,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            CameraView::Chase => "CHASE",
            CameraView::Cab => "CAB",
            CameraView::Trackside => "TRACKSIDE",
            CameraView::Orbit => "ORBIT",
        }
    }
}

#[derive(Resource, Debug)]
pub struct CameraRig {
    pub view: CameraView,
    /// Latched travel direction: +1 forward along the track, -1 reversing.
    dir: f32,
    eye: Vec3,
    target: Vec3,
    fov: f32,
    /// Transient mouse look (chase, cab); springs back when the mouse is released.
    look_yaw: f32,
    look_pitch: f32,
    /// The mouse look as the head follows it in the cab.
    head_look: Vec2,
    chase_zoom: f32,
    orbit_yaw: f32,
    orbit_pitch: f32,
    orbit_radius: f32,
    trackside_s: Option<f32>,
    /// Eye position chosen for the current trackside station (side with a clear view).
    trackside_eye: Option<Vec3>,
    trackside_fov: f32,
    /// Jump straight to the desired pose on the next update (after a view change).
    snap: bool,
}

impl Default for CameraRig {
    fn default() -> Self {
        Self {
            view: CameraView::Chase,
            dir: 1.0,
            eye: Vec3::ZERO,
            target: Vec3::ZERO,
            fov: FOV_REST,
            look_yaw: 0.0,
            look_pitch: 0.0,
            head_look: Vec2::ZERO,
            chase_zoom: 1.0,
            orbit_yaw: 135.0 * PI / 180.0,
            orbit_pitch: 20.0 * PI / 180.0,
            orbit_radius: 25.0,
            trackside_s: None,
            trackside_eye: None,
            trackside_fov: TRACKSIDE_FOV_DEFAULT,
            snap: true,
        }
    }
}

impl CameraRig {
    /// Where the player has turned the view to, across and up.
    #[cfg(test)]
    pub fn angles(&self) -> Vec2 {
        match self.view {
            CameraView::Orbit => Vec2::new(self.orbit_yaw, self.orbit_pitch),
            _ => Vec2::new(self.look_yaw, self.look_pitch),
        }
    }

    pub fn cycle_view(&mut self) {
        self.view = self.view.next();
        self.look_yaw = 0.0;
        self.look_pitch = 0.0;
        self.head_look = Vec2::ZERO;
        self.trackside_s = None;
        self.trackside_eye = None;
        self.snap = true;
    }

    /// Applies mouse motion `delta` (pixels). Without a drag, chase and cab look springs back.
    pub fn apply_look(&mut self, delta: Vec2, dragging: bool, dt: f32) {
        let d = if dragging { delta } else { Vec2::ZERO };
        match self.view {
            CameraView::Chase => {
                self.look_yaw -= d.x * MOUSE_SENSITIVITY;
                self.look_pitch += d.y * MOUSE_SENSITIVITY;
                self.look_pitch = self
                    .look_pitch
                    .clamp(CHASE_PITCH_RANGE.0, CHASE_PITCH_RANGE.1);
                self.spring_back(dragging, dt);
            }
            CameraView::Cab => {
                self.look_yaw += d.x * MOUSE_SENSITIVITY;
                self.look_pitch -= d.y * MOUSE_SENSITIVITY;
                self.look_yaw = self.look_yaw.clamp(-CAB_YAW_LIMIT, CAB_YAW_LIMIT);
                self.look_pitch = self.look_pitch.clamp(-CAB_PITCH_LIMIT, CAB_PITCH_LIMIT);
                self.spring_back(dragging, dt);
            }
            CameraView::Orbit => {
                self.orbit_yaw = wrap_pi(self.orbit_yaw - d.x * MOUSE_SENSITIVITY);
                self.orbit_pitch = (self.orbit_pitch + d.y * MOUSE_SENSITIVITY)
                    .clamp(ORBIT_PITCH_RANGE.0, ORBIT_PITCH_RANGE.1);
            }
            CameraView::Trackside => {}
        }
    }

    fn spring_back(&mut self, dragging: bool, dt: f32) {
        if !dragging {
            let keep = (-LOOK_RETURN_RATE * dt).exp();
            self.look_yaw = wrap_pi(self.look_yaw) * keep;
            self.look_pitch *= keep;
        }
    }

    /// Applies scroll `lines` (positive = scroll up = zoom in).
    pub fn apply_scroll(&mut self, lines: f32) {
        let scale = (-lines * SCROLL_ZOOM_PER_LINE).exp();
        match self.view {
            CameraView::Chase => {
                self.chase_zoom =
                    (self.chase_zoom * scale).clamp(CHASE_ZOOM_RANGE.0, CHASE_ZOOM_RANGE.1);
            }
            CameraView::Orbit => {
                self.orbit_radius =
                    (self.orbit_radius * scale).clamp(ORBIT_RADIUS_RANGE.0, ORBIT_RADIUS_RANGE.1);
            }
            CameraView::Trackside => {
                self.trackside_fov = (self.trackside_fov - lines * SCROLL_FOV_PER_LINE)
                    .clamp(TRACKSIDE_FOV_RANGE.0, TRACKSIDE_FOV_RANGE.1);
            }
            CameraView::Cab => {}
        }
    }
}

/// Wraps an angle into `(-PI, PI]`.
pub fn wrap_pi(a: f32) -> f32 {
    let w = (a + PI).rem_euclid(2.0 * PI) - PI;
    if w <= -PI { w + 2.0 * PI } else { w }
}

/// Fraction of the remaining distance covered in `dt` at the given `rate` (1/s);
/// frame-rate independent.
pub fn damp_factor(rate: f32, dt: f32) -> f32 {
    1.0 - (-rate * dt).exp()
}

/// Latches the travel direction: follows the motion when moving, the reverser when
/// stopped in gear, and keeps its previous value in neutral.
pub fn next_direction(prev: f32, speed: f32, reverser: Reverser) -> f32 {
    if speed.abs() > DIRECTION_SPEED {
        speed.signum()
    } else {
        match reverser {
            Reverser::Forward => 1.0,
            Reverser::Reverse => -1.0,
            Reverser::Neutral => prev,
        }
    }
}

/// Field of view widening with speed: 60 degrees at rest, 75 at 120 km/h.
pub fn speed_fov(speed: f32) -> f32 {
    FOV_REST + (FOV_FAST - FOV_REST) * speed.abs() / FOV_FAST_SPEED
}

/// Frame of the vehicle leading in the direction of travel; its local forward (-Z)
/// always points the way the train is going.
#[derive(Clone, Copy, Debug)]
pub struct Anchor {
    pub pos: Vec3,
    pub rot: Quat,
    pub half_length: f32,
}

impl Anchor {
    fn to_world(self, local: Vec3) -> Vec3 {
        self.pos + self.rot * local
    }
}

pub fn anchor(track: &Track, train: &Train, dir: f32) -> Anchor {
    let vehicles = consist_vehicles();
    let (v, flip) = if dir >= 0.0 {
        (vehicles[0], Quat::IDENTITY)
    } else {
        (vehicles[vehicles.len() - 1], Quat::from_rotation_y(PI))
    };
    let (pos, rot) = vehicle_pose(track, train.head_s - v.centre_offset, v.bogie_half);
    Anchor {
        pos,
        rot: rot * flip,
        half_length: v.length / 2.0,
    }
}

/// Chase eye and target in anchor-local space (before mouse look).
fn chase_local(speed: f32, zoom: f32) -> (Vec3, Vec3) {
    let v = speed.abs();
    let eye = Vec3::new(
        0.0,
        CHASE_HEIGHT * zoom.max(1.0) + CHASE_HEIGHT_PER_MS * v,
        CHASE_BACK * zoom + CHASE_BACK_PER_MS * v,
    );
    (eye, CHASE_TARGET)
}

/// Chase view: behind and above the leading vehicle; mouse look orbits the eye around the target.
pub fn chase_pose(a: &Anchor, speed: f32, zoom: f32, yaw: f32, pitch: f32) -> (Vec3, Vec3) {
    let (eye, target) = chase_local(speed, zoom);
    let pitch = pitch.clamp(CHASE_PITCH_RANGE.0, CHASE_PITCH_RANGE.1);
    let offset = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(-pitch) * (eye - target);
    (a.to_world(target + offset), a.to_world(target))
}

/// Cab view: driver's eye in the cab at the leading end, looking along the track.
/// `yaw` positive looks right, `pitch` positive looks up.
pub fn cab_pose(a: &Anchor, yaw: f32, pitch: f32) -> (Vec3, Vec3) {
    let yaw = yaw.clamp(-CAB_YAW_LIMIT, CAB_YAW_LIMIT);
    let pitch = pitch.clamp(-CAB_PITCH_LIMIT, CAB_PITCH_LIMIT);
    let eye = cab::EYE - Vec3::Z * a.half_length;
    let look =
        Quat::from_rotation_y(-yaw) * Quat::from_rotation_x(pitch - CAB_DOWN_TILT) * Vec3::NEG_Z;
    (a.to_world(eye), a.to_world(eye + look * 50.0))
}

/// Orbit view around the leading vehicle; the angles are relative to its heading.
pub fn orbit_pose(a: &Anchor, yaw: f32, pitch: f32, radius: f32) -> (Vec3, Vec3) {
    let pitch = pitch.clamp(ORBIT_PITCH_RANGE.0, ORBIT_PITCH_RANGE.1);
    let radius = radius.clamp(ORBIT_RADIUS_RANGE.0, ORBIT_RADIUS_RANGE.1);
    let offset =
        Quat::from_rotation_y(yaw) * Quat::from_rotation_x(-pitch) * Vec3::new(0.0, 0.0, radius);
    (a.to_world(ORBIT_FOCUS + offset), a.to_world(ORBIT_FOCUS))
}

/// Chooses the trackside station (distance along the track). Starts ahead of the train and
/// relocates ahead again once the leading end has passed it by more than 100 m.
/// On an open line the station stays at least this far from either end (m).
const TRACKSIDE_END_MARGIN: f32 = 30.0;

pub fn trackside_station(track: &Track, current: Option<f32>, lead_s: f32, dir: f32) -> f32 {
    let s = match current {
        Some(s) if track.signed_distance(s, lead_s) * dir <= TRACKSIDE_PASSED => s,
        Some(_) => track.wrap(lead_s + dir * TRACKSIDE_RELOCATE_AHEAD),
        None => track.wrap(lead_s + dir * TRACKSIDE_AHEAD),
    };
    if track.is_closed() {
        s
    } else {
        s.clamp(TRACKSIDE_END_MARGIN, track.length() - TRACKSIDE_END_MARGIN)
    }
}

/// Lowest the camera may go above the ground in the outside views (m).
pub const GROUND_CLEARANCE: f32 = 1.5;

/// Lifts an outside-view eye so it stays `GROUND_CLEARANCE` above the terrain.
pub fn above_ground(eye: Vec3, terrain: &Terrain) -> Vec3 {
    let floor = terrain.height_at(eye.x, eye.z) + GROUND_CLEARANCE;
    Vec3::new(eye.x, eye.y.max(floor), eye.z)
}

/// Trackside eye `TRACKSIDE_OFFSET` metres to the right (`side` +1) or left (-1).
pub fn trackside_eye(track: &Track, station: f32, side: f32) -> Vec3 {
    trackside_place(track, station, TRACKSIDE_OFFSET * side)
}

/// Trackside eye `lateral` metres to the right of the track.
fn trackside_place(track: &Track, station: f32, lateral: f32) -> Vec3 {
    track.position(station)
        + track.right(station) * lateral
        + Vec3::Y * (RAIL_TOP + TRACKSIDE_HEIGHT)
}

/// Picks the trackside eye with a clear view of `target`: the right side, else the left,
/// else the right side lifted above the roofs in the way.
pub fn choose_trackside_eye(
    track: &Track,
    station: f32,
    target: Vec3,
    skyline: Option<&Skyline>,
) -> Vec3 {
    let right = trackside_eye(track, station, 1.0);
    let Some(sky) = skyline else {
        return right;
    };
    let left = trackside_eye(track, station, -1.0);
    match (
        sky.obstruction(right, target),
        sky.obstruction(left, target),
    ) {
        (None, _) => right,
        (_, None) => left,
        (Some(top), _) => right + Vec3::Y * (top - right.y + 3.0).max(0.0),
    }
}

/// What a trackside camera beside two tracks must keep clear of and see past.
pub struct Beside<'a> {
    pub second: &'a Track,
    pub skyline: Option<&'a Skyline>,
    pub obstacles: Option<&'a Obstacles>,
    pub terrain: Option<&'a Terrain>,
}

impl Beside<'_> {
    /// Whether the camera can be at `eye`: off both tracks and not inside anything.
    fn is_free(&self, track: &Track, eye: Vec3) -> bool {
        let off = |t: &Track| {
            let nearest = t.position(t.nearest(eye).0);
            nearest.xz().distance(eye.xz()) >= TRACKSIDE_CLEARANCE
        };
        off(track) && off(self.second) && !self.obstacles.is_some_and(|o| o.contains(eye))
    }

    /// How much is in the way of the view: buildings are worse than trees and banks, which
    /// the train soon comes out from behind.
    fn hidden(&self, eye: Vec3, target: Vec3) -> u32 {
        let building = (self.skyline).is_some_and(|s| s.obstruction(eye, target).is_some());
        let tree = self.obstacles.is_some_and(|o| o.hide(eye, target));
        let bank = self.terrain.is_some_and(|t| {
            (1..50).any(|i| {
                let p = eye.lerp(target, i as f32 / 50.0);
                t.height_at(p.x, p.z) > p.y
            })
        });
        2 * u32::from(building) + u32::from(tree || bank)
    }
}

/// Picks the trackside eye beside two tracks: the first of [`TRACKSIDE_PLACES`] that is free
/// and has the clearest view of `target`. Above the roofs if there are buildings before all.
pub fn choose_eye_beside_two(track: &Track, station: f32, target: Vec3, beside: &Beside) -> Vec3 {
    let place = |lateral: f32| {
        let eye = trackside_place(track, station, lateral);
        beside.terrain.map_or(eye, |t| above_ground(eye, t))
    };
    let free = TRACKSIDE_PLACES
        .into_iter()
        .map(place)
        .filter(|&eye| beside.is_free(track, eye));
    // Without any free place, on the left: that is at least off both tracks.
    let eye = free
        .min_by_key(|&eye| beside.hidden(eye, target))
        .unwrap_or_else(|| place(TRACKSIDE_PLACES[0]));
    match beside.skyline.and_then(|s| s.obstruction(eye, target)) {
        Some(top) => eye + Vec3::Y * (top - eye.y + 3.0).max(0.0),
        None => eye,
    }
}

/// Where the camera wants to be this frame, and how quickly it follows.
struct Desired {
    eye: Vec3,
    target: Vec3,
    fov: f32,
    eye_rate: f32,
    target_rate: f32,
}

fn desired(rig: &CameraRig, a: &Anchor, track: &Track, speed: f32) -> Desired {
    match rig.view {
        CameraView::Chase => {
            let (eye, target) = chase_pose(a, speed, rig.chase_zoom, rig.look_yaw, rig.look_pitch);
            Desired {
                eye,
                target,
                fov: speed_fov(speed),
                eye_rate: CHASE_EYE_RATE,
                target_rate: CHASE_TARGET_RATE,
            }
        }
        CameraView::Cab => {
            let (eye, target) = cab_pose(a, rig.head_look.x, rig.head_look.y);
            Desired {
                eye,
                target,
                fov: CAB_FOV,
                eye_rate: 0.0, // not used: the eye does not lag in the cab
                target_rate: 0.0,
            }
        }
        CameraView::Orbit => {
            let (eye, target) = orbit_pose(a, rig.orbit_yaw, rig.orbit_pitch, rig.orbit_radius);
            Desired {
                eye,
                target,
                fov: speed_fov(speed),
                eye_rate: ORBIT_RATE,
                target_rate: ORBIT_RATE,
            }
        }
        CameraView::Trackside => Desired {
            eye: rig
                .trackside_eye
                .unwrap_or_else(|| trackside_eye(track, rig.trackside_s.unwrap_or(0.0), 1.0)),
            target: a.pos + Vec3::Y * 2.0,
            fov: rig.trackside_fov,
            eye_rate: 1000.0,
            target_rate: TRACKSIDE_TARGET_RATE,
        },
    }
}

impl CameraRig {
    /// Direction of travel that the view follows: +1 along the track, -1 against it.
    pub fn dir(&self) -> f32 {
        self.dir
    }

    #[cfg(test)]
    pub fn face(&mut self, dir: f32) {
        self.dir = dir;
    }

    /// Turns the view of the driver, for screenshots (radians, right and up).
    pub fn look(&mut self, yaw: f32, pitch: f32) {
        (self.look_yaw, self.look_pitch) = (yaw, pitch);
    }

    /// Follows the train for one frame. In the cab only the head moves smoothly: the eye is
    /// fixed to the train, as any lag behind it would show against the desk. That also makes
    /// changing ends a cut.
    fn follow(&mut self, a: &Anchor, track: &Track, speed: f32, dt: f32) {
        let look = Vec2::new(self.look_yaw, self.look_pitch);
        self.head_look = self.head_look.lerp(look, damp_factor(CAB_RATE, dt));
        let want = desired(self, a, track, speed);
        if self.snap || self.view == CameraView::Cab {
            self.eye = want.eye;
            self.target = want.target;
            self.fov = want.fov;
            self.snap = false;
        } else {
            self.eye = (self.eye).lerp(want.eye, damp_factor(want.eye_rate, dt));
            self.target = (self.target).lerp(want.target, damp_factor(want.target_rate, dt));
            self.fov += (want.fov - self.fov) * damp_factor(FOV_RATE, dt);
        }
    }

    /// Jumps to the train on the next update, for when it has been moved elsewhere.
    pub fn cut(&mut self) {
        self.snap = true;
        self.trackside_s = None;
    }
}

/// C cycles views; left or right mouse drag looks/orbits; scroll zooms.
pub fn read_camera_input(
    keys: Keyboard,
    mouse: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    time: Res<Time>,
    settings: Res<Settings>,
    mut rig: ResMut<CameraRig>,
) {
    if keys.active(Action::ChangeView) {
        rig.cycle_view();
    }
    let dragging = mouse.pressed(MouseButton::Left) || mouse.pressed(MouseButton::Right);
    rig.apply_look(motion.delta * settings.mouse(), dragging, time.delta_secs());
    let lines = match scroll.unit {
        MouseScrollUnit::Line => scroll.delta.y,
        MouseScrollUnit::Pixel => scroll.delta.y / SCROLL_PIXELS_PER_LINE,
    };
    if lines != 0.0 {
        rig.apply_scroll(lines);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn update_camera(
    time: Res<Time>,
    track: Res<Track>,
    train: Res<Train>,
    controls: Res<Controls>,
    terrain: Option<Res<Terrain>>,
    skyline: Option<Res<Skyline>>,
    obstacles: Option<Res<Obstacles>>,
    route: Option<Res<Route>>,
    mut rig: ResMut<CameraRig>,
    mut camera: Single<(&mut Transform, &mut Projection), With<Camera3d>>,
) {
    let dt = time.delta_secs();
    rig.dir = next_direction(rig.dir, train.speed, controls.reverser());
    let a = anchor(&track, &train, rig.dir);

    if rig.view == CameraView::Trackside {
        let station = trackside_station(&track, rig.trackside_s, train.leading_s(rig.dir), rig.dir);
        if rig.trackside_s != Some(station) {
            rig.trackside_s = Some(station);
            let target = a.pos + Vec3::Y * 2.0;
            let skyline = skyline.as_deref();
            let second = route.as_ref().and_then(|r| r.second_track.as_ref());
            rig.trackside_eye = Some(match second {
                None => choose_trackside_eye(&track, station, target, skyline),
                Some(second) => {
                    let beside = Beside {
                        second,
                        skyline,
                        obstacles: obstacles.as_deref(),
                        terrain: terrain.as_deref(),
                    };
                    choose_eye_beside_two(&track, station, target, &beside)
                }
            });
            rig.snap = true; // moving the station is a cut, not a glide
        }
    }

    rig.follow(&a, &track, train.speed, dt);

    // The cab rides inside the train (which may be in a tunnel); outside views stay above ground.
    if let Some(terrain) = terrain.filter(|_| rig.view != CameraView::Cab) {
        rig.eye = above_ground(rig.eye, &terrain);
    }

    let (transform, projection) = &mut *camera;
    **transform = Transform::from_translation(rig.eye).looking_at(rig.target, Vec3::Y);
    if let Projection::Perspective(p) = &mut **projection {
        p.fov = rig.fov;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::V_MAX;

    fn test_anchor() -> Anchor {
        Anchor {
            pos: Vec3::new(0.0, RAIL_TOP, 0.0),
            rot: Quat::IDENTITY,
            half_length: 10.0,
        }
    }

    fn at_rest(view: CameraView) -> CameraRig {
        CameraRig { view, ..default() }
    }

    #[test]
    fn views_cycle_in_order_with_ascii_labels() {
        let mut v = CameraView::Chase;
        let order = [
            CameraView::Cab,
            CameraView::Trackside,
            CameraView::Orbit,
            CameraView::Chase,
        ];
        for expected in order {
            v = v.next();
            assert_eq!(v, expected);
            assert!(!v.label().is_empty() && v.label().is_ascii());
        }
    }

    #[test]
    fn cycling_resets_look_and_snaps() {
        let mut rig = CameraRig {
            look_yaw: 1.0,
            snap: false,
            trackside_s: Some(5.0),
            ..default()
        };
        rig.cycle_view();
        assert_eq!(rig.view, CameraView::Cab);
        assert_eq!((rig.look_yaw, rig.look_pitch), (0.0, 0.0));
        assert!(rig.snap && rig.trackside_s.is_none());
    }

    #[test]
    fn damping_is_bounded_frame_rate_independent_and_converges() {
        for rate in [1.0, 5.0, 25.0] {
            let f = damp_factor(rate, 1.0 / 60.0);
            assert!((0.0..=1.0).contains(&f));
        }
        // Two half steps equal one full step.
        let (rate, dt) = (5.0, 0.04);
        let half = damp_factor(rate, dt / 2.0);
        let two_steps = 1.0 - (1.0 - half) * (1.0 - half);
        assert!((two_steps - damp_factor(rate, dt)).abs() < 1e-6);
        // Converges.
        let mut x = 0.0;
        for _ in 0..600 {
            x += (1.0 - x) * damp_factor(5.0, 1.0 / 60.0);
        }
        assert!((x - 1.0).abs() < 1e-3);
    }

    #[test]
    fn wrap_pi_stays_in_range() {
        for i in -40..40 {
            let w = wrap_pi(i as f32 * 0.9);
            assert!(w > -PI - 1e-4 && w <= PI + 1e-4, "{w}");
        }
        assert!((wrap_pi(2.0 * PI + 0.5) - 0.5).abs() < 1e-4);
    }

    #[test]
    fn direction_latch() {
        assert_eq!(next_direction(1.0, -5.0, Reverser::Forward), -1.0);
        assert_eq!(next_direction(-1.0, 5.0, Reverser::Reverse), 1.0);
        assert_eq!(next_direction(1.0, 0.0, Reverser::Reverse), -1.0);
        assert_eq!(next_direction(-1.0, 0.0, Reverser::Forward), 1.0);
        assert_eq!(next_direction(-1.0, 0.0, Reverser::Neutral), -1.0);
        assert_eq!(next_direction(1.0, 0.1, Reverser::Neutral), 1.0);
    }

    #[test]
    fn fov_widens_with_speed() {
        assert!((speed_fov(0.0) - 60.0_f32.to_radians()).abs() < 1e-5);
        assert!((speed_fov(120.0 / 3.6) - 75.0_f32.to_radians()).abs() < 1e-5);
        assert!(speed_fov(V_MAX) < 78.0_f32.to_radians());
        assert!((speed_fov(-V_MAX) - speed_fov(V_MAX)).abs() < 1e-6);
        let mut prev = speed_fov(0.0);
        for i in 1..=10 {
            let f = speed_fov(V_MAX * i as f32 / 10.0);
            assert!(f >= prev);
            prev = f;
        }
    }

    #[test]
    fn anchor_forward_and_reverse() {
        let track = Track::demo_loop();
        let train = Train {
            head_s: 500.0,
            speed: 0.0,
        };
        let vehicles = consist_vehicles();
        let fwd = anchor(&track, &train, 1.0);
        let loco = vehicle_pose(
            &track,
            train.head_s - vehicles[0].centre_offset,
            vehicles[0].bogie_half,
        );
        assert!(fwd.pos.distance(loco.0) < 1e-4);
        assert!(fwd.rot.dot(loco.1).abs() > 0.9999);

        let last = vehicles[vehicles.len() - 1];
        let rev = anchor(&track, &train, -1.0);
        let last_pose = vehicle_pose(&track, train.head_s - last.centre_offset, last.bogie_half);
        assert!(rev.pos.distance(last_pose.0) < 1e-4);
        let (f_rev, f_last) = (rev.rot * Vec3::NEG_Z, last_pose.1 * Vec3::NEG_Z);
        assert!(f_rev.dot(f_last) < -0.9999, "forward must flip");
        assert!((rev.rot * Vec3::Y).dot(Vec3::Y) > 0.9999);
        assert!((rev.rot.length() - 1.0).abs() < 1e-4);
        assert!((rev.half_length - last.length / 2.0).abs() < 1e-5);
    }

    #[test]
    fn chase_sits_behind_and_above() {
        let a = test_anchor();
        let (eye, target) = chase_pose(&a, 0.0, 1.0, 0.0, 0.0);
        assert!(eye.z > target.z + 40.0, "behind the target");
        assert!(
            eye.y - RAIL_TOP >= 9.0 - 1e-4,
            "height {}",
            eye.y - RAIL_TOP
        );
        assert!(eye.x.abs() < 1e-4);
    }

    #[test]
    fn chase_distance_scales_with_zoom_and_speed() {
        let a = test_anchor();
        let dist = |speed, zoom| {
            let (e, t) = chase_pose(&a, speed, zoom, 0.0, 0.0);
            e.distance(t)
        };
        assert!(dist(0.0, 2.0) > dist(0.0, 1.0));
        assert!(dist(0.0, 0.5) < dist(0.0, 1.0));
        assert!(dist(V_MAX, 1.0) > dist(0.0, 1.0) + 4.0);
    }

    #[test]
    fn chase_sight_line_clears_the_carriage_roofs() {
        // Loco top is at (0, 3.7, 0) in loco space; the first carriage spans z in [11, 35]
        // with its roof (incl. roof equipment) at 4.0 m above the rail head.
        let a = test_anchor();
        for zoom in [0.5, 1.0, 1.5, 2.5] {
            for speed in [0.0, V_MAX / 2.0, V_MAX] {
                let (eye, _) = chase_pose(&a, speed, zoom, 0.0, 0.0);
                let eye_l = eye - a.pos;
                let top = Vec3::new(0.0, 3.7, 0.0);
                for z in [11.0_f32, 20.0, 30.0] {
                    if z >= eye_l.z {
                        continue;
                    }
                    let t = (z - top.z) / (eye_l.z - top.z);
                    let y = top.y + (eye_l.y - top.y) * t;
                    assert!(y > 4.2, "zoom {zoom} speed {speed}: line at z={z} is {y} m");
                }
            }
        }
    }

    #[test]
    fn chase_look_preserves_distance_and_clamps_pitch() {
        let a = test_anchor();
        let base = {
            let (e, t) = chase_pose(&a, 0.0, 1.0, 0.0, 0.0);
            e.distance(t)
        };
        for (yaw, pitch) in [(0.7, 0.0), (-2.0, 0.3), (3.0, 1.0)] {
            let (e, t) = chase_pose(&a, 0.0, 1.0, yaw, pitch);
            assert!((e.distance(t) - base).abs() < 1e-3);
        }
        let (e_hi, _) = chase_pose(&a, 0.0, 1.0, 0.0, 10.0);
        let (e_max, _) = chase_pose(&a, 0.0, 1.0, 0.0, CHASE_PITCH_RANGE.1);
        assert!(e_hi.distance(e_max) < 1e-4, "pitch must clamp");
    }

    #[test]
    fn look_springs_back_when_released_and_clamps_in_the_cab() {
        let mut rig = at_rest(CameraView::Chase);
        rig.apply_look(Vec2::new(100.0, 40.0), true, 0.016);
        assert!(rig.look_yaw != 0.0 && rig.look_pitch != 0.0);
        for _ in 0..300 {
            rig.apply_look(Vec2::ZERO, false, 0.016);
        }
        assert!(rig.look_yaw.abs() < 1e-3 && rig.look_pitch.abs() < 1e-3);

        let mut cab = at_rest(CameraView::Cab);
        cab.apply_look(Vec2::new(5000.0, -5000.0), true, 0.016);
        assert!((cab.look_yaw - CAB_YAW_LIMIT).abs() < 1e-5);
        assert!((cab.look_pitch - CAB_PITCH_LIMIT).abs() < 1e-5);
        cab.apply_look(Vec2::new(-50000.0, 50000.0), true, 0.016);
        assert!((cab.look_yaw + CAB_YAW_LIMIT).abs() < 1e-5);
        assert!((cab.look_pitch + CAB_PITCH_LIMIT).abs() < 1e-5);
    }

    #[test]
    fn cab_eye_is_behind_the_windscreen_and_looks_forward() {
        let a = test_anchor();
        let (eye, target) = cab_pose(&a, 0.0, 0.0);
        let local = eye - a.pos + Vec3::Z * a.half_length;
        assert!(local.distance(cab::EYE) < 1e-4, "{local}");
        let dir = (target - eye).normalize();
        assert!(dir.dot(Vec3::NEG_Z) > 0.99);
        assert!(dir.y < 0.0, "tilted slightly down");
    }

    #[test]
    fn the_eye_never_moves_in_the_cab() {
        let track = Track::open_line(&[
            Vec3::ZERO,
            Vec3::new(100.0, 5.0, -600.0),
            Vec3::new(-100.0, 0.0, -1400.0),
        ]);
        for fps in [30.0, 144.0] {
            let mut rig = at_rest(CameraView::Cab);
            let mut train = Train {
                head_s: 300.0,
                speed: V_MAX,
            };
            let mut n = 0;
            while train.head_s < 1000.0 {
                // Every seventh frame takes twice as long.
                let dt = if n % 7 == 0 { 2.0 } else { 1.0 } / fps;
                n += 1;
                train.head_s += train.speed * dt;
                rig.look(0.3 * (n as f32 / 20.0).sin(), 0.0);
                // The train changes direction on the way: the eye is at the other end at once.
                let dir = if train.head_s > 700.0 { -1.0 } else { 1.0 };
                let a = anchor(&track, &train, dir);
                rig.follow(&a, &track, train.speed, dt);
                let seat = a.to_world(cab::EYE - Vec3::Z * a.half_length);
                assert!(rig.eye.distance(seat) < 1e-3, "at {}", train.head_s);
            }
        }
    }

    #[test]
    fn cab_yaw_positive_looks_right_and_pitch_positive_looks_up() {
        let a = test_anchor();
        let (e, t) = cab_pose(&a, 0.5, 0.0);
        assert!((t - e).x > 0.0);
        let (e, t) = cab_pose(&a, 0.0, 0.3);
        assert!((t - e).y > 0.0);
    }

    #[test]
    fn orbit_distance_equals_radius_and_clamps() {
        let a = test_anchor();
        for radius in [10.0, 25.0, 60.0] {
            let (e, t) = orbit_pose(&a, 1.0, 0.4, radius);
            assert!((e.distance(t) - radius).abs() < 1e-3);
        }
        let (e, t) = orbit_pose(&a, 0.0, 0.0, 1000.0);
        assert!((e.distance(t) - ORBIT_RADIUS_RANGE.1).abs() < 1e-3);
        let (e, t) = orbit_pose(&a, 0.0, 0.0, 0.1);
        assert!((e.distance(t) - ORBIT_RADIUS_RANGE.0).abs() < 1e-3);
        let (e_hi, _) = orbit_pose(&a, 0.0, 9.0, 25.0);
        let (e_max, _) = orbit_pose(&a, 0.0, ORBIT_PITCH_RANGE.1, 25.0);
        assert!(e_hi.distance(e_max) < 1e-4);
    }

    #[test]
    fn orbit_drag_is_persistent_and_scroll_clamps() {
        let mut rig = at_rest(CameraView::Orbit);
        let before = (rig.orbit_yaw, rig.orbit_pitch);
        rig.apply_look(Vec2::new(60.0, 30.0), true, 0.016);
        let after = (rig.orbit_yaw, rig.orbit_pitch);
        assert!(before != after);
        for _ in 0..100 {
            rig.apply_look(Vec2::ZERO, false, 0.016);
        }
        assert_eq!(
            (rig.orbit_yaw, rig.orbit_pitch),
            after,
            "must not spring back"
        );

        rig.apply_scroll(1000.0);
        assert!((rig.orbit_radius - ORBIT_RADIUS_RANGE.0).abs() < 1e-4);
        rig.apply_scroll(-1000.0);
        assert!((rig.orbit_radius - ORBIT_RADIUS_RANGE.1).abs() < 1e-4);
    }

    #[test]
    fn scroll_zooms_chase_and_trackside_fov() {
        let mut rig = at_rest(CameraView::Chase);
        rig.apply_scroll(3.0);
        assert!(rig.chase_zoom < 1.0, "scroll up zooms in");
        rig.apply_scroll(-1000.0);
        assert!((rig.chase_zoom - CHASE_ZOOM_RANGE.1).abs() < 1e-5);

        let mut side = at_rest(CameraView::Trackside);
        side.apply_scroll(5.0);
        assert!(side.trackside_fov < TRACKSIDE_FOV_DEFAULT);
        side.apply_scroll(1000.0);
        assert!((side.trackside_fov - TRACKSIDE_FOV_RANGE.0).abs() < 1e-5);
    }

    #[test]
    fn trackside_station_logic() {
        let track = Track::demo_loop();
        let l = track.length();
        // Initial: 60 m ahead.
        let s0 = trackside_station(&track, None, 1000.0, 1.0);
        assert!((s0 - 1060.0).abs() < 1e-3);
        // Reversing: ahead means lower s.
        let r0 = trackside_station(&track, None, 1000.0, -1.0);
        assert!((r0 - 940.0).abs() < 1e-3);
        // Approaching and passing within 100 m: stays.
        for lead in [1000.0, 1050.0, 1100.0, 1159.0] {
            assert_eq!(trackside_station(&track, Some(s0), lead, 1.0), s0);
        }
        // Passed by more than 100 m: relocates 100 m ahead.
        let moved = trackside_station(&track, Some(s0), 1170.0, 1.0);
        assert!((moved - 1270.0).abs() < 1e-3);
        // Across the loop seam.
        let near_end = l - 30.0;
        let s = trackside_station(&track, None, near_end, 1.0);
        assert!((s - track.wrap(near_end + 60.0)).abs() < 1e-3 && s < 100.0);
        assert_eq!(
            trackside_station(&track, Some(s), near_end + 40.0 - l, 1.0),
            s
        );
        let moved = trackside_station(&track, Some(s), near_end + 200.0 - l, 1.0);
        assert!((moved - track.wrap(near_end + 300.0)).abs() < 1e-2);
    }

    #[test]
    fn trackside_eye_avoids_buildings() {
        use crate::route::Building;
        // Straight line heading -Z: right is +X.
        let track = Track::open_line(&[Vec3::ZERO, Vec3::new(0.0, 0.0, -1000.0)]);
        let target = track.position(440.0) + Vec3::Y * 2.0;
        let block = |x0: f32, x1: f32| Building {
            rings: vec![vec![[x0, -520.0], [x1, -520.0], [x1, -490.0], [x0, -490.0]]],
            roof: vec![],
            base: 0.0,
            height: 12.0,
            ..default()
        };
        let right = trackside_eye(&track, 500.0, 1.0);
        let left = trackside_eye(&track, 500.0, -1.0);
        assert_eq!(choose_trackside_eye(&track, 500.0, target, None), right);
        // Clear on both sides: right.
        let open = Skyline::from_buildings(&[block(40.0, 60.0)], 2.0);
        assert_eq!(
            choose_trackside_eye(&track, 500.0, target, Some(&open)),
            right
        );
        // Building on the right: left.
        let r = Skyline::from_buildings(&[block(4.0, 14.0)], 2.0);
        assert_eq!(choose_trackside_eye(&track, 500.0, target, Some(&r)), left);
        // Both sides blocked: right side raised above the roof.
        let both = Skyline::from_buildings(&[block(4.0, 14.0), block(-14.0, -4.0)], 2.0);
        let eye = choose_trackside_eye(&track, 500.0, target, Some(&both));
        assert!(eye.x > 0.0 && eye.y > 12.0, "{eye}");
    }

    #[test]
    fn trackside_eye_is_ten_metres_right_and_above_the_rail() {
        let track = Track::demo_loop();
        for station in [0.0, 400.0, 1500.0] {
            let eye = trackside_eye(&track, station, 1.0);
            let on_track = track.position(station);
            let horizontal = Vec2::new(eye.x - on_track.x, eye.z - on_track.z);
            assert!((horizontal.length() - TRACKSIDE_OFFSET).abs() < 1e-3);
            assert!((eye.y - (RAIL_TOP + TRACKSIDE_HEIGHT)).abs() < 1e-4);
            let right = track.right(station);
            assert!(Vec3::new(horizontal.x, 0.0, horizontal.y).dot(right) > 9.99);
        }
    }

    #[test]
    fn smooth_follow_lags_by_about_speed_over_rate_without_overshoot() {
        let (speed, rate, dt) = (33.0_f32, CHASE_EYE_RATE, 1.0 / 60.0);
        let (mut eye, mut goal) = (0.0_f32, 0.0_f32);
        let mut worst_lag = 0.0_f32;
        for _ in 0..(20 * 60) {
            goal += speed * dt;
            eye += (goal - eye) * damp_factor(rate, dt);
            assert!(eye <= goal + 1e-4, "overshoot");
            worst_lag = worst_lag.max(goal - eye);
        }
        let steady = goal - eye;
        assert!(steady <= 1.1 * speed / rate, "lag {steady}");
        assert!(steady >= 0.8 * speed / rate, "lag {steady}");
        assert!(worst_lag <= 1.1 * speed / rate);
    }

    #[test]
    fn trackside_eye_is_clear_of_both_tracks_and_in_nothing() {
        use crate::lineside::test_util::with_real;
        use crate::scenery::place_lineside;
        use crate::wires::supports;
        with_real(|around, route| {
            let avoid = place_lineside(around, route).avoid;
            let mut poles: Vec<Vec3> = supports(around, &avoid)
                .iter()
                .flat_map(|s| s.poles.iter().map(|p| p.base))
                .collect();
            for area in crate::passengers::test_util::real_areas() {
                poles.extend(area.walked(around.track));
            }
            let obstacles = Obstacles::new(&avoid.things, &poles, &around.near.features.trees);
            let (track, second) = (around.track, around.second.unwrap());
            let beside = Beside {
                second,
                skyline: Some(around.skyline),
                obstacles: Some(&obstacles),
                terrain: Some(around.terrain),
            };
            let (mut left, mut raised, mut all) = (0, 0, 0);
            let (mut hidden, mut hidden_before) = (0, 0);
            let mut closest = f32::INFINITY;
            for dir in [1.0, -1.0] {
                let mut station = TRACKSIDE_END_MARGIN;
                while station < track.length() - TRACKSIDE_END_MARGIN {
                    let lead = track.wrap(station - dir * TRACKSIDE_RELOCATE_AHEAD);
                    let target = track.position(lead) + Vec3::Y * (RAIL_TOP + 2.0);
                    let eye = choose_eye_beside_two(track, station, target, &beside);
                    for t in [track, second] {
                        let away = t.position(t.nearest(eye).0).xz().distance(eye.xz());
                        closest = closest.min(away);
                        assert!(away >= TRACKSIDE_CLEARANCE, "{away} m at {station}");
                    }
                    let p = eye.xz();
                    assert!(!obstacles.contains(eye), "inside something at {station}");
                    assert!(around.skyline.top_at(p.x, p.y) < eye.y, "{station}");
                    assert!(around.terrain.height_at(p.x, p.y) < eye.y - 1.4);
                    all += 1;
                    left += usize::from(track.nearest(eye).1 < 0.0);
                    raised += usize::from(eye.y > track.position(station).y + 6.0);
                    hidden += usize::from(beside.hidden(eye, target) > 0);
                    let before = choose_trackside_eye(track, station, target, beside.skyline);
                    let before = above_ground(before, around.terrain);
                    hidden_before += usize::from(beside.hidden(before, target) > 0);
                    station += 7.0;
                }
            }
            println!(
                "{left} of {all} on the left, {raised} high up, closest {closest} m, \
                 {hidden} hidden, before {hidden_before}"
            );
            assert!(left * 10 > all * 7, "{left} of {all} on the left");
        });
    }
}
