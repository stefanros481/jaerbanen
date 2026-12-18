mod camera;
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
        .init_resource::<camera::CameraRig>()
        .add_systems(Startup, (setup, hud::spawn_hud))
        .add_systems(
            Update,
            (
                controls::read_keyboard,
                train::drive_train,
                train::place_vehicles,
                camera::read_camera_input,
                camera::update_camera,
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
    // Camera (positioned every frame by `camera::update_camera`). Far plane covers the whole ground.
    commands.spawn((
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection {
            fov: 60.0_f32.to_radians(),
            far: 4000.0,
            ..default()
        }),
    ));
    commands.insert_resource(track);
    commands.insert_resource(train);
}
