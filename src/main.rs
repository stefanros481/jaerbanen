mod best;
mod buildings;
mod cab;
mod camera;
mod conditions;
mod controls;
mod devshot;
mod facade;
mod gradient_posts;
mod ground_textures;
mod hud;
mod input;
mod lamps;
mod lineside;
mod mesh_data;
mod nearby;
mod oncoming;
mod passengers;
mod pause;
mod physics;
mod rain;
mod route;
mod saved;
mod scenery;
mod service;
mod settings;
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
mod trees;
mod wipers;
mod wires;

use std::path::Path;

use bevy::camera::ShadowLodOrigin;
use bevy::pbr::ScreenSpaceTransmission;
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
    let mut app = App::new();
    app.add_plugins(devshot::default_plugins(Window {
        title: "Jærbanen".into(),
        ..default()
    }));
    // After the log is there, for trouble with the file. The window starts small even if it is
    // to fill the screen, or it would not know its size when it leaves that again.
    let settings = settings::Settings::of_user();
    app.init_resource::<controls::Controls>()
        .init_resource::<camera::CameraRig>()
        .init_resource::<train::Step>()
        .init_resource::<signals::Signals>()
        .insert_resource(settings.conditions())
        .insert_resource(settings)
        .init_resource::<sky::Shown>()
        .init_resource::<service::LastDeparture>()
        .add_plugins((
            devshot::plugin,
            sound::plugin,
            ground_textures::plugin,
            facade::plugin,
            shadows::plugin,
            lamps::plugin,
            rain::plugin,
            settings::plugin,
            pause::plugin,
            best::plugin,
            wipers::plugin,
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
        .add_plugins(play)
        .add_systems(
            Update,
            signal_masts::light_lamps.after(service::update_service),
        )
        .add_systems(
            Update,
            (
                sky::repaint.after(conditions::choose),
                sky::draw_as_set
                    .after(settings::read_menu)
                    .run_if(resource_changed::<settings::Settings>),
                // In the same frame as the shadows.
                trees::shade_leaves
                    .after(sky::repaint)
                    .after(sky::draw_as_set),
            ),
        )
        .run();
}

/// The game itself, step by step. It stands still during a pause and in the settings.
fn play(app: &mut App) {
    app.add_systems(Update, pause::read_pause).add_systems(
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
            (cab::place_cab, cab::move_parts, wipers::run),
            hud::arrange_hud,
            hud::update_hud,
            hud::update_service_hud,
        )
            .chain()
            .after(pause::read_pause)
            .run_if(pause::is_running)
            .run_if(settings::keys_are_free),
    );
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut ground: ResMut<Assets<ground_textures::GroundMaterial>>,
    mut facades: ResMut<Assets<facade::FacadeMaterial>>,
    mut images: ResMut<Assets<Image>>,
    (conditions, settings): (Res<conditions::Conditions>, Res<settings::Settings>),
) {
    let mut train = None;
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
                &mut facades,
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
            if let Some(service) = service::Service::first(&route, settings.section()) {
                let at_start = train::Train {
                    head_s: service.stop().head_s,
                    speed: 0.0,
                };
                train = Some(at_start);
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
            warn!("could not load the Stavanger - Bryne route ({e}); using the demo loop");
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
    // Without a service, start with the tail 10 m from the buffer stop at Stavanger S.
    let train = train.unwrap_or_else(|| train::Train {
        head_s: train::head_limits(&track).map_or(130.0, |_| train::start_head()),
        speed: 0.0,
    });
    train::spawn_train(&mut commands, &mut meshes, &mut materials, &track, &train);

    let look = conditions.look();
    let sky = sky::spawn_sky(&mut commands, &mut images, &look);
    // Camera (positioned every frame by `camera::update_camera`).
    commands.spawn((
        Camera3d::default(),
        // Trees cast the shadows of what is seen of them, in pictures without a window too.
        ShadowLodOrigin,
        Projection::Perspective(PerspectiveProjection {
            fov: 60.0_f32.to_radians(),
            far: sky::draw_distance(&look),
            ..default()
        }),
        sky,
        // Lets the drops on the windscreen show what is behind them. Always there, as adding it
        // later would build every pipeline anew; it costs nothing while no drops are drawn.
        ScreenSpaceTransmission::default(),
    ));
    commands.insert_resource(track);
    commands.insert_resource(train);
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
    use bevy::time::TimeUpdateStrategy;
    use bevy::window::WindowFocused;

    use super::*;
    use crate::pause::Paused;
    use crate::service::{Leg, Phase, Section, Service};
    use crate::train::Train;

    /// The game without a window or landscape, on the way from Stavanger to Mariero.
    fn game() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                16,
            )))
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<AccumulatedMouseMotion>()
            .init_resource::<AccumulatedMouseScroll>()
            .add_message::<WindowFocused>()
            .init_resource::<controls::Controls>()
            .init_resource::<camera::CameraRig>()
            .init_resource::<train::Step>()
            .init_resource::<signals::Signals>()
            .init_resource::<conditions::Conditions>()
            .init_resource::<service::LastDeparture>()
            .init_resource::<best::BestResults>()
            .init_resource::<wipers::Wipers>()
            .init_resource::<settings::Settings>()
            .add_plugins((play, pause::plugin, settings::plugin))
            .add_systems(
                Startup,
                (cab::spawn_cab, hud::spawn_hud, hud::spawn_service_hud),
            );
        let (track, route) = route::load_route(Path::new(route::ASSET_DIR)).unwrap();
        let mut service = Service::new(&route, Section::North, Leg::Outbound).unwrap();
        let timetable = oncoming::Timetable::new(&route, &track, service.section).unwrap();
        let areas = passengers::test_util::real_areas();
        let crowd = passengers::Crowd::new(areas, &service, &track, 4);
        app.world_mut()
            .resource_scope(|world, mut meshes: Mut<Assets<Mesh>>| {
                let mut materials = world.resource_mut::<Assets<StandardMaterial>>();
                let wardrobe = passengers::Wardrobe::new(&mut meshes, &mut materials);
                world.insert_resource(wardrobe);
            });
        (service.phase, service.doors, service.at) = (Phase::Running, 0.0, 1);
        app.insert_resource(timetable.at(&service))
            .insert_resource(timetable)
            .insert_resource(crowd)
            .insert_resource(service)
            .insert_resource(Train {
                head_s: 700.0,
                speed: 15.0,
            })
            .insert_resource(track)
            .insert_resource(route);
        app.world_mut().spawn(Camera3d::default());
        app.update();
        app
    }

    /// One frame with these keys newly pressed.
    fn press(app: &mut App, keys: &[KeyCode]) {
        let mut input = ButtonInput::default();
        keys.iter().for_each(|k| input.press(*k));
        app.insert_resource(input);
        app.update();
        app.insert_resource(ButtonInput::<KeyCode>::default());
    }

    /// Everything that could change, as text.
    fn state(app: &App) -> String {
        let world = app.world();
        let people = &world.resource::<passengers::Crowd>().people;
        let people: Vec<_> = people.iter().map(|p| (p.id, p.pos)).collect();
        format!(
            "{:?} {:?} {:?} {:?} {:?} {:?} {people:?}",
            world.resource::<Train>(),
            world.resource::<Service>(),
            world.resource::<controls::Controls>(),
            world.resource::<signals::Signals>(),
            world.resource::<oncoming::Oncoming>(),
            world.resource::<conditions::Conditions>(),
        )
    }

    fn paused(app: &App) -> bool {
        app.world().resource::<Paused>().0
    }

    #[test]
    fn holding_keys_through_a_pause_moves_the_lever_but_does_not_change_the_view() {
        use camera::{CameraRig, CameraView};
        let mut app = game();
        press(&mut app, &[KeyCode::Escape]);
        let hold = |app: &mut App, more: &[KeyCode]| {
            let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            keys.clear();
            for key in more {
                keys.press(*key);
            }
            app.update();
        };
        hold(&mut app, &[KeyCode::KeyW, KeyCode::KeyC]);
        assert!(paused(&app));
        hold(&mut app, &[KeyCode::NumpadEnter]);
        assert!(!paused(&app));
        // Time starts again on the next frame.
        hold(&mut app, &[]);
        assert!(app.world().resource::<controls::Controls>().throttle > 0.0);
        assert_eq!(app.world().resource::<CameraRig>().view, CameraView::Chase);
        press(&mut app, &[KeyCode::KeyC]);
        assert_eq!(app.world().resource::<CameraRig>().view, CameraView::Cab);
    }

    #[test]
    fn nothing_happens_during_a_pause() {
        let mut app = game();
        press(&mut app, &[KeyCode::KeyW]);
        let before = state(&app);
        app.update();
        assert_ne!(state(&app), before, "it did not move to begin with");
        let before = state(&app);
        press(&mut app, &[KeyCode::Escape]);
        assert!(paused(&app));
        let keys = [
            KeyCode::KeyW,
            KeyCode::KeyS,
            KeyCode::Space,
            KeyCode::KeyB,
            KeyCode::KeyR,
            KeyCode::KeyE,
            KeyCode::KeyC,
            KeyCode::KeyH,
            KeyCode::KeyV,
            KeyCode::ArrowUp,
            KeyCode::ArrowDown,
            KeyCode::ArrowLeft,
        ];
        for i in 0..625 {
            press(&mut app, &[keys[i % keys.len()]]);
        }
        assert!(paused(&app) && app.should_exit().is_none());
        assert_eq!(state(&app), before);
        press(&mut app, &[KeyCode::Enter]);
        app.update();
        assert!(!paused(&app));
        assert_ne!(state(&app), before);
    }

    #[test]
    fn the_settings_keep_all_keys_to_themselves() {
        use settings::Menu;
        let open = |app: &App| app.world().resource::<Menu>().open;
        for on_start_screen in [true, false] {
            let mut app = game();
            press(&mut app, &[KeyCode::KeyO]);
            assert!(!open(&app), "while driving");
            app.world_mut().resource_mut::<Service>().phase = Phase::Finished;
            press(&mut app, &[KeyCode::KeyO]);
            assert!(!open(&app), "in the results");
            if on_start_screen {
                app.world_mut().resource_mut::<Service>().phase = Phase::Briefing;
            } else {
                app.world_mut().resource_mut::<Service>().phase = Phase::Running;
                press(&mut app, &[KeyCode::Escape]);
            }
            app.update();
            let before = state(&app);
            for close in [KeyCode::Escape, KeyCode::Enter, KeyCode::KeyO] {
                press(&mut app, &[KeyCode::KeyO]);
                for key in [
                    KeyCode::KeyW,
                    KeyCode::Backspace,
                    KeyCode::KeyQ,
                    KeyCode::KeyC,
                    KeyCode::KeyR,
                    KeyCode::ArrowUp,
                    KeyCode::ArrowDown,
                    KeyCode::ArrowDown,
                    KeyCode::ArrowLeft,
                    KeyCode::ArrowRight,
                ] {
                    press(&mut app, &[key]);
                    assert!(open(&app), "{key:?}");
                }
                press(&mut app, &[close]);
                assert!(!open(&app), "{close:?}");
                assert_eq!(paused(&app), !on_start_screen, "{close:?}");
                assert!(app.should_exit().is_none(), "{close:?}");
                assert_eq!(state(&app), before);
            }
            // The keys are back.
            press(&mut app, &[KeyCode::Escape]);
            assert!(!paused(&app) && app.should_exit().is_some() == on_start_screen);
        }
    }

    #[test]
    fn every_run_starts_at_a_station_of_its_own_with_its_signals_untouched() {
        let (track, route) = route::load_route(Path::new(route::ASSET_DIR)).unwrap();
        for section in Section::offered(&route) {
            let station = *section.stations().start();
            let service = Service::new(&route, section, Leg::Outbound).unwrap();
            let train = Train {
                head_s: service.stop().head_s,
                speed: 0.0,
            };
            assert_eq!(service.stop().name, route.stations[station].name);
            let (low, high) = train::head_limits(&track).unwrap();
            assert!((low..=high).contains(&train.head_s));
            let events = signals::Signals::default().update(&service, &train, &default());
            assert_eq!(
                format!("{events:?}"),
                format!("{:?}", signals::SignalEvents::default())
            );
        }
    }

    #[test]
    fn the_last_run_is_remembered_when_it_starts() {
        use conditions::{Conditions, Weather};
        let mut app = game();
        let route = app.world().resource::<route::Route>();
        let fresh = Service::new(route, Section::South, Leg::Outbound).unwrap();
        app.insert_resource(Train {
            head_s: fresh.stop().head_s,
            speed: 0.0,
        });
        app.insert_resource(fresh);
        let foggy = Conditions {
            weather: Weather::Fog,
            ..default()
        };
        app.insert_resource(foggy);
        app.update();
        let kept = |app: &App| {
            let s = app.world().resource::<settings::Settings>();
            (s.section(), s.conditions())
        };
        assert_eq!(kept(&app), (Section::Whole, Conditions::default()));
        press(&mut app, &[KeyCode::Enter]);
        assert_ne!(app.world().resource::<Service>().phase, Phase::Briefing);
        assert_eq!(kept(&app), (Section::South, foggy));
    }

    #[test]
    fn v_switches_the_wipers_in_the_cab_only_and_not_during_a_pause() {
        use wipers::{Setting, Wipers};
        let mut app = game();
        let v = |app: &mut App| {
            press(app, &[KeyCode::KeyV]);
            app.world().resource::<Wipers>().setting
        };
        assert_eq!(v(&mut app), Setting::Off, "not in the cab");
        while app.world().resource::<camera::CameraRig>().view != camera::CameraView::Cab {
            press(&mut app, &[KeyCode::KeyC]);
        }
        assert_eq!(v(&mut app), Setting::Slow);
        assert_eq!(v(&mut app), Setting::Fast);
        press(&mut app, &[KeyCode::Escape]);
        let before = app.world().resource::<Wipers>().clone();
        for _ in 0..100 {
            v(&mut app);
        }
        assert_eq!(*app.world().resource::<Wipers>(), before);
        press(&mut app, &[KeyCode::Escape]);
        app.update();
        assert_ne!(*app.world().resource::<Wipers>(), before);
        assert_eq!(v(&mut app), Setting::Off);
    }

    #[test]
    fn pauses_do_not_change_the_drive() {
        let drive = |pause_every: usize| {
            let mut app = game();
            for i in 1..=600 {
                if i % pause_every == 0 {
                    press(&mut app, &[KeyCode::Escape]);
                    (0..7).for_each(|_| app.update());
                    // No time passes in the frame that ends the pause.
                    press(&mut app, &[KeyCode::Escape]);
                }
                press(
                    &mut app,
                    if i < 300 {
                        &[KeyCode::KeyW]
                    } else {
                        &[KeyCode::Space]
                    },
                );
            }
            let service = app.world().resource::<Service>();
            let train = app.world().resource::<Train>();
            (train.head_s, train.speed, service.clock)
        };
        assert_eq!(drive(usize::MAX), drive(97));
    }

    #[test]
    fn esc_quits_only_where_nothing_is_lost() {
        for phase in [Phase::Briefing, Phase::Finished] {
            let mut app = game();
            app.world_mut().resource_mut::<Service>().phase = phase;
            press(&mut app, &[KeyCode::Escape]);
            assert!(!paused(&app) && app.should_exit().is_some(), "{phase:?}");
        }
        for phase in [Phase::Boarding, Phase::Running, Phase::Failed] {
            let mut app = game();
            app.world_mut().resource_mut::<Service>().phase = phase;
            press(&mut app, &[KeyCode::Escape]);
            assert!(paused(&app) && app.should_exit().is_none(), "{phase:?}");
            press(&mut app, &[KeyCode::KeyQ]);
            assert!(app.should_exit().is_some(), "{phase:?}");
        }
    }

    #[test]
    fn leaving_the_window_pauses_a_leg() {
        let focus = |app: &mut App, focused| {
            let window = Entity::PLACEHOLDER;
            app.world_mut()
                .write_message(WindowFocused { window, focused });
            app.update();
        };
        let mut app = game();
        focus(&mut app, false);
        assert!(paused(&app));
        // Coming back does not start it.
        focus(&mut app, true);
        assert!(paused(&app));
        let mut app = game();
        app.world_mut().resource_mut::<Service>().phase = Phase::Briefing;
        focus(&mut app, false);
        assert!(!paused(&app) && app.should_exit().is_none());
    }

    #[test]
    fn backspace_ends_the_pause_and_works_as_usual() {
        let mut app = game();
        // Leaving Paradis, to have a station to go back to.
        let mark = app.world().resource::<Service>().stops[1].head_s;
        app.insert_resource(Train {
            head_s: mark,
            speed: 0.0,
        });
        app.world_mut().resource_mut::<Service>().phase = Phase::Closing;
        app.update();
        app.insert_resource(Train {
            head_s: 2000.0,
            speed: 20.0,
        });
        app.update();
        press(&mut app, &[KeyCode::Escape]);
        press(&mut app, &[KeyCode::Backspace]);
        let at = |app: &App| {
            let service = app.world().resource::<Service>();
            let head_s = app.world().resource::<Train>().head_s;
            (head_s, service.phase, service.went_back)
        };
        assert!(!paused(&app));
        assert_eq!(at(&app), (mark, Phase::Running, true));
        press(&mut app, &[KeyCode::Escape]);
        press(&mut app, &[KeyCode::ShiftLeft, KeyCode::Backspace]);
        assert!(!paused(&app));
        assert_eq!(at(&app), (train::start_head(), Phase::Briefing, false));
    }
}
