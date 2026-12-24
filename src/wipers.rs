//! Rain on the windscreen of the cab, and the wiper. `windscreen.wesl` draws the drops; which
//! of them are wiped away follows from when the blade last passed. See `docs/plan-wipers.md`.
//!
//! The glass is measured in metres from the middle of its lower edge: x to the right, y up the
//! slope.

use bevy::asset::embedded_asset;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

use crate::cab::{self, Interior};
use crate::camera::{CameraRig, CameraView};
use crate::conditions::{Conditions, Weather};
use crate::mesh_data::MeshData;
use crate::scenery::srgb;
use crate::train::{Train, WINDSCREEN_HALF};

/// Furthest that the wiper swings from upright (radians). It parks on the left.
const SWING: f32 = 80.0 * std::f32::consts::PI / 180.0;
/// How high its pivot is above the lower edge of the glass (m).
const PIVOT: f32 = 0.03;
/// From where to where along the arm the blade is (m).
const BLADE: (f32, f32) = (0.35, 1.25);
/// The arm is this far outside the glass (m).
const OUTSIDE: f32 = 0.03;
/// Time from one side to the other (s).
const SLOW_STROKE: f32 = 1.4;
const FAST_STROKE: f32 = 1.0;
/// Time at the side between two slow strokes (s).
const REST: f32 = 1.6;
const DIRECTIONS: usize = 64;

/// How fast drops creep up the glass, as a share of the speed above `CREEP_FROM` (m/s).
const CREEP: f32 = 0.0022;
const CREEP_FROM: f32 = 6.0;
/// How much longer than wide they get, per m/s.
const STRETCH: f32 = 0.02;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Setting {
    #[default]
    Off,
    Slow,
    Fast,
}

impl Setting {
    fn next(self) -> Self {
        match self {
            Setting::Off => Setting::Slow,
            Setting::Slow => Setting::Fast,
            Setting::Fast => Setting::Off,
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "off" => Some(Setting::Off),
            "slow" => Some(Setting::Slow),
            "fast" => Some(Setting::Fast),
            _ => None,
        }
    }

    /// Time per stroke. Switched off, the wiper goes back to its place slowly.
    fn stroke(self) -> f32 {
        match self {
            Setting::Fast => FAST_STROKE,
            _ => SLOW_STROKE,
        }
    }

    fn rest(self) -> f32 {
        match self {
            Setting::Slow => REST,
            _ => 0.0,
        }
    }
}

#[derive(Resource, Clone, Debug, PartialEq)]
pub struct Wipers {
    pub setting: Setting,
    /// How much of the stroke is done, 0..1. At 0 the wiper stands at the side.
    stroke: f32,
    to_right: bool,
    /// How long it has stood at the side (s).
    rested: f32,
    /// Time since the blade last passed (s), for directions from left to right.
    since: [f32; DIRECTIONS],
}

impl Default for Wipers {
    fn default() -> Self {
        Self {
            setting: Setting::Off,
            stroke: 0.0,
            to_right: true,
            rested: REST,
            since: [1e6; DIRECTIONS],
        }
    }
}

impl Wipers {
    pub fn switched(setting: Setting) -> Self {
        Self {
            setting,
            ..default()
        }
    }

    #[cfg(test)]
    fn is_parked(&self) -> bool {
        self.stroke == 0.0 && self.to_right
    }

    /// Angle of the arm from upright, to the right (radians).
    fn angle(&self) -> f32 {
        let angle = -SWING * (std::f32::consts::PI * self.stroke).cos();
        if self.to_right { angle } else { -angle }
    }

    /// How fast the blade moves, as a share of the most it does on fast.
    pub fn pace(&self) -> f32 {
        (std::f32::consts::PI * self.stroke).sin() * FAST_STROKE / self.setting.stroke()
    }

    pub fn update(&mut self, dt: f32) {
        for t in &mut self.since {
            *t = (*t + dt).min(1e6);
        }
        let mut left = dt;
        while left > 1e-6 {
            if self.stroke == 0.0 {
                if self.setting == Setting::Off && self.to_right {
                    // Starts at once when it is switched on.
                    self.rested = REST;
                    return;
                }
                let rest = (self.setting.rest() - self.rested).clamp(0.0, left);
                self.rested += rest;
                left -= rest;
                if left <= 1e-6 {
                    return;
                }
            }
            let time = self.setting.stroke();
            let from = self.angle();
            let part = (left / time).min(1.0 - self.stroke);
            left -= part * time;
            self.stroke += part;
            self.wipe(from, self.angle());
            if self.stroke > 1.0 - 1e-5 {
                (self.stroke, self.to_right, self.rested) = (0.0, !self.to_right, 0.0);
            }
        }
    }

    fn wipe(&mut self, from: f32, to: f32) {
        for (i, t) in self.since.iter_mut().enumerate() {
            let at = SWING * (2.0 * (i as f32 + 0.5) / DIRECTIONS as f32 - 1.0);
            if (from.min(to)..=from.max(to)).contains(&at) {
                *t = 0.0;
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
struct Glass {
    since: [Vec4; DIRECTIONS / 4],
    wiper: Vec4,
    flow: Vec4,
}

#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
struct GlassMaterial {
    #[uniform(0)]
    glass: Glass,
}

impl Material for GlassMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://train_sim/windscreen.wesl".into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }

    fn reads_view_transmission_texture(&self) -> bool {
        true
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }
}

#[derive(Component)]
struct Windscreen;

#[derive(Component)]
struct Arm;

pub fn plugin(app: &mut App) {
    embedded_asset!(app, "windscreen.wesl");
    app.init_resource::<Wipers>()
        .add_plugins(MaterialPlugin::<GlassMaterial>::default())
        .add_systems(Startup, spawn.after(cab::spawn_cab))
        .add_systems(Update, (move_arm, wet_glass).after(run));
}

/// The whole windscreen, facing the driver, with places on the glass as its UVs.
fn glass_data() -> MeshData {
    let mut m = MeshData::default();
    let (w, h) = (WINDSCREEN_HALF, cab::glass_height());
    let corners = [(-w, 0.0), (w, 0.0), (w, h), (-w, h)];
    let inwards = cab::glass(0.0, 0.0).rotation * Vec3::Z;
    let [a, b, c, d] =
        corners.map(|(x, y)| m.push_vertex(cab::glass(x, y).translation, inwards, Vec2::new(x, y)));
    m.tri(a, b, c, inwards);
    m.tri(a, c, d, inwards);
    m
}

/// The wiper pointing up from its pivot at the origin.
fn arm_data() -> MeshData {
    let mut m = MeshData::default();
    m.push_cylinder(Vec3::ZERO, Vec3::Z, 0.022, 0.03, 16);
    m.push_aabb(
        Vec3::new(-0.009, 0.0, -0.012),
        Vec3::new(0.009, (BLADE.0 + BLADE.1) / 2.0, -0.002),
    );
    m.push_aabb(
        Vec3::new(-0.012, BLADE.0, -0.002),
        Vec3::new(0.012, BLADE.1, 0.02),
    );
    m.fill_color(srgb(0.04, 0.04, 0.045));
    m
}

fn arm_transform(angle: f32) -> Transform {
    let glass = cab::glass(0.0, PIVOT);
    Transform::from_translation(glass.translation - glass.rotation * Vec3::Z * OUTSIDE)
        .with_rotation(glass.rotation * Quat::from_rotation_z(-angle))
}

fn spawn(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut glass: ResMut<Assets<GlassMaterial>>,
    cab: Single<Entity, With<Interior>>,
) {
    commands.entity(*cab).with_children(|cab| {
        cab.spawn((
            Arm,
            Mesh3d(meshes.add(arm_data().into_mesh())),
            MeshMaterial3d(materials.add(StandardMaterial {
                perceptual_roughness: 0.7,
                ..default()
            })),
            arm_transform(-SWING),
        ));
        cab.spawn((
            Windscreen,
            Mesh3d(meshes.add(glass_data().into_mesh())),
            MeshMaterial3d(glass.add(GlassMaterial {
                glass: Glass::default(),
            })),
            Visibility::Hidden,
            NotShadowCaster,
            NotShadowReceiver,
        ));
    });
}

/// V switches the wiper in the cab view. It goes on wiping in the other views.
pub fn run(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    rig: Res<CameraRig>,
    mut wipers: ResMut<Wipers>,
) {
    if keys.just_pressed(KeyCode::KeyV) && rig.view == CameraView::Cab {
        wipers.setting = wipers.setting.next();
    }
    wipers.update(time.delta_secs());
}

fn move_arm(wipers: Res<Wipers>, mut arm: Single<&mut Transform, With<Arm>>) {
    arm.set_if_neq(arm_transform(wipers.angle()));
}

fn has_drops(view: CameraView, weather: Weather) -> bool {
    view == CameraView::Cab && weather == Weather::Rain
}

/// Lets the drops gather, and shows them in the cab when it rains.
fn wet_glass(
    time: Res<Time>,
    (rig, conditions, wipers): (Res<CameraRig>, Res<Conditions>, Res<Wipers>),
    train: Option<Res<Train>>,
    mut flow: Local<Vec2>,
    mut materials: ResMut<Assets<GlassMaterial>>,
    mut screen: Single<(&MeshMaterial3d<GlassMaterial>, &mut Visibility), With<Windscreen>>,
) {
    let (material, visibility) = &mut *screen;
    let shown = has_drops(rig.view, conditions.weather);
    visibility.set_if_neq(if shown {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });
    if !shown {
        return;
    }
    // The wind of driving only pushes at the end that leads.
    let speed = train.map_or(0.0, |t| t.speed * rig.dir()).max(0.0);
    *flow += Vec2::new(1.0, CREEP * (speed - CREEP_FROM).max(0.0)) * time.delta_secs();
    if let Some(mut m) = materials.get_mut(&material.0) {
        let s = &wipers.since;
        m.glass = Glass {
            since: std::array::from_fn(|i| Vec4::from_slice(&s[4 * i..4 * i + 4])),
            wiper: Vec4::new(SWING, BLADE.0, BLADE.1, PIVOT),
            flow: flow.extend(1.0 + STRETCH * speed).extend(0.0),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh_data::test_util::assert_valid;

    fn after(setting: Setting, seconds: f32, fps: f32) -> Wipers {
        let mut w = Wipers::switched(setting);
        for _ in 0..(seconds * fps).round() as usize {
            w.update(1.0 / fps);
        }
        w
    }

    #[test]
    fn every_direction_is_wiped_at_any_frame_rate() {
        for fps in [20.0, 60.0, 144.0] {
            // One stroke to the other side, then all of the way back.
            for (setting, stroke, period) in [
                (Setting::Fast, FAST_STROKE, FAST_STROKE),
                (Setting::Slow, SLOW_STROKE, SLOW_STROKE + REST),
            ] {
                let w = after(setting, stroke + 0.1, fps);
                assert!(
                    w.since.iter().all(|&t| t < stroke + 0.1),
                    "{setting:?} {fps}"
                );
                // Left first.
                assert!(w.since[0] > w.since[40] && !w.to_right);
                let long = after(setting, 12.0 * period, fps);
                let oldest = long.since.iter().copied().fold(0.0, f32::max);
                assert!(oldest <= 2.0 * period + 0.1, "{oldest} {setting:?} {fps}");
            }
            let at = after(Setting::Fast, 30.3, fps).angle();
            assert!((at - after(Setting::Fast, 30.3, 60.0).angle()).abs() < 0.12);
        }
    }

    #[test]
    fn a_long_frame_misses_nothing() {
        let mut w = after(Setting::Fast, 0.3, 60.0);
        w.update(5.0);
        assert!(w.since.iter().all(|&t| t == 0.0));
    }

    #[test]
    fn switched_off_it_parks_and_stays() {
        for i in 0..70 {
            let mut w = after(Setting::Slow, i as f32 * 0.09, 60.0);
            w.setting = Setting::Off;
            let mut last = w.angle();
            for _ in 0..(60.0 * 2.0 * SLOW_STROKE) as usize + 2 {
                w.update(1.0 / 60.0);
                assert!((w.angle() - last).abs() < 0.08, "it jumped");
                last = w.angle();
            }
            assert!(w.is_parked() && w.angle() == -SWING && w.pace() == 0.0);
            let wiped = w.since[30];
            w.update(1.0);
            assert!(w.is_parked() && w.since[30] >= (wiped + 0.99).min(1e6));
            // On again it starts at once.
            w.setting = Setting::Slow;
            w.update(0.1);
            assert!(!w.is_parked());
        }
    }

    #[test]
    fn the_wiper_stays_on_the_glass_and_out_of_the_way() {
        let (glass, arm) = (glass_data(), arm_data());
        assert_valid(&glass, "glass");
        assert_valid(&arm, "arm");
        let to_glass = cab::glass(0.0, 0.0).compute_affine().inverse();
        for i in 0..=40 {
            let place = arm_transform(SWING * (i as f32 / 20.0 - 1.0));
            for p in &arm.positions {
                let on = to_glass.transform_point3(place.transform_point(Vec3::from_array(*p)));
                assert!(on.x.abs() < WINDSCREEN_HALF && on.y < cab::glass_height());
                assert!(on.z < 0.0, "touches the glass or its frame");
            }
        }
        let mut parked = arm;
        for p in &mut parked.positions {
            *p = arm_transform(-SWING)
                .transform_point(Vec3::from_array(*p))
                .to_array();
        }
        for x in [-1.0, 0.0, 1.0] {
            let track = Vec3::new(x, 0.0, -10.0);
            assert!(!parked.crosses(cab::EYE, track));
            // The driver does look through the glass.
            assert!(glass.crosses(cab::EYE, track));
        }
    }

    #[test]
    fn drops_are_seen_from_the_cab_in_rain_only() {
        use CameraView::*;
        for view in [Chase, Cab, Trackside, Orbit] {
            for weather in [Weather::Clear, Weather::Rain, Weather::Fog] {
                let want = view == Cab && weather == Weather::Rain;
                assert_eq!(has_drops(view, weather), want);
            }
        }
    }
}
