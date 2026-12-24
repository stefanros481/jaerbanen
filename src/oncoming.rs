//! The other train: it shuttles on the second track, opposite to the player's. See
//! `docs/plan-oncoming-train.md`.

use std::f32::consts::PI;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;

use crate::lamps::{beacon, headlight};
use crate::mesh_data::{MeshData, hash01};
use crate::route::{Platform, Route, STATION_MATCH};
use crate::service::{Leg, Section, Service};
use crate::track::Track;
use crate::train::{Livery, SpawnedVehicle, Vehicle, spawn_vehicles, train_length, vehicle_pose};

/// Rate of speeding up and slowing down (m/s^2).
const ACCELERATION: f32 = 0.6;
/// How long it stands at the stations between (s).
const STOP_TIME: f32 = 25.0;
/// When it departs from Skeiane, or from Stavanger while the player is on the way back, in
/// seconds after the player's own scheduled departure. Below zero it is under way when the leg
/// starts.
const NORTH_DEPARTURES: [[f32; 3]; 2] = [[-795.0, -565.0, -505.0], [-120.0, 30.0, 180.0]];
const SOUTH_DEPARTURES: [[f32; 3]; 2] = [[-495.0, 135.0, 325.0], [-650.0, -480.0, 200.0]];
const WHOLE_DEPARTURES: [[f32; 3]; 2] = [[-95.0, -565.0, 555.0], [-620.0, -470.0, 180.0]];
/// It stands at Skeiane, the only place it shares with the player, while the player passes.
const FAR_DEPARTURES: [[f32; 3]; 2] = [[150.0, 300.0, 450.0], [-1000.0, -500.0, -260.0]];
const FULL_DEPARTURES: [[f32; 3]; 2] = [[-150.0, -565.0, 555.0], [350.0, 760.0, 1400.0]];
/// Which of them the first leg of the game gets: a fast meeting on the open line.
const FIRST_DEPARTURE: usize = 1;
/// Closest that the tracks may be, middle to middle, where the other train runs (m).
const TRACKS_APART: f32 = 3.7;

/// Where the other train is. Missing when the route has no second track.
///
/// Distances are along [`Route::second_track`], which has its own zero. The locomotive is
/// always at the Stavanger end, so the train reaches from `front_s` to `front_s` plus
/// [`train_length`], whichever way it goes.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct Oncoming {
    /// Front of the locomotive: the end of the train nearest to Stavanger (m).
    pub front_s: f32,
    /// Along increasing distance (m/s): negative towards Stavanger.
    pub speed: f32,
}

impl Oncoming {
    /// The end of the train nearest to Sandnes (m).
    pub fn tail_s(&self) -> f32 {
        self.front_s + train_length()
    }

    /// Velocity in the world at the place `s` on its track.
    pub fn velocity(&self, track: &Track, s: f32) -> Vec3 {
        track.tangent(s) * self.speed
    }

    /// The place on the train nearest to `p`, as a distance along its track.
    pub fn nearest_s(&self, track: &Track, p: Vec3) -> f32 {
        track.nearest(p).0.clamp(self.front_s, self.tail_s())
    }
}

/// The track the other train runs on, if there is one.
pub fn track(route: &Route) -> Option<&Track> {
    route.second_track.as_ref()
}

/// The departures that a leg can have.
pub fn departures(section: Section, leg: Leg) -> [f32; 3] {
    let both = match section {
        Section::North => NORTH_DEPARTURES,
        Section::South => SOUTH_DEPARTURES,
        Section::Whole => WHOLE_DEPARTURES,
        Section::Far => FAR_DEPARTURES,
        Section::Full => FULL_DEPARTURES,
    };
    both[usize::from(leg == Leg::Return)]
}

/// The departure for a seed; each comes up about equally often, whatever
/// [`crate::signals::Situations::draw`] makes of the same seed.
fn draw_departure(section: Section, leg: Leg, seed: u32) -> f32 {
    let options = departures(section, leg);
    let n = options.len();
    options[(hash01(seed, 2, 7) * n as f32) as usize % n]
}

/// A stretch of the track where the front of the locomotive must keep to a speed (m/s).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stretch {
    s0: f32,
    s1: f32,
    limit: f32,
}

/// The limits of our line as they apply to the position of the other train's front: the
/// lowest one anywhere under the train, as in [`Route::limit_at`].
fn stretches(route: &Route, ours: &Track, second: &Track) -> Vec<Stretch> {
    let changes: Vec<(f32, f32)> = route
        .speed_limits
        .windows(2)
        // Those beyond its track are not for this train.
        .filter_map(|w| Some((second.alongside(ours.position(w[1].s0))?.0, w[1].kmh)))
        .collect();
    let first = route.speed_limits.first().map_or(100.0, |l| l.kmh);
    // Each limit from where it starts, the first one from before the line.
    let limits: Vec<(f32, f32)> = std::iter::once((f32::NEG_INFINITY, first))
        .chain(changes)
        .collect();
    // The lowest limit changes where either end of the train gets to a new one.
    let mut cuts = vec![0.0, second.length()];
    for &(from, _) in &limits[1..] {
        cuts.extend([from - train_length(), from]);
    }
    cuts.retain(|s| (0.0..=second.length()).contains(s));
    cuts.sort_by(f32::total_cmp);
    cuts.windows(2)
        .filter(|w| w[1] > w[0])
        .map(|w| {
            let (front, tail) = ((w[0] + w[1]) / 2.0, (w[0] + w[1]) / 2.0 + train_length());
            let under = limits.iter().enumerate().filter(|(i, (from, _))| {
                let to = limits.get(i + 1).map_or(f32::INFINITY, |next| next.0);
                *from < tail && to > front
            });
            let kmh = under.map(|(_, l)| l.1).fold(f32::INFINITY, f32::min);
            Stretch {
                s0: w[0],
                s1: w[1],
                limit: kmh / 3.6,
            }
        })
        .collect()
}

/// Whether a train with its front at `front_s` is all on the second track, and nowhere so close
/// to ours that a train there would touch it.
fn stands_clear(ours: &Track, second: &Track, front_s: f32) -> bool {
    let steps = (train_length() / 5.0).ceil();
    front_s + train_length() <= second.length()
        && (0..=steps as usize).all(|i| {
            let p = second.position(front_s + train_length() * i as f32 / steps);
            ours.position(ours.nearest(p).0).xz().distance(p.xz()) >= TRACKS_APART
        })
}

/// Where the front stands at the stations, centred on the platform: the ones of the second
/// track, and at Stavanger, where it has none of its own, the nearest one of ours. It runs past
/// a station without a platform for it, and turns at the last one before its track joins ours.
fn halts(route: &Route, ours: &Track, second: &Track) -> Vec<f32> {
    let beside = |p: &Platform| Platform {
        s0: second.nearest(ours.position(p.s0)).0,
        s1: second.nearest(ours.position(p.s1)).0,
        ..p.clone()
    };
    let shared = route.platforms.iter().filter(|p| p.side > 0.0).map(beside);
    let platforms: Vec<Platform> = route
        .other_platforms
        .iter()
        .cloned()
        .chain(shared)
        .collect();
    route
        .stations
        .iter()
        .filter_map(|station| {
            let (at, _) = second.alongside(ours.position(station.s))?;
            platforms
                .iter()
                .find(|p| {
                    (p.s0 - STATION_MATCH..=p.s1 + STATION_MATCH).contains(&at)
                        && p.s1 - p.s0 >= train_length()
                })
                .map(|p| (p.s0 + p.s1 - train_length()) / 2.0)
        })
        .filter(|&front_s| stands_clear(ours, second, front_s))
        .collect()
}

/// A part of a run with constant acceleration, from `t` seconds after the departure.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Piece {
    t: f32,
    front_s: f32,
    speed: f32,
    accel: f32,
}

/// A run from the first of the stops to the last, worked out once.
#[derive(Clone, Debug, PartialEq)]
struct Run {
    /// In order of time; the last one is the stand at the end.
    pieces: Vec<Piece>,
}

impl Run {
    /// As fast as the limits allow from stop to stop, with [`STOP_TIME`] at those between.
    fn new(stops: &[f32], stretches: &[Stretch]) -> Self {
        let mut pieces = Vec::new();
        let mut t = 0.0;
        for (i, leg) in stops.windows(2).enumerate() {
            if i > 0 {
                pieces.push(Piece {
                    t,
                    front_s: leg[0],
                    speed: 0.0,
                    accel: 0.0,
                });
                t += STOP_TIME;
            }
            t = push_drive(&mut pieces, t, leg[0], leg[1], stretches);
        }
        pieces.push(Piece {
            t,
            front_s: stops[stops.len() - 1],
            speed: 0.0,
            accel: 0.0,
        });
        Self { pieces }
    }

    /// Position and speed `t` seconds after the departure: standing before it, and after the
    /// arrival.
    fn at(&self, t: f32) -> Oncoming {
        let next = self.pieces.partition_point(|p| p.t <= t);
        let Some(p) = next.checked_sub(1).map(|i| self.pieces[i]) else {
            return Oncoming {
                front_s: self.pieces[0].front_s,
                speed: 0.0,
            };
        };
        let dt = t - p.t;
        Oncoming {
            front_s: p.front_s + p.speed * dt + p.accel * dt * dt / 2.0,
            speed: p.speed + p.accel * dt,
        }
    }
}

/// Adds the drive from a stand at `from` to a stand at `to`, starting at `t`. Returns when it
/// arrives.
fn push_drive(
    pieces: &mut Vec<Piece>,
    mut t: f32,
    from: f32,
    to: f32,
    stretches: &[Stretch],
) -> f32 {
    let dir = (to - from).signum();
    let (lo, hi) = (from.min(to), from.max(to));
    // (length, limit) in the order they are driven.
    let mut parts: Vec<(f32, f32)> = stretches
        .iter()
        .map(|p| (p.s1.min(hi) - p.s0.max(lo), p.limit))
        .filter(|p| p.0 > 0.0)
        .collect();
    if dir < 0.0 {
        parts.reverse();
    }
    // Highest speed at the ends of the parts: from a stand, to a stand, and in between no
    // more than can be reached and braked from.
    let n = parts.len();
    let mut ends = vec![0.0_f32; n + 1];
    for i in 1..n {
        let reached = (ends[i - 1].powi(2) + 2.0 * ACCELERATION * parts[i - 1].0).sqrt();
        ends[i] = parts[i - 1].1.min(parts[i].1).min(reached);
    }
    for i in (1..n).rev() {
        let braked = (ends[i + 1].powi(2) + 2.0 * ACCELERATION * parts[i].0).sqrt();
        ends[i] = ends[i].min(braked);
    }

    let mut s = from;
    for (i, &(length, limit)) in parts.iter().enumerate() {
        let (v0, v1) = (ends[i], ends[i + 1]);
        let peak = (ACCELERATION * length + (v0 * v0 + v1 * v1) / 2.0)
            .sqrt()
            .min(limit);
        let faster = (peak * peak - v0 * v0) / (2.0 * ACCELERATION);
        let slower = (peak * peak - v1 * v1) / (2.0 * ACCELERATION);
        let steady = (length - faster - slower).max(0.0);
        for (time, distance, speed, accel) in [
            ((peak - v0) / ACCELERATION, faster, v0, ACCELERATION),
            (steady / peak, steady, peak, 0.0),
            ((peak - v1) / ACCELERATION, slower, peak, -ACCELERATION),
        ] {
            if time > 0.0 {
                pieces.push(Piece {
                    t,
                    front_s: s,
                    speed: speed * dir,
                    accel: accel * dir,
                });
                t += time;
                s += distance * dir;
            }
        }
    }
    t
}

/// The other train's runs, and when it departs on this leg.
#[derive(Resource, Clone, Debug)]
pub struct Timetable {
    /// While the player is on the outbound and on the return leg.
    runs: [Run; 2],
    /// Seconds after the player's scheduled departure. The same again after a restart.
    pub departure: f32,
}

impl Timetable {
    /// For the first leg of the game. `None` without a second track or two stations on it.
    pub fn new(route: &Route, ours: &Track, section: Section) -> Option<Self> {
        let second = track(route)?;
        let mut stops = halts(route, ours, second);
        if stops.len() < 2 {
            return None;
        }
        let stretches = stretches(route, ours, second);
        let back = Run::new(&stops, &stretches);
        stops.reverse();
        Some(Self {
            runs: [Run::new(&stops, &stretches), back],
            departure: departures(section, Leg::Outbound)[FIRST_DEPARTURE],
        })
    }

    /// The departure for the first leg on a section.
    pub fn begin(&mut self, section: Section) {
        self.departure = departures(section, Leg::Outbound)[FIRST_DEPARTURE];
    }

    /// Chooses the departure for a new leg.
    pub fn draw(&mut self, section: Section, leg: Leg, seed: u32) {
        self.departure = draw_departure(section, leg, seed);
    }

    /// Where the train is, which depends on nothing but the leg and its clock.
    pub fn at(&self, service: &Service) -> Oncoming {
        let run = match service.leg {
            Leg::Outbound => &self.runs[0],
            Leg::Return => &self.runs[1],
        };
        let mut train = run.at(service.since(service.stops[0].depart) - self.departure);
        if !service.clock_runs() {
            train.speed = 0.0;
        }
        train
    }
}

/// Keeps the other train in one place, for screenshots.
#[derive(Resource, Clone, Copy, Debug)]
pub struct Pinned {
    pub oncoming: Oncoming,
    /// It goes the way it does on this leg of the player.
    pub leg: Leg,
}

impl Pinned {
    /// Standing with its leading end beside the place `s` on our line, or as far that way as
    /// there is room for it before its track joins ours.
    pub fn new(second: &Track, ours: &Track, s: f32, leg: Leg) -> Self {
        let lead = second.nearest(ours.position(s)).0;
        let wanted = match leg {
            Leg::Outbound => lead,
            Leg::Return => lead - train_length(),
        };
        let room = |back: &f32| stands_clear(ours, second, *back);
        let front_s = (0..second.length() as usize)
            .map(|back| wanted - back as f32)
            .take_while(|front_s| *front_s > 0.0)
            .find(room)
            .unwrap_or(0.0);
        Self {
            oncoming: Oncoming {
                front_s,
                speed: 0.0,
            },
            leg,
        }
    }
}

/// Moves the other train to where it is at this time of the service.
pub fn run_oncoming(
    service: Res<Service>,
    timetable: Res<Timetable>,
    pinned: Option<Res<Pinned>>,
    mut oncoming: ResMut<Oncoming>,
) {
    let now = pinned.map_or_else(|| timetable.at(&service), |p| p.oncoming);
    oncoming.set_if_neq(now);
}

/// Red and light grey.
const LIVERY: Livery = Livery {
    loco_paint: Color::srgb(0.62, 0.06, 0.07),
    loco_accent: Color::srgb(0.78, 0.79, 0.80),
    car_paint: Color::srgb(0.62, 0.06, 0.07),
    car_accent: Color::srgb(0.78, 0.79, 0.80),
    doors: Color::srgb(0.74, 0.75, 0.77),
};

/// A vehicle of the other train.
#[derive(Component, Debug, Clone, Copy)]
pub struct OncomingVehicle(pub Vehicle);

/// Lights at one end of the other train, lit while the player is on `leg`.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct EndLight {
    pub leg: Leg,
}

/// Radius of the lights (m), larger than real ones to be seen from afar.
const HEADLIGHT_RADIUS: f32 = 0.21;
const REAR_LIGHT_RADIUS: f32 = 0.17;

/// Lights at the end of a vehicle, facing -Z, around (right, up, forwards) in metres.
fn lights_data(places: &[Vec3], radius: f32) -> MeshData {
    let mut m = MeshData::default();
    for p in places {
        m.push_cylinder(Vec3::new(p.x, p.y, -p.z), Vec3::Z, radius, 0.06, 20);
    }
    m
}

/// The headlights: two below and one above.
fn headlights_data(half_length: f32, top: Vec3) -> MeshData {
    let low = |side: f32| Vec3::new(0.8 * side, 1.47, half_length + 0.05);
    lights_data(&[low(-1.0), low(1.0), top], HEADLIGHT_RADIUS)
}

fn rear_lights_data(half_length: f32) -> MeshData {
    let low = |side: f32| Vec3::new(1.23 * side, 1.47, half_length + 0.05);
    lights_data(&[low(-1.0), low(1.0)], REAR_LIGHT_RADIUS)
}

/// The upper headlight, at the roof edge above the cab on [`lamp_box_data`].
fn top_light(length: f32) -> Vec3 {
    Vec3::new(0.0, 3.62, length / 2.0 - 1.3)
}

/// Box that carries the upper headlight at `p` on the sloping nose, facing -Z.
fn lamp_box_data(p: Vec3) -> MeshData {
    let half = HEADLIGHT_RADIUS + 0.05;
    let mut m = MeshData::default();
    m.push_aabb(
        Vec3::new(-half, p.y - half, -p.z + 0.03),
        Vec3::new(half, p.y + half, -p.z + 0.6),
    );
    m
}

/// World pose of a vehicle of the other train. The locomotive leads towards decreasing `s`.
fn pose(track: &Track, front_s: f32, vehicle: &Vehicle) -> Transform {
    let centre = front_s + vehicle.centre_offset;
    let (pos, rot) = vehicle_pose(track, centre, vehicle.bogie_half);
    Transform::from_translation(pos).with_rotation(rot * Quat::from_rotation_y(PI))
}

/// Spawns the other train on its track.
pub fn spawn_oncoming(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    track: &Track,
    oncoming: &Oncoming,
) {
    let vehicles = spawn_vehicles(commands, meshes, materials, &LIVERY);
    // The locomotive leads while the player is on the way out, the last carriage on the way
    // back.
    for end in spawn_end_lights(commands, meshes, materials, &vehicles) {
        let leads = if end.loco { Leg::Outbound } else { Leg::Return };
        for (id, leg) in [(end.white, leads), (end.red, leads.other())] {
            commands
                .entity(id)
                .insert((EndLight { leg }, Visibility::Hidden));
        }
        commands.entity(end.vehicle).with_children(|vehicle| {
            // A turned holder, so that the beam points out of this end.
            vehicle
                .spawn((
                    EndLight { leg: leads },
                    BeamHolder,
                    Transform::from_rotation(end.turn),
                    Visibility::Hidden,
                ))
                .with_child(headlight(end.half));
        });
    }
    for SpawnedVehicle { id, vehicle, .. } in vehicles {
        commands.entity(id).insert((
            OncomingVehicle(vehicle),
            pose(track, oncoming.front_s, &vehicle),
        ));
    }
}

/// Marks what carries the beam of the other train, which has no lens of its own.
#[derive(Component)]
struct BeamHolder;

/// The lights at one end of a train.
pub struct EndLights {
    /// This is the end with the locomotive.
    pub loco: bool,
    pub vehicle: Entity,
    pub white: Entity,
    pub red: Entity,
    /// From the vehicle to its outer end: that is towards -Z when turned like this, `half` away.
    pub turn: Quat,
    pub half: f32,
}

/// Adds headlights and rear lights to both ends of a train, all of them shown.
pub fn spawn_end_lights(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    vehicles: &[SpawnedVehicle],
) -> Vec<EndLights> {
    let white = beacon(commands, materials, LinearRgba::rgb(3.0, 2.8, 2.3));
    let red = beacon(commands, materials, LinearRgba::rgb(1.1, 0.0, 0.0));
    let dark = materials.add(StandardMaterial {
        base_color: Color::srgb(0.04, 0.05, 0.07),
        perceptual_roughness: 0.4,
        ..default()
    });
    let last = vehicles.len() - 1;
    [(0, 0.0), (last, PI)]
        .map(|(i, out)| {
            let SpawnedVehicle { id, vehicle, .. } = &vehicles[i];
            let turn = Quat::from_rotation_y(out);
            let half = vehicle.length / 2.0;
            let top = top_light(vehicle.length);
            commands.entity(*id).with_child((
                Mesh3d(meshes.add(lamp_box_data(top).into_mesh())),
                MeshMaterial3d(dark.clone()),
                Transform::from_rotation(turn),
            ));
            let [white, red] = [
                (headlights_data(half, top), &white),
                (rear_lights_data(half), &red),
            ]
            .map(|(data, material)| {
                let light = (
                    Mesh3d(meshes.add(data.into_mesh())),
                    MeshMaterial3d(material.clone()),
                    NotShadowCaster,
                    Transform::from_rotation(turn),
                    Visibility::Inherited,
                );
                commands.spawn((light, ChildOf(*id))).id()
            });
            EndLights {
                loco: i == 0,
                vehicle: *id,
                white,
                red,
                turn,
                half,
            }
        })
        .into()
}

/// Puts the vehicles of the other train on its track.
pub fn place_oncoming(
    route: Res<Route>,
    oncoming: Res<Oncoming>,
    mut vehicles: Query<(&OncomingVehicle, &mut Transform)>,
) {
    let Some(track) = track(&route).filter(|_| oncoming.is_changed()) else {
        return;
    };
    for (vehicle, mut transform) in &mut vehicles {
        *transform = pose(track, oncoming.front_s, &vehicle.0);
    }
}

/// Lights the headlights in front and the red lights behind. They stay that way at a stand:
/// they change ends with the leg, when the train is far away.
pub fn light_ends(
    service: Res<Service>,
    pinned: Option<Res<Pinned>>,
    mut lights: Query<(&EndLight, &mut Visibility)>,
) {
    let leg = pinned.map_or(service.leg, |p| p.leg);
    for (light, mut visibility) in &mut lights {
        visibility.set_if_neq(if light.leg == leg {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::lineside::Surroundings;
    use crate::lineside::test_util::{JOIN, short_second_track};
    use crate::route::{ASSET_DIR, load_route};
    use crate::service::Phase;
    use crate::train::{
        CARRIAGE_LENGTH, DoorLeaf, LOCO_LENGTH, Train, animate_doors, carriage_data,
        consist_vehicles, locomotive_data, place_vehicles, spawn_train, trailer_data,
    };
    use bevy::ecs::system::RunSystemOnce;

    const LEGS: [Leg; 2] = [Leg::Outbound, Leg::Return];

    fn real() -> (Track, Route, Timetable) {
        let (track, route) = load_route(Path::new(ASSET_DIR)).expect("route data");
        let timetable = Timetable::new(&route, &track, Section::North).expect("second track");
        (track, route, timetable)
    }

    /// The last piece starts at the arrival.
    fn duration(run: &Run) -> f32 {
        run.pieces[run.pieces.len() - 1].t
    }

    #[test]
    fn the_nearest_place_is_on_the_train() {
        let track = Track::open_line(&[Vec3::ZERO, Vec3::Z * -200.0, Vec3::Z * -600.0]);
        let train = Oncoming {
            front_s: 200.0,
            speed: -20.0,
        };
        for (z, s) in [(-50.0, 200.0), (-250.0, 250.0), (-500.0, train.tail_s())] {
            let at = train.nearest_s(&track, Vec3::new(4.5, 2.0, z));
            assert!((at - s).abs() < 0.5, "{at} for {z}");
        }
        let v = train.velocity(&track, 200.0);
        assert!(v.distance(Vec3::Z * 20.0) < 0.1, "{v}");
    }

    #[test]
    fn it_keeps_the_limits_and_never_jumps() {
        const DT: f32 = 0.05;
        let (track, route, timetable) = real();
        let second = route.second_track.as_ref().unwrap();
        // Where our limit changes, found from the other side.
        let low_until = route.speed_limits[0].s1;
        for run in &timetable.runs {
            assert!((945.0..985.0).contains(&duration(run)), "{}", duration(run));
            let mut before = run.at(-10.0);
            let mut fastest = [0.0_f32; 2];
            for i in 0..(1000.0 / DT) as usize {
                let now = run.at(i as f32 * DT);
                let jump = now.front_s - before.front_s - (now.speed + before.speed) / 2.0 * DT;
                assert!(i == 0 || jump.abs() < 0.01, "{before:?} {now:?}");
                let change = (now.speed - before.speed).abs();
                assert!(change <= ACCELERATION * DT * 1.01, "{before:?} {now:?}");
                let front = track.nearest(second.position(now.front_s)).0;
                let low = front < low_until - 0.5;
                let kmh = now.speed.abs() * 3.6;
                assert!(kmh < if low { 40.01 } else { 100.01 }, "{now:?}");
                let k = usize::from(!low);
                fastest[k] = fastest[k].max(kmh);
                before = now;
            }
            // It also makes use of them.
            assert!(fastest[0] > 39.9 && fastest[1] > 99.9, "{fastest:?}");
        }
    }

    #[test]
    fn it_stands_within_its_platforms() {
        let (track, route, timetable) = real();
        let second = route.second_track.as_ref().unwrap();
        // Those it shares with us are measured along ours.
        let on_second = |s: f32| second.nearest(track.position(s)).0;
        let shared = route.platforms.iter().filter(|p| p.side > 0.0);
        let platforms: Vec<(f32, f32)> = (route.other_platforms.iter().map(|p| (p.s0, p.s1)))
            .chain(shared.map(|p| (on_second(p.s0), on_second(p.s1))))
            .collect();
        for run in &timetable.runs {
            let stands: Vec<usize> = (0..run.pieces.len() - 1)
                .filter(|&i| run.pieces[i].speed == 0.0 && run.pieces[i].accel == 0.0)
                .collect();
            // At all stations up to Skeiane, but for the first and the last.
            assert_eq!(stands.len(), 5);
            let mut times = vec![-100.0, 1500.0];
            for i in stands {
                let stand = run.pieces[i + 1].t - run.pieces[i].t;
                assert!((stand - STOP_TIME).abs() < 1e-2, "{stand}");
                times.push(run.pieces[i].t + 10.0);
            }
            let mut found = std::collections::HashSet::new();
            for at in times.into_iter().map(|t| run.at(t)) {
                assert_eq!(at.speed, 0.0);
                let fits = |&(s0, s1): &(f32, f32)| at.front_s > s0 && at.tail_s() < s1;
                found.insert(platforms.iter().position(fits).expect("a platform"));
            }
            assert_eq!(found.len(), 7);
        }
    }

    #[test]
    fn it_follows_the_clock_only_and_stands_with_it() {
        let (_, route, mut timetable) = real();
        for leg in LEGS {
            let mut service = Service::new(&route, Section::North, leg).unwrap();
            for departure in departures(Section::North, leg) {
                timetable.departure = departure;
                service.phase = Phase::Running;
                service.clock = service.stops[0].depart + departure + 35.0;
                let moving = timetable.at(&service);
                assert!(moving.speed * leg.dir() < -10.0, "{moving:?}");
                // Late, or a clock from before the leg.
                service.at = 2;
                assert_eq!(timetable.at(&service), moving);
                let clock = std::mem::replace(&mut service.clock, -5000.0);
                assert_eq!(timetable.at(&service).speed, 0.0);
                service.clock = clock;
                for phase in [Phase::Briefing, Phase::Finished, Phase::Failed] {
                    service.phase = phase;
                    let stands = timetable.at(&service);
                    assert_eq!((stands.front_s, stands.speed), (moving.front_s, 0.0));
                }
            }
        }
    }

    #[test]
    fn departures_vary_independently_of_the_signals() {
        use crate::signals::{Situation, Situations};
        let (_, _, mut timetable) = real();
        assert_eq!(timetable.departure, -565.0);
        for leg in LEGS {
            // Seeds as they come: milliseconds, some seconds apart.
            let mut counts = [[0; 3]; 3];
            for i in 0..3000_u32 {
                let seed = 1_234_567_890_u32.wrapping_add(i * 7919);
                timetable.draw(Section::North, leg, seed);
                let k = departures(Section::North, leg)
                    .iter()
                    .position(|d| *d == timetable.departure);
                let situation = match Situations::draw(leg, seed).0[0] {
                    Situation::Clear => 0,
                    Situation::OpensOnApproach(_) => 1,
                    Situation::Held(_) => 2,
                };
                counts[situation][k.unwrap()] += 1;
            }
            assert!(
                counts.iter().flatten().all(|n| (230..440).contains(n)),
                "{counts:?}"
            );
        }
    }

    #[test]
    fn no_other_train_without_a_second_track_or_stations() {
        let (track, mut route, _) = real();
        route.second_track = None;
        assert!(Timetable::new(&route, &track, Section::North).is_none());
        let (track, mut route, _) = real();
        route.stations.clear();
        assert!(Timetable::new(&route, &track, Section::North).is_none());
    }

    /// As far as the other train ever comes on its track (m).
    fn reach(around: &Surroundings, route: &Route) -> f32 {
        let stops = halts(route, around.track, around.second.unwrap());
        stops[stops.len() - 1] + train_length()
    }

    /// Half the width of a vehicle with its doors, a little over the real one (m).
    const HALF_WIDTH: f32 = 1.53;

    /// Corners of a vehicle seen from above, in order around it.
    fn outline(pose: &Transform, length: f32) -> [Vec2; 4] {
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, z)| {
            let local = Vec3::new(x * HALF_WIDTH, 0.0, z * length / 2.0);
            pose.transform_point(local).xz()
        })
    }

    fn to_edges(p: Vec2, outline: &[Vec2; 4]) -> f32 {
        (0..4)
            .map(|i| {
                let (a, b) = (outline[i], outline[(i + 1) % 4]);
                let u = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
                p.distance(a + (b - a) * u)
            })
            .fold(f32::INFINITY, f32::min)
    }

    /// Distance between two outlines that do not overlap: at a corner of one of them.
    fn gap(a: &[Vec2; 4], b: &[Vec2; 4]) -> f32 {
        let one = |a: &[Vec2; 4], b| {
            a.iter()
                .map(|&p| to_edges(p, b))
                .fold(f32::INFINITY, f32::min)
        };
        one(a, b).min(one(b, a))
    }

    /// How far to the right of the middle of a vehicle `p` is, if it is beside it.
    fn beside(pose: &Transform, length: f32, p: Vec3) -> Option<f32> {
        let local = pose.rotation.inverse() * (p - pose.translation);
        (local.z.abs() <= length / 2.0 + 0.5).then_some(local.x)
    }

    /// The locomotive and a carriage, as if each were alone with its middle at `s`.
    fn kinds() -> [Vehicle; 2] {
        let all = consist_vehicles();
        [all[0], all[1]].map(|v| Vehicle {
            centre_offset: 0.0,
            ..v
        })
    }

    /// The smallest gap between ours and the other train where that comes up to `reach` on its
    /// track, and where on ours it is.
    fn smallest_gap(track: &Track, second: &Track, reach: f32) -> (f32, f32) {
        let mut smallest = (f32::INFINITY, 0.0);
        let mut s = 0.0;
        while s < track.length() {
            for own in kinds() {
                let (pos, rot) = vehicle_pose(track, s, own.bogie_half);
                let pose_own = Transform::from_translation(pos).with_rotation(rot);
                let ours = outline(&pose_own, own.length);
                let near = second.nearest(pos).0;
                for other in kinds() {
                    for k in -12..=12 {
                        let at = near + 2.0 * k as f32;
                        if at + other.length / 2.0 > reach {
                            continue;
                        }
                        let theirs = outline(&pose(second, at, &other), other.length);
                        // Ours stays on the left, so they cannot overlap unnoticed.
                        for p in theirs {
                            let local = rot.inverse() * (Vec3::new(p.x, pos.y, p.y) - pos);
                            assert!(local.x > HALF_WIDTH || local.z.abs() > own.length / 2.0);
                        }
                        let between = gap(&ours, &theirs);
                        if between < smallest.0 {
                            smallest = (between, s);
                        }
                    }
                }
            }
            s += 2.0;
        }
        smallest
    }

    #[test]
    fn the_trains_pass_with_room_between_them_everywhere() {
        let (track, route, _) = real();
        let second = route.second_track.as_ref().unwrap();
        let stops = halts(&route, &track, second);
        let reach = stops[stops.len() - 1] + train_length();
        let smallest = smallest_gap(&track, second, reach);
        println!("smallest gap between the trains: {smallest:?}");
        // The tracks come together to 4 m in the cutting at 11.9 km.
        assert!(smallest.0 > 0.5, "{smallest:?}");
    }

    #[test]
    fn it_never_comes_near_the_place_where_its_track_ends() {
        let (track, route, timetable) = real();
        let second = route.second_track.as_ref().unwrap();
        let skeiane = route.stations.iter().find(|s| s.name == "Skeiane").unwrap();
        let at = second.nearest(track.position(skeiane.s)).0;
        let furthest = (timetable.runs.iter())
            .flat_map(|run| (0..4000).map(|i| run.at(i as f32 / 4.0)))
            .fold(0.0, |far: f32, now| far.max(now.tail_s()));
        assert!((at..at + 200.0).contains(&furthest), "{furthest}");
        assert!(second.length() - furthest > 200.0, "{furthest}");
        // Nor does it for a picture, wherever it is asked to be.
        for leg in LEGS {
            for s in [100.0, 5000.0, 15_300.0, 15_560.0, 20_000.0, 29_600.0] {
                let pinned = Pinned::new(second, &track, s, leg).oncoming;
                let fits = stands_clear(&track, second, pinned.front_s);
                assert!(fits || pinned.front_s == 0.0, "{s}: {pinned:?}");
                let lead = match leg {
                    Leg::Outbound => pinned.front_s,
                    Leg::Return => pinned.tail_s(),
                };
                let there = track.nearest(second.position(lead)).0;
                let asked = s < 15_000.0 && (leg == Leg::Outbound || s > 1000.0);
                assert!(!asked || (there - s).abs() < 1.0, "{there} for {s}");
            }
        }
    }

    /// The stops of the other train beside a second track that joins ours at `join`.
    fn short_stops(join: f32, change: impl Fn(&mut Route)) -> Vec<f32> {
        let (track, mut route) = short_second_track(join);
        change(&mut route);
        halts(&route, &track, route.second_track.as_ref().unwrap())
    }

    #[test]
    fn it_turns_at_the_last_station_before_its_track_joins_ours() {
        let (track, route) = short_second_track(JOIN);
        let second = route.second_track.as_ref().unwrap();
        let timetable = Timetable::new(&route, &track, Section::North).unwrap();
        let gausel = route.stations.iter().find(|s| s.name == "Gausel").unwrap();
        let at = second.nearest(track.position(gausel.s)).0;
        let mut reach = 0.0_f32;
        for run in &timetable.runs {
            for i in 0..2400 {
                let now = run.at(i as f32 / 2.0 - 10.0);
                reach = reach.max(now.tail_s());
                assert!(now.front_s >= 0.0 && now.front_s < at, "{now:?}");
            }
        }
        assert!((at..at + 130.0).contains(&reach), "{reach}");
        assert!(second.length() - reach > 200.0, "{reach}");
        let gap = smallest_gap(&track, second, reach);
        assert!(gap.0 > 0.5, "{gap:?}");
        // The part it shares with the real line is driven the same way.
        let (_, _, real) = real();
        let [out, back] = &timetable.runs;
        assert!(out.pieces[0].speed == 0.0 && duration(back) < duration(&real.runs[1]) - 100.0);
        for t in [10.0, 200.0, 400.0] {
            assert!((back.at(t).front_s - real.runs[1].at(t).front_s).abs() < 1.0);
        }
    }

    #[test]
    fn it_runs_past_stations_it_has_no_platform_at() {
        let all = short_stops(JOIN, |_| ());
        assert_eq!(all.len(), 5);
        assert!(all.is_sorted());
        // The one at Mariero.
        let fewer = short_stops(JOIN, |route| {
            route
                .other_platforms
                .retain(|p| !(4000.0..4200.0).contains(&p.s0));
        });
        assert_eq!(fewer, [&all[..2], &all[3..]].concat());
        // Where the tracks join along the platform at Gausel, it does not go there.
        assert_eq!(short_stops(8970.0, |_| ()).len(), 4);
        // Nor is there a train that only has one place to be.
        let (track, route) = short_second_track(800.0);
        assert!(Timetable::new(&route, &track, Section::North).is_none());
    }

    #[test]
    fn it_passes_everything_beside_the_track() {
        use crate::lineside::test_util::with_real;
        use crate::scenery::{own_platform_data, place_lineside, platform_data};
        use crate::signal_masts::masts_data;
        use crate::track_mesh::RAIL_TOP;
        use crate::wires::{CONTACT_HEIGHT, supports, wires_data};
        with_real(|around, route| {
            let second = around.second.unwrap();
            let reach = reach(around, route);
            // Smallest distance of any of the points from the sides of a passing vehicle.
            let room = |points: &[Vec3], half_width: f32| {
                let mut least = (f32::INFINITY, 0.0);
                for &p in points {
                    let (at, out) = second.nearest(p);
                    if out.abs() > 8.0 || at > reach + 15.0 {
                        continue;
                    }
                    for vehicle in kinds() {
                        for k in -14..=14 {
                            let pose = pose(second, at + k as f32, &vehicle);
                            if let Some(x) = beside(&pose, vehicle.length, p) {
                                let room = x.abs() - half_width;
                                least = if room < least.0 { (room, at) } else { least };
                            }
                        }
                    }
                }
                least
            };
            // What hangs over the train is left out.
            let low = |m: &MeshData| -> Vec<Vec3> {
                let points = m.positions.iter().map(|p| Vec3::from_array(*p));
                points
                    .filter(|p| {
                        let rails = second.position(second.nearest(*p).0).y + RAIL_TOP;
                        // Brackets on bridges are below the rails.
                        (rails - 0.2..rails + CONTACT_HEIGHT - 0.1).contains(&p.y)
                    })
                    .collect()
            };
            let placed = place_lineside(around, route);
            let line = supports(around, &placed.avoid);
            let poles: Vec<Vec3> = (wires_data(around, &line).poles.iter())
                .flat_map(low)
                .collect();
            let masts = low(&masts_data(around, &placed.masts).frame);
            let mut posts = low(&placed.posts.frame);
            posts.extend(low(&placed.boards.frame));
            let mut walls = Vec::new();
            for ring in around.near.features.buildings.iter().map(|b| &b.rings[0]) {
                for (i, a) in ring.iter().enumerate() {
                    let (a, b) = (Vec2::from(*a), Vec2::from(ring[(i + 1) % ring.len()]));
                    let n = a.distance(b).ceil() as usize;
                    walls.extend((0..n).map(|k| {
                        let p = a.lerp(b, k as f32 / n as f32);
                        Vec3::new(p.x, 0.0, p.y)
                    }));
                }
            }
            let mut crowns = f32::INFINITY;
            for t in &around.near.features.trees {
                // Widest part of the models, for their height of 10 m.
                let spread = [0.26, 0.32, 0.36][t[4] as usize];
                let p = Vec3::new(t[0], 0.0, t[1]);
                let centre = second.position(second.nearest(p).0);
                crowns = crowns.min(centre.xz().distance(p.xz()) - spread * t[3] - HALF_WIDTH);
            }
            println!("room to trees, without overhang: {crowns}");
            assert!(crowns > 0.4, "{crowns}");
            for (name, points, least) in [
                ("poles", poles, 1.0),
                ("masts", masts, 1.0),
                ("posts and boards", posts, 1.0),
                ("buildings", walls, 0.4),
            ] {
                let found = room(&points, HALF_WIDTH);
                println!("room to {name}: {found:?}");
                assert!(found.0 > least, "{name}: {found:?}");
            }
            // The body hangs over the platforms; only what is below their tops can touch
            // them, and only the body what stands on them.
            let own = route.platforms.iter();
            let own = own.map(|p| own_platform_data(p, around.track, around.second));
            let others = route.other_platforms.iter();
            let platforms: Vec<Vec3> = own
                .chain(others.map(|p| platform_data(p, second)))
                .flat_map(|m| m.positions)
                .map(Vec3::from_array)
                .collect();
            let above = |p: &Vec3| p.y - second.position(second.nearest(*p).0).y - RAIL_TOP;
            let (standing, tops): (Vec<Vec3>, Vec<Vec3>) =
                platforms.iter().partition(|p| above(p) > 0.7);
            let low_width = [locomotive_data(), carriage_data()]
                .iter()
                .flat_map(|d| d.all().into_iter().map(|m| m.positions.clone()))
                .flatten()
                .filter(|p| p[1] < 0.7)
                .map(|p| p[0].abs())
                .fold(0.0, f32::max);
            for (name, points, width) in [
                ("what stands on platforms", standing, HALF_WIDTH),
                ("platforms, for the wheels", tops, low_width),
            ] {
                let found = room(&points, width);
                println!("room to {name}: {found:?}");
                assert!(found.0 > 0.4, "{name}: {found:?}");
            }
        });
    }

    #[test]
    fn its_pantograph_is_on_the_wire() {
        use crate::lineside::test_util::with_real;
        use crate::scenery::place_lineside;
        use crate::wires::{spans, supports};
        with_real(|around, route| {
            let second = around.second.unwrap();
            let reach = reach(around, route);
            let line = supports(around, &place_lineside(around, route).avoid);
            let wires: Vec<(Vec3, Vec3)> = line.windows(2).flat_map(spans).collect();
            let top = locomotive_data().bounds().1.y;
            let (mut widest, mut height) = (0.0_f32, 0.0_f32);
            let mut s = 20.0;
            while s < second.length().min(reach + 40.0) - 40.0 {
                let pose = pose(second, s, &kinds()[0]);
                let head = pose.transform_point(Vec3::new(0.0, top, 2.8));
                let closest = wires
                    .iter()
                    .map(|&(a, b)| {
                        let u = (head - a).xz().dot((b - a).xz()) / (b - a).xz().length_squared();
                        pose.rotation.inverse() * (a.lerp(b, u.clamp(0.0, 1.0)) - head)
                    })
                    .min_by(|a, b| a.length().total_cmp(&b.length()))
                    .unwrap();
                widest = widest.max(closest.x.abs());
                height = height.max(closest.y.abs());
                s += 3.0;
            }
            println!("wire at most {widest} m from the middle, {height} m off in height");
            // The flat part of its head reaches 0.57 m to each side.
            assert!(widest < 0.5 && height < 0.16, "{widest} {height}");
        });
    }

    #[test]
    fn lights_sit_on_the_ends_of_the_train() {
        use crate::mesh_data::test_util::assert_valid;
        let ends = [
            (LOCO_LENGTH, locomotive_data()),
            (CARRIAGE_LENGTH, trailer_data()),
        ];
        for (length, body) in ends {
            let (half, top) = (length / 2.0, top_light(length));
            for m in [headlights_data(half, top), rear_lights_data(half)] {
                assert_valid(&m, "lights");
                let (lo, hi) = m.bounds();
                // In front of the end, but not beyond the buffers, and within the sides.
                assert!(lo.z < -half && lo.z > body.bounds().0.z, "{lo}");
                assert!(hi.x < 1.45 && lo.y > 1.2 && hi.y < 4.0, "{lo} {hi}");
            }
        }
        let lamp_box = lamp_box_data(top_light(LOCO_LENGTH));
        assert_valid(&lamp_box, "lamp box");
        assert!(lamp_box.bounds().1.y < 4.0);
    }

    /// Everything of both trains in a world without a window.
    fn world() -> World {
        let (track, route, timetable) = real();
        let mut service = Service::new(&route, Section::North, Leg::Outbound).unwrap();
        service.phase = Phase::Running;
        let mut world = World::new();
        let (mut meshes, mut materials) = (Assets::default(), Assets::default());
        let train = Train {
            head_s: 1390.25,
            speed: 0.0,
        };
        let second = route.second_track.as_ref().unwrap();
        let oncoming = timetable.at(&service);
        let mut commands = world.commands();
        spawn_train(&mut commands, &mut meshes, &mut materials, &track, &train);
        spawn_oncoming(
            &mut commands,
            &mut meshes,
            &mut materials,
            second,
            &oncoming,
        );
        world.flush();
        world.insert_resource(train);
        world.insert_resource(oncoming);
        world.insert_resource(timetable);
        world.insert_resource(service);
        world.insert_resource(track);
        world.insert_resource(route);
        world
    }

    fn run_systems(world: &mut World) {
        world.run_system_once(run_oncoming).unwrap();
        world.run_system_once(animate_doors).unwrap();
        world.run_system_once(place_vehicles).unwrap();
        world.run_system_once(place_oncoming).unwrap();
        world.run_system_once(light_ends).unwrap();
    }

    #[test]
    fn each_train_keeps_to_its_own_track_and_doors() {
        let mut world = world();
        {
            let mut service = world.resource_mut::<Service>();
            (service.doors, service.door_side, service.clock) = (1.0, 1.0, 250.0);
        }
        run_systems(&mut world);
        let (track, route) = (world.resource::<Track>().clone(), real().1);
        let second = route.second_track.unwrap();
        let on = |t: &Track, p: Vec3| t.position(t.nearest(p).0).xz().distance(p.xz()) < 0.4;
        let places = |world: &mut World| {
            let mut own = world.query::<(&Vehicle, &Transform)>();
            let own: Vec<Vec3> = own.iter(world).map(|(_, t)| t.translation).collect();
            let mut other = world.query::<(&OncomingVehicle, &Transform)>();
            let other: Vec<Transform> = other.iter(world).map(|(_, t)| *t).collect();
            (own, other)
        };
        let (own, other) = places(&mut world);
        assert_eq!((own.len(), other.len()), (5, 5));
        assert!(own.iter().all(|&p| on(&track, p)));
        let front_s = world.resource::<Oncoming>().front_s;
        for (t, v) in other.iter().zip(consist_vehicles()) {
            assert!(on(&second, t.translation));
            let at = second.nearest(t.translation).0;
            assert!((at - front_s - v.centre_offset).abs() < 0.2, "{at}");
            // Every vehicle faces Stavanger, whichever way the train goes.
            assert!(t.forward().dot(second.tangent(at)) < -0.99);
        }
        // It moves on while ours stands.
        world.resource_mut::<Service>().clock += 1.0;
        run_systems(&mut world);
        let (own_later, other_later) = places(&mut world);
        assert_eq!(own, own_later);
        let moved = other[0].translation.distance(other_later[0].translation);
        let speed = world.resource::<Oncoming>().speed.abs();
        assert!(
            moved > 5.0 && (moved - speed).abs() < 0.5,
            "{moved} m at {speed} m/s"
        );

        // Half of our doors are open, none of the other train's.
        let mut leaves = world.query::<(&DoorLeaf, &ChildOf)>();
        let parents: Vec<Entity> = leaves.iter(&world).map(|(_, c)| c.parent()).collect();
        assert_eq!(parents.len(), 16);
        assert!(parents.iter().all(|&p| world.get::<Vehicle>(p).is_some()));
    }

    #[test]
    fn white_lights_lead_and_red_ones_follow() {
        let mut world = world();
        for leg in LEGS {
            {
                let mut service = world.resource_mut::<Service>();
                service.leg = leg;
                service.clock = service.stops[0].depart + 120.0 + 60.0;
            }
            run_systems(&mut world);
            let speed = world.resource::<Oncoming>().speed;
            assert!(speed.abs() > 10.0);
            let second = world.resource::<Route>().second_track.clone().unwrap();
            let (front_s, tail_s) = {
                let o = world.resource::<Oncoming>();
                (o.front_s, o.tail_s())
            };
            let mut lights = world.query::<(
                &EndLight,
                &Visibility,
                &Transform,
                &ChildOf,
                &MeshMaterial3d<StandardMaterial>,
            )>();
            let mut lit = Vec::new();
            for (light, visibility, local, parent, material) in lights.iter(&world) {
                if *visibility == Visibility::Hidden {
                    continue;
                }
                let pose = world.get::<Transform>(parent.parent()).unwrap();
                let vehicle = world.get::<OncomingVehicle>(parent.parent()).unwrap().0;
                let end = Vec3::NEG_Z * vehicle.length / 2.0;
                let at = second.nearest((*pose * *local).transform_point(end)).0;
                let leading = if speed < 0.0 { front_s } else { tail_s };
                let rear = if speed < 0.0 { tail_s } else { front_s };
                // The locomotive carries the headlights on the way to Stavanger.
                let white = light.leg
                    == if vehicle.length == LOCO_LENGTH {
                        Leg::Outbound
                    } else {
                        Leg::Return
                    };
                let want = if white { leading } else { rear };
                assert!((at - want).abs() < 0.3, "{at} for {want}, {leg:?}");
                lit.push((white, material.0.clone()));
            }
            lit.sort_by_key(|l| l.0);
            assert_eq!(lit.len(), 2);
            assert!(!lit[0].0 && lit[1].0 && lit[0].1 != lit[1].1);
        }
    }
}
