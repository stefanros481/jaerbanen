mod buildings;
mod cab;
mod camera;
mod conditions;
mod controls;
mod devshot;
mod gradient_posts;
mod ground_textures;
mod hud;
mod lamps;
mod lineside;
mod mesh_data;
mod nearby;
mod oncoming;
mod passengers;
mod physics;
mod rain;
mod route;
mod scenery;
mod service;
mod shadows;
mod signal_masts;
mod signals;
mod sky;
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
        .init_resource::<conditions::Conditions>()
        .init_resource::<service::LastDeparture>()
        .add_plugins((
            devshot::plugin,
            sound::plugin,
            ground_textures::plugin,
            shadows::plugin,
            lamps::plugin,
            rain::plugin,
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
                (conditions::choose, service::update_service)
                    .chain()
                    .run_if(resource_exists::<service::Service>),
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
        .add_systems(Update, sky::repaint.after(conditions::choose))
        .run();
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut ground: ResMut<Assets<ground_textures::GroundMaterial>>,
    mut images: ResMut<Assets<Image>>,
    conditions: Res<conditions::Conditions>,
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

    let look = conditions.look();
    let sky = sky::spawn_sky(&mut commands, &mut images, &look);
    // Camera (positioned every frame by `camera::update_camera`).
    commands.spawn((
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection {
            fov: 60.0_f32.to_radians(),
            far: sky::draw_distance(&look),
            ..default()
        }),
        sky,
    ));
    commands.insert_resource(track);
    commands.insert_resource(train);
}
