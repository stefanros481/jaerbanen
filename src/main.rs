#[allow(dead_code)]
mod track;
mod track_mesh;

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
        .add_systems(Startup, setup)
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
    let start = track.position(0.0);
    let forward = track.tangent(0.0);

    // Ground (just below the ballast base to avoid z-fighting)
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(1500.0, 1500.0))),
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
    // Camera
    commands.spawn((
        Camera3d::default(),
        Transform::from_translation(start - forward * 20.0 + Vec3::Y * 5.0)
            .looking_at(start + forward * 40.0, Vec3::Y),
    ));
    commands.insert_resource(track);
}
