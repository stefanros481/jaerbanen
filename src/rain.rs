//! Falling rain around the camera, and the wet ground.
//!
//! The rain is one mesh that never changes: `rain.wesl` moves the streaks. The ground gets
//! darker and shinier through the materials it already has.

use bevy::asset::{RenderAssetUsages, embedded_asset};
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

use crate::camera::{CameraRig, CameraView, update_camera};
use crate::conditions::{Conditions, Look, Weather};
use crate::ground_textures::GroundMaterial;
use crate::mesh_data::hash01;
use crate::sky::tone_map;
use crate::track::Track;
use crate::train::Train;

const STREAKS: u32 = 7000;
/// Sides of the box that is filled with rain (m).
const BOX: Vec3 = Vec3::new(30.0, 22.0, 30.0);
/// How the drops fall, in a light wind (m/s).
const FALL: Vec3 = Vec3::new(0.9, -9.0, 0.5);
/// Drops are seen as streaks as long as their way in this time (s).
const EXPOSURE: f32 = 1.0 / 45.0;
const OPACITY: f32 = 0.55;
/// Drops are a little brighter than the haze behind them.
const BRIGHTNESS: f32 = 1.25;
/// No streaks closer to the camera than this (m). In the cab it keeps the rain out.
const NEAR_OUTSIDE: f32 = 0.8;
const NEAR_CAB: f32 = 3.6;

#[derive(Clone, Copy, Debug, Default, ShaderType)]
struct Streaks {
    fallen: Vec4,
    streak: Vec4,
    size: Vec4,
    colour: Vec4,
}

#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
struct RainMaterial {
    #[uniform(0)]
    streaks: Streaks,
}

impl Material for RainMaterial {
    fn vertex_shader() -> ShaderRef {
        "embedded://jaerbanen/rain.wesl".into()
    }

    fn fragment_shader() -> ShaderRef {
        Self::vertex_shader()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }
}

#[derive(Component)]
struct Rain;

/// What a surface is like when it is wet.
#[derive(Clone, Copy, Debug)]
pub struct Wet {
    /// Share of its colour that is left.
    pub colour: f32,
    pub roughness: f32,
}

pub const WET_GROUND: Wet = wet(0.70, 0.72);
pub const WET_ASPHALT: Wet = wet(0.55, 0.34);
pub const WET_PAVING: Wet = wet(0.60, 0.32);
pub const WET_BALLAST: Wet = wet(0.60, 0.82);
pub const WET_SLEEPERS: Wet = wet(0.60, 0.80);

const fn wet(colour: f32, roughness: f32) -> Wet {
    Wet { colour, roughness }
}

/// Materials that the rain changes. Spawned as an entity of its own for each of them.
#[derive(Component)]
pub struct Soaks<M: Asset> {
    material: Handle<M>,
    wet: Wet,
    /// Colour and roughness when dry, once it has been wet.
    dry: Option<(Color, f32)>,
}

impl<M: Asset> Soaks<M> {
    pub fn new(material: &Handle<M>, wet: Wet) -> Self {
        Self {
            material: material.clone(),
            wet,
            dry: None,
        }
    }

    fn set(&mut self, m: &mut StandardMaterial, raining: bool) {
        let (colour, roughness) = *self
            .dry
            .get_or_insert((m.base_color, m.perceptual_roughness));
        (m.base_color, m.perceptual_roughness) = if raining {
            let c = colour.to_linear() * self.wet.colour;
            (c.with_alpha(colour.alpha()).into(), self.wet.roughness)
        } else {
            (colour, roughness)
        };
    }
}

pub fn plugin(app: &mut App) {
    embedded_asset!(app, "rain.wesl");
    app.add_plugins(MaterialPlugin::<RainMaterial>::default())
        .add_systems(Startup, spawn_rain)
        .add_systems(
            Update,
            (
                soak.run_if(resource_changed::<Conditions>),
                fall.after(update_camera),
            ),
        );
}

/// Four corners for each streak, all at its place in the box from 0 to 1.
fn streaks_mesh() -> Mesh {
    let (mut places, mut uvs, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..STREAKS {
        let place = [0, 1, 2].map(|k| hash01(i, k, 110));
        for uv in [[-1.0_f32, 0.0_f32], [1.0, 0.0], [1.0, 1.0], [-1.0, 1.0]] {
            places.push(place);
            uvs.push(uv);
        }
        indices.extend([0, 1, 2, 0, 2, 3].map(|k| 4 * i + k));
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, places)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
    .with_inserted_indices(Indices::U32(indices))
}

fn spawn_rain(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<RainMaterial>>,
) {
    commands.spawn((
        Rain,
        Mesh3d(meshes.add(streaks_mesh())),
        MeshMaterial3d(materials.add(RainMaterial {
            streaks: Streaks::default(),
        })),
        Visibility::Hidden,
        NoFrustumCulling,
        NotShadowCaster,
        NotShadowReceiver,
    ));
}

/// The streaks as seen by a camera that moves with `velocity` (m/s).
fn streaks(look: &Look, fallen: Vec3, velocity: Vec3, in_cab: bool) -> Streaks {
    let near = if in_cab { NEAR_CAB } else { NEAR_OUTSIDE };
    // Not lit by the scene, so the tone mapping has to be done here, as for the sky.
    let colour = tone_map(look.haze * BRIGHTNESS);
    Streaks {
        fallen: fallen.extend(0.0),
        streak: ((FALL - velocity) * EXPOSURE).extend(near),
        size: BOX.extend(0.0),
        colour: colour.extend(OPACITY),
    }
}

/// Lets the rain fall, and shows it only when it rains.
fn fall(
    time: Res<Time>,
    conditions: Res<Conditions>,
    rig: Res<CameraRig>,
    (track, train): (Option<Res<Track>>, Option<Res<Train>>),
    mut fallen: Local<Vec3>,
    mut materials: ResMut<Assets<RainMaterial>>,
    mut rain: Single<(&MeshMaterial3d<RainMaterial>, &mut Visibility), With<Rain>>,
) {
    let raining = conditions.weather == Weather::Rain;
    let (material, visibility) = &mut *rain;
    visibility.set_if_neq(if raining {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });
    if !raining {
        return;
    }
    *fallen = (*fallen + FALL * time.delta_secs()).rem_euclid(BOX);
    // From the train, not the camera, which jumps when the view changes. Beside the track the
    // camera stands still.
    let velocity = match (track, train) {
        (Some(track), Some(train)) if rig.view != CameraView::Trackside => {
            track.tangent(train.leading_s(rig.dir())) * train.speed
        }
        _ => Vec3::ZERO,
    };
    if let Some(mut m) = materials.get_mut(&material.0) {
        let in_cab = rig.view == CameraView::Cab;
        m.streaks = streaks(&conditions.look(), *fallen, velocity, in_cab);
    }
}

/// Makes the ground wet, or dry again.
fn soak(
    conditions: Res<Conditions>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut grounds: ResMut<Assets<GroundMaterial>>,
    mut surfaces: Query<&mut Soaks<StandardMaterial>>,
    mut terrain: Query<&mut Soaks<GroundMaterial>>,
) {
    let raining = conditions.weather == Weather::Rain;
    for mut s in &mut surfaces {
        // What has never been wet is left alone.
        if (raining || s.dry.is_some())
            && let Some(mut m) = materials.get_mut(&s.material.clone())
        {
            s.set(&mut m, raining);
        }
    }
    for mut s in &mut terrain {
        if (raining || s.dry.is_some())
            && let Some(mut m) = grounds.get_mut(&s.material.clone())
        {
            s.set(&mut m.base, raining);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;

    #[test]
    fn the_ground_gets_wet_and_exactly_as_dry_as_before() {
        let mut world = World::new();
        let dry = StandardMaterial {
            base_color: Color::srgb(0.30, 0.20, 0.13),
            perceptual_roughness: 0.9,
            ..default()
        };
        let mut materials = Assets::<StandardMaterial>::default();
        let handle = materials.add(dry.clone());
        world.insert_resource(materials);
        world.init_resource::<Assets<GroundMaterial>>();
        world.spawn(Soaks::new(&handle, WET_SLEEPERS));
        let mut after = |weather| {
            world.insert_resource(Conditions {
                weather,
                ..default()
            });
            world.run_system_once(soak).unwrap();
            let materials = world.resource::<Assets<StandardMaterial>>();
            let m = materials.get(&handle).unwrap();
            (m.base_color, m.perceptual_roughness)
        };
        let was = (dry.base_color, dry.perceptual_roughness);
        assert_eq!(after(Weather::Clear), was);
        for _ in 0..2 {
            let (colour, roughness) = after(Weather::Rain);
            assert!(colour.to_linear().red < was.0.to_linear().red * 0.7);
            assert!(roughness < was.1);
            // Twice as much rain does not make it wetter.
            assert_eq!(after(Weather::Rain), (colour, roughness));
            assert_eq!(after(Weather::Fog), was);
        }
    }

    #[test]
    fn rain_slants_towards_a_moving_camera_and_stays_out_of_the_cab() {
        let look = Conditions::parse(None, Some("rain")).look();
        let still = streaks(&look, Vec3::ZERO, Vec3::ZERO, false);
        assert!(still.streak.y < 0.0 && still.streak.x.abs() < 0.2 * still.streak.y.abs());
        let driving = streaks(&look, Vec3::ZERO, Vec3::X * 28.0, true);
        assert!(driving.streak.x < 2.0 * driving.streak.y);
        // Further than from the driver's eye to the windscreen.
        assert!(driving.streak.w > crate::cab::EYE.z.abs());
    }

    #[test]
    fn rain_is_not_a_light_at_night() {
        let bright = |time| {
            let look = Conditions::parse(Some(time), Some("rain")).look();
            streaks(&look, Vec3::ZERO, Vec3::ZERO, false).colour.y
        };
        assert!(bright("night") < 0.1 && bright("night") < 0.2 * bright("day"));
    }

    #[test]
    fn streaks_fill_the_box() {
        let mesh = streaks_mesh();
        assert_eq!(mesh.count_vertices(), 4 * STREAKS as usize);
        let mut full = [0; 8];
        for i in 0..STREAKS {
            let half = |k| usize::from(hash01(i, k, 110) >= 0.5) << k;
            full[half(0) + half(1) + half(2)] += 1;
        }
        let even = STREAKS / 8;
        assert!(
            full.iter()
                .all(|n| (even * 8 / 10..even * 12 / 10).contains(n))
        );
    }
}
