#[allow(dead_code)]
mod track;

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
) {
    // Ground
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(500.0, 500.0))),
        MeshMaterial3d(materials.add(Color::srgb(0.25, 0.4, 0.2))),
    ));
    // Placeholder cube until the train exists
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(2.0, 2.0, 8.0))),
        MeshMaterial3d(materials.add(Color::srgb(0.7, 0.1, 0.1))),
        Transform::from_xyz(0.0, 1.0, 0.0),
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
        Transform::from_xyz(-15.0, 8.0, 20.0).looking_at(Vec3::new(0.0, 1.0, 0.0), Vec3::Y),
    ));
}
