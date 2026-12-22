mod buildings;
mod cab;
mod camera;
mod controls;
mod devshot;
mod gradient_posts;
mod ground_textures;
mod hud;
mod lineside;
mod mesh_data;
mod nearby;
mod oncoming;
mod passengers;
mod physics;
mod route;
mod scenery;
mod service;
mod shadows;
mod signal_masts;
mod signals;
mod sound;
mod speed_boards;
mod synth;
mod terrain;
mod textures;
#[allow(dead_code)]
mod track;
mod track_mesh;
mod train;
mod wires;

use std::path::Path;

use bevy::prelude::*;

fn main() {
    if let Some(dir) = std::env::var_os("TRAIN_SIM_SOUNDS") {
        let dir = Path::new(&dir);
        match synth::write_wavs(dir) {
            Ok(()) => println!("wrote the sounds to {}", dir.display()),
            Err(e) => eprintln!("could not write the sounds to {}: {e}", dir.display()),
        }
        return;
    }
    App::new()
        .add_plugins(devshot::default_plugins(Window {
            title: "Train Sim".into(),
            ..default()
        }))
        .init_resource::<controls::Controls>()
        .init_resource::<camera::CameraRig>()
        .init_resource::<train::Step>()
        .init_resource::<signals::Signals>()
        .init_resource::<service::LastDeparture>()
        .add_plugins((
            devshot::plugin,
            sound::plugin,
            ground_textures::plugin,
            shadows::plugin,
        ))
        .add_systems(
            Startup,
            (
                setup,
                cab::spawn_cab,
                hud::spawn_hud,
                hud::spawn_service_hud,
            ),
        )
        .add_systems(
            Update,
            (
                controls::read_keyboard,
                train::drive_train,
                service::update_service.run_if(resource_exists::<service::Service>),
                (
                    oncoming::run_oncoming,
                    oncoming::place_oncoming,
                    oncoming::light_ends,
                )
                    .chain()
                    .run_if(resource_exists::<oncoming::Timetable>),
                (passengers::run_crowd, passengers::place_figures)
                    .chain()
                    .run_if(resource_exists::<passengers::Crowd>),
                train::animate_doors.run_if(resource_exists::<service::Service>),
                train::place_vehicles,
                camera::read_camera_input,
                camera::update_camera,
                (cab::place_cab, cab::move_parts),
                hud::arrange_hud,
                hud::update_hud,
                hud::update_service_hud,
            )
                .chain(),
        )
        .add_systems(
            Update,
            signal_masts::light_lamps.after(service::update_service),
        )
        .run();
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut ground: ResMut<Assets<ground_textures::GroundMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let dir = Path::new(route::ASSET_DIR);
    let loaded = route::load_route(dir).and_then(|(track, route)| {
        Ok((
            track,
            route,
            terrain::Terrain::load(dir)?,
            route::load_features(dir)?,
        ))
    });
    let (track, second) = match loaded {
        Ok((track, route, terrain, features)) => {
            terrain::spawn_terrain(
                &mut commands,
                &mut meshes,
                &mut ground,
                &mut images,
                &terrain,
                &track,
            );
            buildings::spawn_buildings(
                &mut commands,
                &mut meshes,
                &mut materials,
                &mut images,
                &features.buildings,
                &terrain,
            );
            let areas = scenery::spawn_scenery(
                &mut commands,
                &mut meshes,
                &mut materials,
                &mut images,
                &features,
                &route,
                &track,
                &terrain,
            );
            // Without the timetable's stations the line can still be driven freely.
            if let Some(service) =
                service::Service::new(&route, service::Section::default(), service::Leg::Outbound)
            {
                if let Some(timetable) = oncoming::Timetable::new(&route, &track, service.section) {
                    let oncoming = timetable.at(&service);
                    if let Some(second) = oncoming::track(&route) {
                        oncoming::spawn_oncoming(
                            &mut commands,
                            &mut meshes,
                            &mut materials,
                            second,
                            &oncoming,
                        );
                    }
                    commands.insert_resource(oncoming);
                    commands.insert_resource(timetable);
                }
                commands.insert_resource(passengers::Crowd::new(
                    areas,
                    &service,
                    &track,
                    passengers::FIRST_SEED,
                ));
                commands.insert_resource(passengers::Wardrobe::new(&mut meshes, &mut materials));
                commands.insert_resource(service);
            }
            let second = route.second_track.clone();
            commands.insert_resource(route);
            commands.insert_resource(terrain);
            (track, second)
        }
        Err(e) => {
            warn!("could not load the Stavanger - Mariero route ({e}); using the demo loop");
            commands.spawn((
                Mesh3d(meshes.add(Plane3d::default().mesh().size(3200.0, 3200.0))),
                MeshMaterial3d(materials.add(Color::srgb(0.25, 0.4, 0.2))),
                Transform::from_xyz(0.0, -0.06, 0.0),
            ));
            (track::Track::demo_loop(), None)
        }
    };
    let tracks: Vec<_> = std::iter::once(&track).chain(&second).collect();
    track_mesh::spawn_tracks(
        &mut commands,
        &mut meshes,
        &mut materials,
        &mut images,
        &tracks,
    );
    // Start with the tail 10 m from the buffer stop at Stavanger S, facing Mariero.
    let head_s = train::head_limits(&track).map_or(130.0, |_| train::start_head());
    let train = train::Train { head_s, speed: 0.0 };
    train::spawn_train(&mut commands, &mut meshes, &mut materials, &track, &train);

    // Low westerly afternoon sun.
    commands.spawn((
        DirectionalLight {
            shadow_maps_enabled: true,
            illuminance: 9000.0,
            ..default()
        },
        Transform::from_xyz(-60.0, 35.0, 25.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    // Sky light, so that shaded cuttings and walls keep their detail.
    commands.insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.80, 0.88, 1.0),
        brightness: 900.0,
        ..default()
    });
    // Camera (positioned every frame by `camera::update_camera`). Haze hides the terrain edge.
    commands.spawn((
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection {
            fov: 60.0_f32.to_radians(),
            far: 8000.0,
            ..default()
        }),
        DistanceFog {
            color: Color::srgb(0.70, 0.76, 0.82),
            directional_light_color: Color::srgba(1.0, 0.92, 0.75, 0.4),
            directional_light_exponent: 20.0,
            falloff: FogFalloff::Linear {
                start: 1500.0,
                end: 4500.0,
            },
        },
    ));
    commands.insert_resource(ClearColor(Color::srgb(0.70, 0.76, 0.82)));
    commands.insert_resource(track);
    commands.insert_resource(train);
}
