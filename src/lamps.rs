//! Lamps and lit windows at dusk and at night, and what shines through the haze.
//!
//! Whatever glows registers its material as [`Switched`] when it is spawned. The materials are
//! only touched when the conditions change, so all this costs nothing per frame.

use bevy::prelude::*;

use crate::camera::{self, CameraRig, anchor};
use crate::conditions::{Conditions, TimeOfDay, Weather};
use crate::facade::FacadeMaterial;
use crate::track::Track;
use crate::train::{OwnEndLight, Train};

/// A material that depends on the conditions.
#[derive(Component)]
pub struct Switched<M: Asset = StandardMaterial> {
    pub material: Handle<M>,
    pub glow: Glow,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Glow {
    /// A light that is always on and seen from afar, of this colour.
    Beacon(LinearRgba),
    /// Seen by the light it sends back: dimmer when there is less of it.
    Sign,
    /// Lit when it is dark, in this colour.
    Lit(LinearRgba),
}

/// Warm light through the windows of the trains.
pub const TRAIN_WINDOWS: LinearRgba = LinearRgba::rgb(0.80, 0.62, 0.36);
/// The heads of the lamps on the platforms.
const LAMP_HEAD: LinearRgba = LinearRgba::rgb(1.5, 1.15, 0.65);
const LAMP_LIGHT: Color = Color::srgb(1.0, 0.86, 0.64);

/// Lumens, for the fixed exposure of the camera.
const LAMP_LUMENS: f32 = 170_000.0;
const HEADLIGHT_LUMENS: f32 = 60_000_000.0;
/// How far they light things (m). With neither light nor range they cost nothing.
const LAMP_RANGE: f32 = 15.0;
const HEADLIGHT_RANGE: f32 = 320.0;
/// Platform lamps further away than this only glow (m): their light on the ground would hardly
/// be seen, and few lights at once are cheap.
const LAMPS_NEAR: f32 = 350.0;
/// Where the beam starts: height above the rails, and in front of the train (m).
const BEAM_FROM: (f32, f32) = (3.2, 0.4);
/// How far down it points (radians).
const BEAM_TILT: f32 = 0.035;

/// The light on the ground of a lamp on a platform.
#[derive(Component)]
pub struct PlatformLight;

/// The beam in front of a train.
#[derive(Component)]
pub struct Headlight;

/// ... of the player's train, which has to be seen from the cab as well. The vehicle around the
/// cab is hidden, so the beam does not belong to it.
#[derive(Component)]
struct OwnHeadlight;

pub fn plugin(app: &mut App) {
    app.add_systems(Startup, spawn_own_headlight).add_systems(
        Update,
        (
            (switch, switch_facades).run_if(resource_changed::<Conditions>),
            place_own_headlight.after(camera::update_camera),
            light_near_lamps.after(camera::update_camera),
            light_own_ends.after(camera::update_camera),
        ),
    );
}

/// Whether lamps and windows are lit.
fn is_dark(conditions: Conditions) -> bool {
    conditions.time != TimeOfDay::Day
}

/// Gives a material what it needs in these conditions.
fn apply(material: &mut StandardMaterial, glow: Glow, conditions: Conditions) {
    let colour = |c: LinearRgba, k: f32| LinearRgba::rgb(c.red * k, c.green * k, c.blue * k);
    match glow {
        Glow::Beacon(c) => {
            // In the open without haze: a light is as bright far away. Else it fades, but
            // starts out brighter than anything around it and so is seen for longer.
            let strength = match conditions.weather {
                Weather::Clear => 1.0,
                Weather::Rain => 1.3,
                Weather::Fog => 2.6,
            };
            material.fog_enabled = conditions.weather != Weather::Clear;
            material.base_color = colour(c, strength).into();
        }
        Glow::Sign => {
            let strength = match conditions.time {
                TimeOfDay::Day => 1.0,
                TimeOfDay::Dusk => 0.55,
                TimeOfDay::Night => 0.32,
            };
            material.base_color = colour(LinearRgba::WHITE, strength).into();
        }
        Glow::Lit(c) => {
            let strength = match conditions.time {
                TimeOfDay::Day => 0.0,
                TimeOfDay::Dusk => 0.8,
                TimeOfDay::Night => 1.0,
            };
            material.emissive = colour(c, strength);
        }
    }
}

fn switch(
    conditions: Res<Conditions>,
    switched: Query<&Switched>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut lamps: Query<&mut PointLight, With<PlatformLight>>,
    mut beams: Query<&mut SpotLight, With<Headlight>>,
) {
    for s in &switched {
        if let Some(mut material) = materials.get_mut(&s.material) {
            apply(&mut material, s.glow, *conditions);
        }
    }
    let on = f32::from(is_dark(*conditions));
    for mut lamp in &mut lamps {
        (lamp.intensity, lamp.range) = (on * LAMP_LUMENS, on * LAMP_RANGE);
    }
    for mut beam in &mut beams {
        (beam.intensity, beam.range) = (on * HEADLIGHT_LUMENS, on * HEADLIGHT_RANGE);
    }
}

/// The same for the windows of buildings.
fn switch_facades(
    conditions: Res<Conditions>,
    switched: Query<&Switched<FacadeMaterial>>,
    mut materials: ResMut<Assets<FacadeMaterial>>,
) {
    for s in &switched {
        if let Some(mut material) = materials.get_mut(&s.material) {
            apply(&mut material.base, s.glow, *conditions);
        }
    }
}

/// Adds the material of a light that is always on. It is unlit and without haze: a light is as
/// bright in the shade and far away.
pub fn beacon(
    commands: &mut Commands,
    materials: &mut Assets<StandardMaterial>,
    colour: LinearRgba,
) -> Handle<StandardMaterial> {
    let material = materials.add(StandardMaterial {
        base_color: colour.into(),
        unlit: true,
        fog_enabled: false,
        ..default()
    });
    commands.spawn(Switched {
        material: material.clone(),
        glow: Glow::Beacon(colour),
    });
    material
}

/// The material of the glowing heads of the platform lamps.
pub fn lamp_head_material() -> StandardMaterial {
    StandardMaterial {
        base_color: Color::srgb(0.75, 0.75, 0.72),
        perceptual_roughness: 0.4,
        ..default()
    }
}

pub fn lamp_head_glow() -> Glow {
    Glow::Lit(LAMP_HEAD)
}

/// The light of a platform lamp, off until [`switch`] runs.
pub fn platform_light() -> impl Bundle {
    (
        PlatformLight,
        PointLight {
            color: LAMP_LIGHT,
            intensity: 0.0,
            range: 0.0,
            radius: 0.1,
            shadow_maps_enabled: false,
            ..default()
        },
    )
}

/// The beam of a train whose end is `half_length` in front of the origin, towards -Z.
pub fn headlight(half_length: f32) -> impl Bundle {
    (
        Headlight,
        SpotLight {
            color: Color::srgb(1.0, 0.94, 0.82),
            intensity: 0.0,
            range: 0.0,
            shadow_maps_enabled: false,
            outer_angle: 0.24,
            inner_angle: 0.04,
            ..default()
        },
        beam_from(half_length),
    )
}

fn beam_from(half_length: f32) -> Transform {
    Transform::from_xyz(0.0, BEAM_FROM.0, -half_length - BEAM_FROM.1)
        .with_rotation(Quat::from_rotation_x(-BEAM_TILT))
}

fn spawn_own_headlight(mut commands: Commands) {
    commands.spawn((OwnHeadlight, headlight(0.0)));
}

fn place_own_headlight(
    track: Res<Track>,
    train: Res<Train>,
    rig: Res<CameraRig>,
    mut beam: Single<&mut Transform, With<OwnHeadlight>>,
) {
    let a = anchor(&track, &train, rig.dir());
    let end = Transform::from_translation(a.pos).with_rotation(a.rot);
    **beam = end * beam_from(a.half_length);
}

/// White in front and red behind, whichever way the train goes.
fn light_own_ends(rig: Res<CameraRig>, mut lights: Query<(&OwnEndLight, &mut Visibility)>) {
    for (light, mut visibility) in &mut lights {
        visibility.set_if_neq(if light.dir == rig.dir() {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

fn light_near_lamps(
    conditions: Res<Conditions>,
    camera: Single<&Transform, With<Camera3d>>,
    mut lamps: Query<(&Transform, &mut Visibility), With<PlatformLight>>,
) {
    let dark = is_dark(*conditions);
    for (lamp, mut visibility) in &mut lamps {
        let near = lamp.translation.distance(camera.translation) < LAMPS_NEAR;
        visibility.set_if_neq(if dark && near {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::CameraView;
    use bevy::ecs::system::RunSystemOnce;

    fn applied(glow: Glow, time: TimeOfDay, weather: Weather) -> StandardMaterial {
        let mut m = StandardMaterial::default();
        apply(&mut m, glow, Conditions { time, weather });
        m
    }

    #[test]
    fn windows_of_buildings_are_lit_only_when_it_is_dark() {
        for time in [TimeOfDay::Day, TimeOfDay::Dusk, TimeOfDay::Night] {
            let mut world = World::new();
            world.insert_resource(Conditions {
                time,
                weather: Weather::Clear,
            });
            let mut materials = Assets::<FacadeMaterial>::default();
            let material = materials.add(crate::facade::facade_material(
                &mut Assets::default(),
                StandardMaterial::default(),
            ));
            world.insert_resource(materials);
            world.spawn(Switched {
                material: material.clone(),
                glow: Glow::Lit(LinearRgba::WHITE),
            });
            world.run_system_once(switch_facades).unwrap();
            let materials = world.resource::<Assets<FacadeMaterial>>();
            let light = materials.get(&material).unwrap().base.emissive.red;
            assert_eq!(light > 0.0, time != TimeOfDay::Day, "{time:?}");
        }
    }

    #[test]
    fn beacons_are_as_bright_at_night_and_fade_only_in_bad_weather() {
        let red = Glow::Beacon(LinearRgba::rgb(1.1, 0.0, 0.0));
        let at = |time, weather| applied(red, time, weather);
        let day = at(TimeOfDay::Day, Weather::Clear);
        assert!(!day.fog_enabled);
        assert_eq!(day.base_color.to_linear(), LinearRgba::rgb(1.1, 0.0, 0.0));
        let night = at(TimeOfDay::Night, Weather::Clear);
        assert_eq!(night.base_color, day.base_color);
        let fog = at(TimeOfDay::Day, Weather::Fog);
        assert!(fog.fog_enabled && fog.base_color.to_linear().red > 2.0);
    }

    #[test]
    fn windows_are_lit_and_signs_dimmer_when_it_is_dark() {
        for weather in [Weather::Clear, Weather::Rain, Weather::Fog] {
            let window = |t| applied(Glow::Lit(TRAIN_WINDOWS), t, weather).emissive.red;
            assert_eq!(window(TimeOfDay::Day), 0.0);
            assert!(window(TimeOfDay::Dusk) > 0.5 && window(TimeOfDay::Night) > 0.5);
            let sign = |t| applied(Glow::Sign, t, weather).base_color.to_linear().red;
            assert_eq!(sign(TimeOfDay::Day), 1.0);
            assert!(sign(TimeOfDay::Dusk) > sign(TimeOfDay::Night));
        }
    }

    #[test]
    fn the_beam_leads_the_train_both_ways_in_every_view() {
        let mut world = World::new();
        let dir = std::path::Path::new(crate::route::ASSET_DIR);
        let (track, _) = crate::route::load_route(dir).unwrap();
        world.insert_resource(Train {
            head_s: 2000.0,
            speed: 0.0,
        });
        world.run_system_once(spawn_own_headlight).unwrap();
        for back in [false, true] {
            let mut rig = CameraRig::default();
            if back {
                rig.face(-1.0);
            }
            let front = world.resource::<Train>().leading_s(rig.dir());
            let (at, along) = (track.position(front), track.tangent(front) * rig.dir());
            world.insert_resource(rig);
            world.insert_resource(track.clone());
            for _ in 0..4 {
                world.run_system_once(place_own_headlight).unwrap();
                let beam = *world
                    .query_filtered::<&Transform, With<OwnHeadlight>>()
                    .single(&world)
                    .unwrap();
                let ahead = (beam.translation - at).dot(along);
                assert!((0.2..1.0).contains(&ahead), "{ahead} m ahead");
                assert!(beam.forward().dot(along) > 0.99);
                world.resource_mut::<CameraRig>().cycle_view();
            }
            assert_eq!(world.resource::<CameraRig>().view, CameraView::Chase);
        }
    }
}
