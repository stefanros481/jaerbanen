mod controls;
mod hud;
mod mesh_data;
mod physics;
#[allow(dead_code)]
mod track;
mod track_mesh;
mod train;

use bevy::prelude::*;

fn main() {
    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Train Sim".into(),
                ..default()
            }),
            ..default()
        }))
        .init_resource::<controls::Controls>()
        .add_systems(Startup, (setup, hud::spawn_hud))
        .add_systems(
            Update,
            (
                controls::read_keyboard,
                train::drive_train,
                train::place_vehicles,
                follow_camera,
                hud::update_hud,
            )
                .chain(),
        )
        .run();
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let track = track::Track::demo_loop();
    track_mesh::spawn_track(
        &mut commands,
        &mut meshes,
        &mut materials,
        &mut images,
        &track,
    );
    let train = train::Train {
        head_s: 130.0,
        speed: 0.0,
    };
    train::spawn_train(&mut commands, &mut meshes, &mut materials, &track, &train);

    // Ground (just below the ballast base to avoid z-fighting)
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(3200.0, 3200.0))),
        MeshMaterial3d(materials.add(Color::srgb(0.25, 0.4, 0.2))),
        Transform::from_xyz(0.0, -0.06, 0.0),
    ));
    // Sun
    commands.spawn((
        DirectionalLight {
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(30.0, 50.0, 20.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    // Camera (positioned every frame by `follow_camera`)
    commands.spawn(Camera3d::default());
    commands.insert_resource(track);
    commands.insert_resource(train);
}

/// Temporary demo camera: rides alongside the locomotive so the train stays in view.
/// Replaced by the chase camera in a later step.
fn follow_camera(
    train: Res<train::Train>,
    track: Res<track::Track>,
    mut camera: Single<&mut Transform, With<Camera3d>>,
) {
    let (pos, rot) = train::vehicle_pose(
        &track,
        train.head_s - train::LOCO_LENGTH / 2.0,
        train::LOCO_BOGIE_HALF,
    );
    let eye = pos + rot * Vec3::new(14.0, 5.0, 8.0);
    let target = pos + rot * Vec3::new(0.0, 2.0, 22.0);
    **camera = Transform::from_translation(eye).looking_at(target, Vec3::Y);
}
