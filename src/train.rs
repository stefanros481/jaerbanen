//! Procedural train: a modern electric locomotive and carriages, placed on the track
//! by their bogie positions so the vehicles follow curves.
//!
//! Vehicle-local axes: +X right, +Y up, front = -Z. The origin is on the rail head,
//! centred between the two bogies, so `y = 0` is the top of the rails.

use bevy::prelude::*;

use crate::conditions::Conditions;
use crate::controls::Controls;
use crate::lamps::{Glow, Switched, TRAIN_WINDOWS};
use crate::mesh_data::MeshData;
use crate::oncoming::spawn_end_lights;
use crate::physics::{DriveInput, Grip, MAX_DT, slope_accel, step_speed, wheels_slip};
use crate::service::Service;
use crate::track::Track;
use crate::track_mesh::{GAUGE, RAIL_TOP};
use crate::wires::CONTACT_HEIGHT;

const WHEEL_RADIUS: f32 = 0.46;
const WHEEL_WIDTH: f32 = 0.13;
const FLANGE_RADIUS: f32 = 0.50;
const FLANGE_WIDTH: f32 = 0.03;
pub const WHEELBASE: f32 = 2.6;
const BODY_FLOOR: f32 = 1.0;
const COUPLING_GAP: f32 = 1.0;
const CARRIAGES: usize = 4;

pub const LOCO_LENGTH: f32 = 20.0;
pub const LOCO_BOGIE_HALF: f32 = 6.0;
pub const CARRIAGE_LENGTH: f32 = 24.0;
pub const CARRIAGE_BOGIE_HALF: f32 = 8.5;

/// One mesh per material so each vehicle needs only a few draw calls.
#[derive(Default, Debug)]
pub struct VehicleData {
    pub paint: MeshData,
    pub accent: MeshData,
    pub dark: MeshData,
    pub steel: MeshData,
    /// Of the cabs.
    pub glass: MeshData,
    /// Of the passengers, lit when it is dark. The locomotive has none.
    pub windows: MeshData,
}

impl VehicleData {
    #[cfg(test)]
    pub fn all(&self) -> Vec<&MeshData> {
        let all = [
            &self.paint,
            &self.accent,
            &self.dark,
            &self.steel,
            &self.glass,
            &self.windows,
        ];
        let there = |m: &&MeshData| !m.positions.is_empty();
        all.into_iter().filter(there).collect()
    }

    #[cfg(test)]
    pub fn bounds(&self) -> (Vec3, Vec3) {
        self.all()
            .iter()
            .filter(|m| !m.positions.is_empty())
            .map(|m| m.bounds())
            .fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |a, b| {
                (a.0.min(b.0), a.1.max(b.1))
            })
    }
}

/// Wheelsets, axles and the frame for one bogie centred at `z` (steel + dark meshes).
fn push_bogie(data: &mut VehicleData, z: f32) {
    let wheel_x = GAUGE / 2.0;
    let flange_off = WHEEL_WIDTH / 2.0 + FLANGE_WIDTH / 2.0;
    for axle in [-WHEELBASE / 2.0, WHEELBASE / 2.0] {
        let zc = z + axle;
        data.steel
            .push_cylinder(Vec3::new(0.0, WHEEL_RADIUS, zc), Vec3::X, 0.08, GAUGE, 12);
        for side in [-1.0_f32, 1.0] {
            data.steel.push_cylinder(
                Vec3::new(side * wheel_x, WHEEL_RADIUS, zc),
                Vec3::X,
                WHEEL_RADIUS,
                WHEEL_WIDTH,
                24,
            );
            // Flange sits on the inner (gauge) side of the tread.
            data.steel.push_cylinder(
                Vec3::new(side * (wheel_x - flange_off), WHEEL_RADIUS, zc),
                Vec3::X,
                FLANGE_RADIUS,
                FLANGE_WIDTH,
                24,
            );
        }
    }
    // Bogie frame between the wheels.
    data.dark.push_aabb(
        Vec3::new(-0.55, 0.55, z - WHEELBASE / 2.0 - 0.4),
        Vec3::new(0.55, 0.85, z + WHEELBASE / 2.0 + 0.4),
    );
}

/// Buffers and a central coupler at one end (`dir` = -1 front, +1 rear).
fn push_end_gear(data: &mut VehicleData, half_length: f32, dir: f32) {
    let z0 = dir * half_length;
    for side in [-0.9_f32, 0.9] {
        let (a, b) = (z0, z0 + dir * 0.4);
        data.steel.push_aabb(
            Vec3::new(side - 0.12, BODY_FLOOR + 0.05, a.min(b)),
            Vec3::new(side + 0.12, BODY_FLOOR + 0.29, a.max(b)),
        );
    }
    let (a, b) = (z0, z0 + dir * 0.5);
    data.dark.push_aabb(
        Vec3::new(-0.12, BODY_FLOOR - 0.15, a.min(b)),
        Vec3::new(0.12, BODY_FLOOR + 0.05, a.max(b)),
    );
}

/// The nose of a cab: it slopes back by `NOSE_RAKE` from `NOSE_BASE` up to the roof (m).
pub const NOSE_BASE: f32 = 2.0;
pub const NOSE_RAKE: f32 = 1.8;
pub const CAB_ROOF: f32 = 3.7;
/// Length of the cab, from the end of the vehicle to the back wall (m).
pub const CAB_LENGTH: f32 = 3.5;
/// The windscreen: half its width, and half its height along the slope as a part of the slope.
pub const WINDSCREEN_HALF: f32 = 1.3;
pub const WINDSCREEN_PART: f32 = 0.35;
/// Corners of the windows on each side of a cab: (metres behind the end, height above the rail).
pub const CAB_WINDOWS: [[Vec2; 4]; 2] = [
    [
        Vec2::new(0.78, 2.45),
        Vec2::new(1.95, 2.45),
        Vec2::new(1.95, 3.3),
        Vec2::new(1.68, 3.3),
    ],
    [
        Vec2::new(2.1, 2.45),
        Vec2::new(3.2, 2.45),
        Vec2::new(3.2, 3.3),
        Vec2::new(2.1, 3.3),
    ],
];

/// Windscreen, side windows and headlights of the cab at one end (`end` = -1 front, +1 rear).
fn push_cab_outside(d: &mut VehicleData, half_l: f32, half_w: f32, end: f32) {
    let lo = Vec2::new(end * half_l, NOSE_BASE);
    let hi = Vec2::new(end * (half_l - NOSE_RAKE), CAB_ROOF);
    let along = (hi - lo).normalize();
    let mut out = Vec2::new(-along.y, along.x);
    if out.y < 0.0 {
        out = -out;
    }
    let mid = (lo + hi) * 0.5 + out * 0.03;
    let to3 = |p: Vec2| Vec3::new(0.0, p.y, p.x);
    d.glass.push_oriented_box(
        to3(mid),
        [Vec3::X, to3(along), to3(out)],
        Vec3::new(WINDSCREEN_HALF, (hi - lo).length() * WINDSCREEN_PART, 0.03),
    );
    for side in [-1.0_f32, 1.0] {
        let x = side * (half_w + 0.01);
        for window in CAB_WINDOWS {
            let profile = window.map(|p| Vec2::new(end * (half_l - p.x), p.y));
            d.glass
                .push_prism(&profile, Vec3::Z, Vec3::Y, Vec3::X, x - 0.01, x + 0.01);
        }
        d.accent.push_aabb(
            Vec3::new(side * 0.8 - 0.15, 1.35, end * (half_l + 0.02) - 0.02),
            Vec3::new(side * 0.8 + 0.15, 1.6, end * (half_l + 0.02) + 0.02),
        );
    }
}

/// Modern electric locomotive, 20 m, 3.0 m wide, 4.0 m above the rail head without its pantograph.
pub fn locomotive_data() -> VehicleData {
    let mut d = VehicleData::default();
    let (half_l, half_w) = (LOCO_LENGTH / 2.0, 1.5);
    let roof = CAB_ROOF;

    // Body: side profile in (z, y), extruded across x. Raked nose at both ends.
    let nose_base = NOSE_BASE;
    let nose_top_z = half_l - NOSE_RAKE;
    let profile = [
        Vec2::new(-half_l, BODY_FLOOR),
        Vec2::new(half_l, BODY_FLOOR),
        Vec2::new(half_l, nose_base),
        Vec2::new(nose_top_z, roof),
        Vec2::new(-nose_top_z, roof),
        Vec2::new(-half_l, nose_base),
    ];
    d.paint
        .push_prism(&profile, Vec3::Z, Vec3::Y, Vec3::X, -half_w, half_w);

    for end in [-1.0_f32, 1.0] {
        push_cab_outside(&mut d, half_l, half_w, end);
    }

    // Ventilation grilles and a livery stripe on both sides.
    for side in [-1.0_f32, 1.0] {
        let x = side * (half_w + 0.01);
        for i in 0..5 {
            let z = -4.8 + 2.4 * i as f32;
            d.dark.push_aabb(
                Vec3::new(x - 0.01, 1.7, z - 0.7),
                Vec3::new(x + 0.01, 3.1, z + 0.7),
            );
        }
        d.accent.push_aabb(
            Vec3::new(x - 0.015, 1.25, -half_l + 0.1),
            Vec3::new(x + 0.015, 1.5, half_l - 0.1),
        );
    }

    // Roof: vents and a raised pantograph.
    for z in [-5.0_f32, -2.5, 0.0, 4.5] {
        d.dark.push_aabb(
            Vec3::new(-0.7, roof, z - 0.5),
            Vec3::new(0.7, roof + 0.25, z + 0.5),
        );
    }
    d.steel
        .push_aabb(Vec3::new(-0.5, roof, 1.6), Vec3::new(0.5, roof + 0.1, 3.4));
    // One lower arm to the knee, and two thin ones from there to the head on the wire.
    let head = CONTACT_HEIGHT - 0.015;
    let knee = Vec3::new(0.0, 4.75, 1.5);
    d.steel
        .push_beam(Vec3::new(0.0, roof + 0.1, 3.2), knee, 0.12, 0.1);
    d.steel
        .push_beam(knee - Vec3::X * 0.15, knee + Vec3::X * 0.15, 0.08, 0.08);
    for side in [-1.0_f32, 1.0] {
        d.steel.push_beam(
            knee + Vec3::X * (0.12 * side),
            Vec3::new(0.4 * side, head - 0.08, 2.8),
            0.05,
            0.05,
        );
        // Horns, bent down so that the wire cannot get under the head.
        for z in [2.65, 2.95] {
            d.steel.push_beam(
                Vec3::new(0.55 * side, head - 0.03, z),
                Vec3::new(0.85 * side, head - 0.25, z),
                0.05,
                0.05,
            );
        }
    }
    for z in [2.65_f32, 2.95] {
        d.steel.push_aabb(
            Vec3::new(-0.57, head - 0.06, z - 0.04),
            Vec3::new(0.57, head, z + 0.04),
        );
    }
    for x in [-0.4_f32, 0.4] {
        d.steel.push_aabb(
            Vec3::new(x - 0.03, head - 0.1, 2.61),
            Vec3::new(x + 0.03, head - 0.05, 2.99),
        );
    }

    // Underfloor equipment, end gear and bogies.
    d.dark
        .push_aabb(Vec3::new(-1.1, 0.65, -3.5), Vec3::new(1.1, BODY_FLOOR, 3.5));
    for end in [-1.0_f32, 1.0] {
        push_end_gear(&mut d, half_l, end);
    }
    for z in [-LOCO_BOGIE_HALF, LOCO_BOGIE_HALF] {
        push_bogie(&mut d, z);
    }
    d
}

/// Door positions along a carriage, either way from its centre, and door width (m).
const DOOR_Z: f32 = 11.0;
/// The last carriage has a cab at its rear end, so the door there is further in (m).
const TRAILER_DOOR_Z: f32 = 7.8;
const DOOR_WIDTH: f32 = 1.2;

/// Where the doors of a carriage are along it: of the driving trailer or of the others.
fn door_zs(trailer: bool) -> [f32; 2] {
    [-DOOR_Z, if trailer { TRAILER_DOOR_Z } else { DOOR_Z }]
}

/// Sliding door leaf of a carriage. It hangs outside the body, in front of the dark doorway.
#[derive(Component, Debug)]
pub struct DoorLeaf {
    /// +1 right of the direction of increasing `s`, -1 left.
    side: f32,
    /// Position along the carriage when closed.
    closed_z: f32,
}

/// Door leaf centred on its own origin, standing on the carriage floor.
pub fn door_leaf_data(colour: Color) -> MeshData {
    let mut m = MeshData::default();
    let half = DOOR_WIDTH / 2.0;
    m.push_aabb(Vec3::new(-0.015, 1.1, -half), Vec3::new(0.015, 3.2, half));
    m.fill_color(colour.to_linear().to_f32_array());
    m.push_aabb(Vec3::new(-0.02, 1.9, -0.35), Vec3::new(0.02, 2.95, 0.35));
    m.fill_color(Color::srgb(0.04, 0.05, 0.07).to_linear().to_f32_array());
    m
}

/// Offset of a door leaf from its carriage; opening slides it towards the middle.
fn door_leaf_position(leaf: &DoorLeaf, open: f32) -> Vec3 {
    let slide = -leaf.closed_z.signum() * DOOR_WIDTH * open;
    Vec3::new(leaf.side * 1.50, 0.0, leaf.closed_z + slide)
}

/// Slides the doors on the platform side as far as the service has opened them.
pub fn animate_doors(service: Res<Service>, mut leaves: Query<(&DoorLeaf, &mut Transform)>) {
    for (leaf, mut transform) in &mut leaves {
        let open = if leaf.side == service.door_side {
            service.doors
        } else {
            0.0
        };
        let position = door_leaf_position(leaf, open);
        if transform.translation != position {
            transform.translation = position;
        }
    }
}

/// A door of the train when it stands at a platform.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DoorPlace {
    /// Distance along the track of its middle (m).
    pub s: f32,
    /// Direction along the track to the middle of its carriage (+1 / -1), away from the door of
    /// the next carriage.
    pub inwards: f32,
}

/// The passenger doors on one side of a train standing with its head at `head_s`.
pub fn door_places(track: &Track, head_s: f32) -> Vec<DoorPlace> {
    let mut doors = Vec::new();
    for (i, v) in consist_vehicles().iter().enumerate().skip(1) {
        let (pos, rot) = vehicle_pose(track, head_s - v.centre_offset, v.bogie_half);
        for z in door_zs(i == CARRIAGES) {
            doors.push(DoorPlace {
                s: track.nearest(pos + rot * Vec3::Z * z).0,
                inwards: z.signum(),
            });
        }
    }
    doors
}

/// Passenger carriage, 24 m, 2.9 m wide, 3.8 m above the rail head.
pub fn carriage_data() -> VehicleData {
    car_data(false)
}

/// The last carriage: a driving trailer, with a cab like the locomotive's at its rear end.
pub fn trailer_data() -> VehicleData {
    car_data(true)
}

/// Middles of the windows along a carriage, and half their width (m).
fn window_zs(trailer: bool) -> impl Iterator<Item = f32> {
    // The driving trailer has a door and the cab where the last two would be.
    (0..if trailer { 6 } else { 8 }).map(|i| -9.1 + 2.6 * i as f32)
}
const WINDOW_HALF: f32 = 0.9;

fn car_data(trailer: bool) -> VehicleData {
    let mut d = VehicleData::default();
    let (half_l, half_w) = (CARRIAGE_LENGTH / 2.0, 1.45);
    let roof = 3.8;

    // Cross-section in (x, y) with chamfered roof, extruded along z.
    let profile = [
        Vec2::new(-half_w, BODY_FLOOR),
        Vec2::new(half_w, BODY_FLOOR),
        Vec2::new(half_w, 3.1),
        Vec2::new(1.0, roof),
        Vec2::new(-1.0, roof),
        Vec2::new(-half_w, 3.1),
    ];
    let body_end = if trailer { half_l - CAB_LENGTH } else { half_l };
    d.paint
        .push_prism(&profile, Vec3::X, Vec3::Y, Vec3::Z, -half_l, body_end);
    if trailer {
        // Side profile in (z, y), extruded across x, like the locomotive.
        let cab = [
            Vec2::new(body_end, BODY_FLOOR),
            Vec2::new(half_l, BODY_FLOOR),
            Vec2::new(half_l, NOSE_BASE),
            Vec2::new(half_l - NOSE_RAKE, CAB_ROOF),
            Vec2::new(body_end, CAB_ROOF),
        ];
        d.paint
            .push_prism(&cab, Vec3::Z, Vec3::Y, Vec3::X, -half_w, half_w);
        push_cab_outside(&mut d, half_l, half_w, 1.0);
    }

    let doors = door_zs(trailer);
    let half_door = DOOR_WIDTH / 2.0;
    for side in [-1.0_f32, 1.0] {
        let x = side * (half_w + 0.01);
        for z in window_zs(trailer) {
            d.windows.push_aabb(
                Vec3::new(x - 0.01, 2.0, z - WINDOW_HALF),
                Vec3::new(x + 0.01, 3.0, z + WINDOW_HALF),
            );
        }
        for z in doors {
            d.dark.push_aabb(
                Vec3::new(x - 0.015, 1.1, z - half_door),
                Vec3::new(x + 0.015, 3.2, z + half_door),
            );
        }
        // Stripe along the side, interrupted at the doors.
        for (z0, z1) in [
            (-half_l + 0.1, doors[0] - half_door),
            (doors[0] + half_door, doors[1] - half_door),
            (doors[1] + half_door, half_l - 0.1),
        ] {
            d.accent.push_aabb(
                Vec3::new(x - 0.015, 1.25, z0),
                Vec3::new(x + 0.015, 1.55, z1),
            );
        }
    }

    // Roof air-conditioning strip, underfloor equipment, end gear and bogies.
    d.dark
        .push_aabb(Vec3::new(-0.6, roof, -8.0), Vec3::new(0.6, roof + 0.2, 8.0));
    d.dark
        .push_aabb(Vec3::new(-1.1, 0.65, -4.5), Vec3::new(1.1, BODY_FLOOR, 4.5));
    for end in [-1.0_f32, 1.0] {
        push_end_gear(&mut d, half_l, end);
    }
    for z in [-CARRIAGE_BOGIE_HALF, CARRIAGE_BOGIE_HALF] {
        push_bogie(&mut d, z);
    }
    d
}

/// A vehicle of the player's train. Those of the other train carry it inside a component of
/// their own, so that what moves, films or listens to the player's train passes them by.
#[derive(Component, Debug, Clone, Copy)]
pub struct Vehicle {
    /// Distance from the head of the train back to this vehicle's centre.
    pub centre_offset: f32,
    #[allow(dead_code)] // read by tests; needed for coupler placement later
    pub length: f32,
    pub bogie_half: f32,
}

/// Distance along the track of the front of the locomotive, and its signed speed
/// along +s in m/s (negative when reversing).
#[derive(Resource, Debug)]
pub struct Train {
    pub head_s: f32,
    pub speed: f32,
}

impl Train {
    /// Track distance of the end of the train that leads in direction `dir` (+1 / -1).
    pub fn leading_s(&self, dir: f32) -> f32 {
        if dir >= 0.0 {
            self.head_s
        } else {
            self.head_s - train_length()
        }
    }

    /// Average slope under the train: metres of rise per metre along +s. Using the heights
    /// of the two ends makes it change smoothly over a crest without any filtering.
    pub fn gradient(&self, track: &Track) -> f32 {
        let length = train_length();
        (track.position(self.head_s).y - track.position(self.head_s - length).y) / length
    }
}

/// Total length of the consist including coupling gaps (m).
pub fn train_length() -> f32 {
    consist_vehicles()
        .last()
        .map_or(0.0, |v| v.centre_offset + v.length / 2.0)
}

/// Vehicle specs in order from the head: (length, bogie half spacing).
fn consist() -> Vec<(f32, f32)> {
    let mut v = vec![(LOCO_LENGTH, LOCO_BOGIE_HALF)];
    v.extend(std::iter::repeat_n(
        (CARRIAGE_LENGTH, CARRIAGE_BOGIE_HALF),
        CARRIAGES,
    ));
    v
}

/// Builds the consist with each vehicle's centre offset behind the head.
pub fn consist_vehicles() -> Vec<Vehicle> {
    let mut offset = 0.0;
    consist()
        .into_iter()
        .map(|(length, bogie_half)| {
            let v = Vehicle {
                centre_offset: offset + length / 2.0,
                length,
                bogie_half,
            };
            offset += length + COUPLING_GAP;
            v
        })
        .collect()
}

/// World pose of a vehicle whose centre is at distance `s_centre` along the track.
/// The body sits midway between its two bogies and points along the line joining them.
pub fn vehicle_pose(track: &Track, s_centre: f32, bogie_half: f32) -> (Vec3, Quat) {
    let lift = Vec3::Y * RAIL_TOP;
    let front = track.position(s_centre + bogie_half) + lift;
    let rear = track.position(s_centre - bogie_half) + lift;
    let forward = (front - rear).normalize_or_zero();
    let right = forward.cross(Vec3::Y).normalize_or_zero();
    let rotation = Quat::from_mat3(&Mat3::from_cols(right, Vec3::Y, -forward));
    ((front + rear) * 0.5, rotation)
}

/// Colours of a train.
pub struct Livery {
    pub loco_paint: Color,
    pub loco_accent: Color,
    pub car_paint: Color,
    pub car_accent: Color,
    pub doors: Color,
}

const OWN_LIVERY: Livery = Livery {
    loco_paint: Color::srgb(0.08, 0.18, 0.45),
    loco_accent: Color::srgb(0.95, 0.75, 0.10),
    car_paint: Color::srgb(0.78, 0.80, 0.83),
    car_accent: Color::srgb(0.08, 0.18, 0.45),
    doors: Color::srgb(0.12, 0.27, 0.60),
};

/// A vehicle that has been spawned, with the leaves of its doors.
pub struct SpawnedVehicle {
    pub id: Entity,
    pub vehicle: Vehicle,
    leaves: Vec<(Entity, DoorLeaf)>,
}

/// Dark behind, and smooth enough to reflect the sky.
fn glass_material() -> StandardMaterial {
    StandardMaterial {
        base_color: Color::srgb(0.035, 0.045, 0.06),
        perceptual_roughness: 0.07,
        reflectance: 0.9,
        ..default()
    }
}

/// Spawns the vehicles of a train at the origin, from the locomotive back, with closed doors.
pub fn spawn_vehicles(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    livery: &Livery,
) -> Vec<SpawnedVehicle> {
    // The windows get their own, as they are lit when it is dark.
    let glass = materials.add(glass_material());
    let windows = materials.add(glass_material());
    let mut paint = |c: Color, metallic: f32, rough: f32| {
        materials.add(StandardMaterial {
            base_color: c,
            metallic,
            perceptual_roughness: rough,
            ..default()
        })
    };
    let loco_paint = paint(livery.loco_paint, 0.3, 0.45);
    let loco_accent = paint(livery.loco_accent, 0.1, 0.5);
    let car_paint = paint(livery.car_paint, 0.3, 0.45);
    let car_accent = paint(livery.car_accent, 0.1, 0.5);
    let dark = paint(Color::srgb(0.04, 0.05, 0.07), 0.2, 0.2);
    let steel = paint(Color::srgb(0.40, 0.41, 0.43), 0.9, 0.4);

    commands.spawn(Switched {
        material: windows.clone(),
        glow: Glow::Lit(TRAIN_WINDOWS),
    });

    let leaf_paint = paint(Color::WHITE, 0.1, 0.5); // coloured per vertex

    let mut add = |d: MeshData| meshes.add(d.into_mesh());
    let leaf_mesh = add(door_leaf_data(livery.doors));
    let [car_windows, trailer_windows] = [carriage_data(), trailer_data()].map(|d| add(d.windows));
    let mut add_all = |d: VehicleData| [d.paint, d.accent, d.dark, d.steel, d.glass].map(&mut add);
    let loco_handles = add_all(locomotive_data());
    let car_handles = add_all(carriage_data());
    let trailer_handles = add_all(trailer_data());

    let mut spawned = Vec::new();
    for (i, vehicle) in consist_vehicles().into_iter().enumerate() {
        let trailer = i == CARRIAGES;
        let (handles, mats) = if i == 0 {
            (
                &loco_handles,
                [&loco_paint, &loco_accent, &dark, &steel, &glass],
            )
        } else {
            let handles = if trailer {
                &trailer_handles
            } else {
                &car_handles
            };
            (handles, [&car_paint, &car_accent, &dark, &steel, &glass])
        };
        let has_cab = i == 0 || trailer;
        let mut leaves = Vec::new();
        let id = commands
            .spawn((Transform::default(), Visibility::default()))
            .with_children(|parent| {
                // Vehicles without a cab have no such glass.
                let parts = handles.iter().zip(mats).take(if has_cab { 5 } else { 4 });
                for (h, m) in parts {
                    parent.spawn((Mesh3d(h.clone()), MeshMaterial3d(m.clone())));
                }
                if i == 0 {
                    return; // no passengers in the locomotive
                }
                let car_glass = if trailer {
                    &trailer_windows
                } else {
                    &car_windows
                };
                parent.spawn((Mesh3d(car_glass.clone()), MeshMaterial3d(windows.clone())));
                for side in [-1.0, 1.0] {
                    for closed_z in door_zs(trailer) {
                        let leaf = DoorLeaf { side, closed_z };
                        let door = parent.spawn((
                            Mesh3d(leaf_mesh.clone()),
                            MeshMaterial3d(leaf_paint.clone()),
                            Transform::from_translation(door_leaf_position(&leaf, 0.0)),
                        ));
                        leaves.push((door.id(), leaf));
                    }
                }
            })
            .id();
        spawned.push(SpawnedVehicle {
            id,
            vehicle,
            leaves,
        });
    }
    spawned
}

/// Spawns the player's train.
pub fn spawn_train(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    track: &Track,
    train: &Train,
) {
    let vehicles = spawn_vehicles(commands, meshes, materials, &OWN_LIVERY);
    for end in spawn_end_lights(commands, meshes, materials, &vehicles) {
        let leads = if end.loco { 1.0 } else { -1.0 };
        for (id, dir) in [(end.white, leads), (end.red, -leads)] {
            commands.entity(id).insert(OwnEndLight { dir });
        }
    }
    for spawned in vehicles {
        let vehicle = spawned.vehicle;
        let (pos, rot) = vehicle_pose(
            track,
            train.head_s - vehicle.centre_offset,
            vehicle.bogie_half,
        );
        commands
            .entity(spawned.id)
            .insert((vehicle, Transform::from_translation(pos).with_rotation(rot)));
        // Only these open: the doors of the other train stay shut.
        for (door, leaf) in spawned.leaves {
            commands.entity(door).insert(leaf);
        }
    }
}

/// Lights at an end of the player's train, on when it goes in direction `dir`.
#[derive(Component)]
pub struct OwnEndLight {
    pub dir: f32,
}

/// Closest the front of the locomotive and the tail may get to the ends of an open line.
const BUFFER_MARGIN: f32 = 0.5;

/// Range the head of the train may occupy on an open line (whole train between the ends).
pub fn head_limits(track: &Track) -> Option<(f32, f32)> {
    (!track.is_closed()).then(|| {
        (
            train_length() + BUFFER_MARGIN,
            track.length() - BUFFER_MARGIN,
        )
    })
}

/// True when the train stands against one of the buffer stops of an open line.
pub fn at_buffer_stop(track: &Track, head_s: f32) -> bool {
    head_limits(track).is_some_and(|(lo, hi)| head_s <= lo + 0.01 || head_s >= hi - 0.01)
}

/// Moves the head by `speed * dt`: wraps on a loop; on an open line it stops dead at the
/// buffer stops. Returns the new (head_s, speed).
///
/// Far along the line `head_s` moves in steps of 2 mm, which is more than a creeping train
/// drives in a frame. What rounding leaves out is kept in `rest` (m) for the next step.
pub fn advance(track: &Track, head_s: f32, speed: f32, rest: &mut f32, dt: f32) -> (f32, f32) {
    let way = speed * dt + *rest;
    let s = head_s + way;
    *rest = way - (s - head_s);
    match head_limits(track) {
        None => (track.wrap(s), speed),
        Some((lo, _)) if s <= lo => (lo, speed.max(0.0)),
        Some((_, hi)) if s >= hi => (hi, speed.min(0.0)),
        Some(_) => (s, speed),
    }
}

/// Where the head stands at the start: the tail 10 m from the buffer stop.
pub fn start_head() -> f32 {
    train_length() + BUFFER_MARGIN + 10.0
}

/// What happened to the train during the last simulation step.
#[derive(Resource, Debug, Default, Clone, Copy)]
pub struct Step {
    /// Simulated time (s); shorter than the frame when that exceeds `MAX_DT`.
    pub dt: f32,
    /// Rate at which the speed fell through driving, braking and slopes (m/s^2), without
    /// buffer impacts.
    pub decel: f32,
    /// The train came to a stand in this step, by its brakes or on a climb.
    pub stopped: bool,
    /// Speed of an impact with a buffer stop (m/s), only in the step it happens.
    pub buffer_speed: Option<f32>,
    /// The wheels spin or slide: the driver asks for more than the rails can take.
    pub slips: bool,
}

/// Advances the train by `dt` seconds. `rest` is for `advance`. It is never more than half a
/// step of `head_s`, about 1 mm, so it does not matter if the train was moved meanwhile.
pub fn step_train(
    track: &Track,
    train: &mut Train,
    input: &DriveInput,
    grip: Grip,
    rest: &mut f32,
    dt: f32,
) -> Step {
    let dt = dt.clamp(0.0, MAX_DT);
    let before = train.speed;
    let driven = step_speed(before, input, slope_accel(train.gradient(track)), grip, dt);
    let (head_s, speed) = advance(track, train.head_s, driven, rest, dt);
    // Pushing against a buffer the train already stands at is not another impact.
    let hit = speed != driven && head_s != train.head_s;
    (train.head_s, train.speed) = (head_s, speed);
    Step {
        dt,
        decel: if dt > 0.0 {
            (before.abs() - driven.abs()) / dt
        } else {
            0.0
        },
        stopped: before != 0.0 && driven == 0.0,
        buffer_speed: hit.then_some(driven.abs()),
        slips: wheels_slip(before, input, grip),
    }
}

/// Steps the dynamics and moves the head of the train along the track.
#[allow(clippy::too_many_arguments)]
pub fn drive_train(
    time: Res<Time>,
    track: Res<Track>,
    controls: Res<Controls>,
    service: Option<Res<Service>>,
    conditions: Res<Conditions>,
    mut train: ResMut<Train>,
    mut step: ResMut<Step>,
    mut rest: Local<f32>,
) {
    let input = controls.drive_input();
    let input = service.map_or(input, |s| s.interlock(input));
    *step = step_train(
        &track,
        &mut train,
        &input,
        conditions.grip(),
        &mut rest,
        time.delta_secs(),
    );
}

pub fn place_vehicles(
    train: Res<Train>,
    track: Res<Track>,
    mut vehicles: Query<(&Vehicle, &mut Transform)>,
) {
    for (vehicle, mut transform) in &mut vehicles {
        let (pos, rot) = vehicle_pose(
            &track,
            train.head_s - vehicle.centre_offset,
            vehicle.bogie_half,
        );
        transform.translation = pos;
        transform.rotation = rot;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::{Reverser, V_MAX};

    #[test]
    fn open_line_train_stops_at_both_buffer_stops() {
        let track = Track::open_line(&[Vec3::ZERO, Vec3::new(0.0, 0.0, -1000.0)]);
        let (lo, hi) = head_limits(&track).unwrap();
        assert!((lo - (train_length() + BUFFER_MARGIN)).abs() < 1e-4);
        // Driving forward into the far end.
        let (mut s, mut v) = (hi - 5.0, 10.0);
        for _ in 0..60 {
            (s, v) = advance(&track, s, v, &mut 0.0, 0.05);
        }
        assert_eq!((s, v), (hi, 0.0));
        assert!(at_buffer_stop(&track, s));
        // Reversing away is allowed, and reversing into the start stops too.
        let (s2, v2) = advance(&track, hi, -5.0, &mut 0.0, 0.1);
        assert!(s2 < hi && v2 == -5.0 && !at_buffer_stop(&track, s2));
        let (s3, v3) = advance(&track, lo + 1.0, -20.0, &mut 0.0, 0.1);
        assert_eq!((s3, v3), (lo, 0.0));
        assert!(at_buffer_stop(&track, s3));
    }

    #[test]
    fn buffer_hit_is_reported_once_and_not_as_braking() {
        let track = Track::open_line(&[Vec3::ZERO, Vec3::new(0.0, 0.0, -1000.0)]);
        let (_, hi) = head_limits(&track).unwrap();
        let mut train = Train {
            head_s: hi - 3.0,
            speed: 5.0,
        };
        let input = DriveInput {
            throttle: 1.0,
            brake: 0.0,
            emergency: false,
            reverser: Reverser::Forward,
        };
        let steps: Vec<Step> = (0..200)
            .map(|_| step_train(&track, &mut train, &input, Grip::Dry, &mut 0.0, 0.02))
            .collect();
        let hits: Vec<f32> = steps.iter().filter_map(|s| s.buffer_speed).collect();
        assert_eq!(hits.len(), 1);
        assert!(hits[0] > 5.0 && hits[0] < 6.0);
        assert!(steps.iter().all(|s| s.decel <= 0.0 && !s.stopped));
        assert_eq!(
            step_train(&track, &mut train, &input, Grip::Dry, &mut 0.0, 0.0).decel,
            0.0
        );
    }

    /// Straight and level, longer than the line to Bryne.
    fn long_track() -> Track {
        Track::open_line(&[Vec3::ZERO, Vec3::new(0.0, 0.0, -30_000.0)])
    }

    #[test]
    fn a_creeping_train_moves_as_far_and_as_evenly_at_29_km_as_at_the_start() {
        let track = long_track();
        for fps in [30.0, 144.0] {
            for speed in [
                0.003_f32, 0.05, 0.13, 0.7, 11.0, -0.003, -0.05, -0.13, -11.0,
            ] {
                let drive = |from: f32| {
                    let (mut s, mut rest) = (from, 0.0);
                    for i in 1..=(20.0 * fps) as i32 {
                        s = advance(&track, s, speed, &mut rest, 1.0 / fps).0;
                        // After every frame it is where it should be, but for the rounding.
                        let want = f64::from(speed) * f64::from(i) / f64::from(fps);
                        let off = f64::from(s) - f64::from(from) - want;
                        assert!(off.abs() < 0.0012, "{off} m off after {i} at {speed} m/s");
                    }
                    s - from
                };
                let (near, far) = (drive(400.0), drive(29_000.0));
                assert!(
                    (near - far).abs() < 0.0012,
                    "{near} vs {far} at {speed} m/s"
                );
            }
        }
    }

    #[test]
    fn a_stop_at_29_km_is_as_exact_as_one_at_the_start() {
        let track = long_track();
        let input = DriveInput {
            throttle: 0.0,
            brake: 0.2,
            emergency: false,
            reverser: Reverser::Forward,
        };
        for dt in [1.0 / 30.0, 1.0 / 144.0] {
            let stop = |from: f32| {
                let (mut train, mut rest) = (train_at(from), 0.0);
                train.speed = 3.0;
                while train.speed != 0.0 {
                    step_train(&track, &mut train, &input, Grip::Dry, &mut rest, dt);
                }
                train.head_s - from
            };
            let (near, far) = (stop(400.0), stop(29_000.0));
            assert!(
                near > 15.0 && (near - far).abs() < 0.0025,
                "{near} vs {far}"
            );
        }
    }

    #[test]
    fn what_rounding_left_out_does_not_matter_when_the_train_is_moved() {
        let track = long_track();
        let (_, hi) = head_limits(&track).unwrap();
        let (mut s, mut rest) = (29_000.0, 0.0);
        let mut most = 0.0_f32;
        for i in 0..5000 {
            // Into the buffer stop as well.
            s = advance(&track, s, 0.013 * i as f32, &mut rest, 1.0 / 144.0).0;
            most = most.max(rest.abs());
        }
        assert_eq!(s, hi);
        assert!(most > 0.0005 && most < 0.001, "{most}");
        // Moved to another place, it neither creeps nor leaves the buffer stop.
        assert_eq!(advance(&track, hi, 1.0, &mut rest, 0.01), (hi, 0.0));
        let mut rest = -most;
        let (there, _) = advance(&track, 500.0, 0.0, &mut rest, 0.01);
        assert!((there - 500.0).abs() < 0.001 && rest.abs() < 2e-5);
    }

    fn real_track() -> Track {
        let dir = std::path::Path::new(crate::route::ASSET_DIR);
        crate::route::load_route(dir).expect("route data").0
    }

    fn train_at(head_s: f32) -> Train {
        Train { head_s, speed: 0.0 }
    }

    /// The steepest climb and descent (along +s) of the real line, with the head there.
    fn steepest(track: &Track) -> [(f32, f32); 2] {
        let (lo, hi) = head_limits(track).unwrap();
        let slopes = (lo as usize..=hi as usize)
            .map(|s| (s as f32, train_at(s as f32).gradient(track)))
            .collect::<Vec<_>>();
        let by_slope = |a: &&(f32, f32), b: &&(f32, f32)| a.1.total_cmp(&b.1);
        [
            *slopes.iter().max_by(by_slope).unwrap(),
            *slopes.iter().min_by(by_slope).unwrap(),
        ]
    }

    #[test]
    fn gradient_on_the_real_route() {
        let track = real_track();
        let [(_, up), (_, down)] = steepest(&track);
        assert!((0.015..=0.017).contains(&up), "steepest climb {up}");
        assert!((-0.010..=-0.009).contains(&down), "steepest descent {down}");
        // At the Paradis stop: up on the way out, so the pull is backwards, and helps
        // the train along on the way back.
        let paradis = train_at(1390.25).gradient(&track);
        assert!((0.006..0.009).contains(&paradis), "Paradis {paradis}");
        assert!(slope_accel(paradis) < 0.0);
    }

    #[test]
    fn gradient_wraps_on_a_loop() {
        let height = |s: f32| 5.0 * (s / 800.0 * std::f32::consts::TAU).sin();
        let track = Track::closed_loop(&[
            Vec3::new(0.0, height(0.0), 0.0),
            Vec3::new(0.0, height(200.0), -200.0),
            Vec3::new(200.0, height(400.0), -200.0),
            Vec3::new(200.0, height(600.0), 0.0),
        ]);
        // The tail is still behind the seam; the slope runs on smoothly across it.
        let before = train_at(track.length() - 0.5).gradient(&track);
        let after = train_at(0.5).gradient(&track);
        assert!(after > 0.01, "{after}");
        assert!((before - after).abs() < 1e-3, "{before} vs {after}");
    }

    #[test]
    fn climb_brings_the_train_to_one_stand() {
        let track = real_track();
        let [(up_s, _), (down_s, _)] = steepest(&track);
        // Coasting uphill, forwards and with the carriages leading.
        for (head_s, speed, reverser) in [
            (up_s, 2.0, Reverser::Forward),
            (down_s, -2.0, Reverser::Reverse),
        ] {
            for dt in [1.0 / 30.0, 1.0 / 144.0] {
                let mut train = Train { head_s, speed };
                let input = DriveInput {
                    throttle: 0.0,
                    brake: 0.0,
                    emergency: false,
                    reverser,
                };
                let mut rest = 0.0;
                let stops = (0..(90.0 / dt) as usize)
                    .filter(|_| {
                        step_train(&track, &mut train, &input, Grip::Dry, &mut rest, dt).stopped
                    })
                    .count();
                assert_eq!((stops, train.speed), (1, 0.0));
            }
        }
    }

    #[test]
    fn service_brake_stops_on_the_steepest_descents() {
        let track = real_track();
        let [(up_s, _), (down_s, _)] = steepest(&track);
        for (head_s, speed) in [(down_s, V_MAX), (up_s, -V_MAX)] {
            let slope = slope_accel(train_at(head_s).gradient(&track));
            assert!(slope * speed > 0.0, "not a descent");
            let input = DriveInput {
                throttle: 0.0,
                brake: 1.0,
                emergency: false,
                reverser: Reverser::Neutral,
            };
            let (mut v, mut t) = (speed, 0.0);
            while v != 0.0 && t < 60.0 {
                v = step_speed(v, &input, slope, Grip::Dry, 0.02);
                t += 0.02;
            }
            assert_eq!(v, 0.0);
        }
    }

    #[test]
    fn emergency_stop_on_a_descent_holds_the_train() {
        use crate::controls::{Controls, Inputs};
        let track = real_track();
        let [(up_s, _), (down_s, _)] = steepest(&track);
        // Down towards Mariero, and with the carriages leading down towards Paradis.
        for (head_s, dir) in [(down_s, 1.0), (up_s, -1.0)] {
            for (fps, grip) in [
                (30.0, Grip::Dry),
                (60.0, Grip::Dry),
                (144.0, Grip::Dry),
                (30.0, Grip::Wet),
                (144.0, Grip::Wet),
            ] {
                // Many speeds, as the last step before the stand differs for each.
                for i in 0..100 {
                    let speed = dir * (3.0 + 0.037 * i as f32);
                    let mut train = Train { head_s, speed };
                    let mut rest = 0.0;
                    let mut controls = Controls::default();
                    let mut inputs = Inputs {
                        emergency_pressed: true,
                        ..default()
                    };
                    for _ in 0..(15.0 * fps) as usize {
                        controls.update(&inputs, 1.0 / fps, train.speed);
                        inputs.emergency_pressed = false;
                        step_train(
                            &track,
                            &mut train,
                            &controls.drive_input(),
                            grip,
                            &mut rest,
                            1.0 / fps,
                        );
                    }
                    let slope = slope_accel(train.gradient(&track));
                    assert!(slope * dir > 0.05, "not a descent");
                    assert_eq!(train.speed, 0.0, "from {speed} m/s at {fps} fps");
                    assert!(!controls.emergency && controls.brake == 0.0);
                }
            }
        }
    }

    #[test]
    fn loop_train_wraps_and_never_hits_a_buffer() {
        let track = Track::demo_loop();
        let l = track.length();
        let (s, v) = advance(&track, l - 1.0, 20.0, &mut 0.0, 0.1);
        assert!((s - 1.0).abs() < 1e-2 && v == 20.0);
        assert!(!at_buffer_stop(&track, 0.0) && head_limits(&track).is_none());
    }
    use crate::mesh_data::test_util::assert_valid;

    #[test]
    fn vehicle_meshes_are_valid() {
        for (name, d) in [
            ("loco", locomotive_data()),
            ("carriage", carriage_data()),
            ("trailer", trailer_data()),
        ] {
            for (k, m) in d.all().iter().enumerate() {
                assert_valid(m, &format!("{name} mesh {k}"));
            }
        }
    }

    #[test]
    fn door_leaves_stay_between_body_and_platform() {
        let data = door_leaf_data(OWN_LIVERY.doors);
        assert_valid(&data, "door leaf");
        let (lo, hi) = data.bounds();
        for side in [-1.0, 1.0] {
            for closed_z in [-DOOR_Z, TRAILER_DOOR_Z, DOOR_Z] {
                let leaf = DoorLeaf { side, closed_z };
                for open in [0.0, 0.5, 1.0] {
                    let p = door_leaf_position(&leaf, open);
                    assert!(p.x.abs() + lo.x > 1.475 && p.x.abs() + hi.x < 1.65);
                    assert!(p.z.abs() + hi.z < CARRIAGE_LENGTH / 2.0);
                }
                // Fully open, the doorway is clear.
                let slid = (door_leaf_position(&leaf, 1.0).z - closed_z).abs();
                assert!(slid >= DOOR_WIDTH - 1e-4);
            }
        }
    }

    #[test]
    fn doors_keep_clear_of_the_cab_the_windows_and_each_other() {
        let half = DOOR_WIDTH / 2.0;
        for trailer in [false, true] {
            let doors = door_zs(trailer);
            // Open, the leaves have slid away from the end and the cab.
            let end = CARRIAGE_LENGTH / 2.0 - if trailer { CAB_LENGTH } else { 0.0 };
            assert!(doors[1] + half < end && doors[0] - half > -CARRIAGE_LENGTH / 2.0);
            for z in window_zs(trailer) {
                assert!(z + WINDOW_HALF < end);
                for d in doors {
                    assert!((z - d).abs() >= half + WINDOW_HALF, "window {z}, door {d}");
                }
            }
        }
    }

    #[test]
    fn loco_dimensions() {
        let (lo, hi) = locomotive_data().bounds();
        assert!(
            ((hi.z - lo.z) - (LOCO_LENGTH + 0.8)).abs() < 0.3,
            "length incl. buffers"
        );
        assert!(hi.x - lo.x <= 3.05, "width {}", hi.x - lo.x);
        // The pantograph touches the contact wire from below.
        assert!((CONTACT_HEIGHT - hi.y) < 0.03 && hi.y < CONTACT_HEIGHT);
        let roof = locomotive_data().dark.bounds().1.y;
        assert!((3.9..4.2).contains(&roof), "height without it {roof}");
        assert!(lo.y > -0.05 && lo.y < 0.0 + 1e-3, "lowest point {}", lo.y);
    }

    #[test]
    fn carriage_dimensions() {
        for data in [carriage_data(), trailer_data()] {
            let (lo, hi) = data.bounds();
            assert!(((hi.z - lo.z) - (CARRIAGE_LENGTH + 0.8)).abs() < 0.3);
            assert!(hi.x - lo.x <= 3.0, "width {}", hi.x - lo.x);
            assert!((hi.y - 4.0).abs() < 0.05, "height {}", hi.y);
        }
    }

    #[test]
    fn wheel_treads_touch_rail_head_and_sit_on_gauge() {
        for d in [locomotive_data(), carriage_data()] {
            let (lo, _) = d.steel.bounds();
            // Flange dips slightly below the rail head; the tread bottom is at y = 0.
            assert!(
                (lo.y + (FLANGE_RADIUS - WHEEL_RADIUS)).abs() < 1e-3,
                "lowest steel {}",
                lo.y
            );
            // Tread vertices at the rail-head height (y ~ 0) must lie on the gauge lines.
            let tread_x: Vec<f32> = d
                .steel
                .positions
                .iter()
                .filter(|p| p[1].abs() < 1e-3 && (p[0].abs() - GAUGE / 2.0).abs() < WHEEL_WIDTH)
                .map(|p| p[0].abs())
                .collect();
            assert!(!tread_x.is_empty());
            assert!(
                tread_x
                    .iter()
                    .all(|x| (x - GAUGE / 2.0).abs() <= WHEEL_WIDTH / 2.0 + 1e-3)
            );
            // Eight wheels worth of tread contact: 2 bogies x 2 axles x 2 sides.
            let contacts = d
                .steel
                .positions
                .iter()
                .filter(|p| p[1].abs() < 1e-3 && p[0].abs() > 0.6)
                .count();
            assert!(contacts >= 8, "contacts {contacts}");
        }
    }

    #[test]
    fn train_length_includes_all_vehicles_and_gaps() {
        let expected = LOCO_LENGTH + CARRIAGES as f32 * (CARRIAGE_LENGTH + COUPLING_GAP);
        assert!((train_length() - expected).abs() < 1e-4);
        let train = Train {
            head_s: 500.0,
            speed: 0.0,
        };
        assert_eq!(train.leading_s(1.0), 500.0);
        assert!((train.leading_s(-1.0) - (500.0 - expected)).abs() < 1e-4);
    }

    #[test]
    fn consist_layout() {
        let v = consist_vehicles();
        assert_eq!(v.len(), 1 + CARRIAGES);
        assert!((v[0].centre_offset - LOCO_LENGTH / 2.0).abs() < 1e-5);
        let gap =
            (v[1].centre_offset - v[1].length / 2.0) - (v[0].centre_offset + v[0].length / 2.0);
        assert!((gap - COUPLING_GAP).abs() < 1e-5);
    }

    #[test]
    fn pose_on_a_straight_follows_the_tangent() {
        // Long thin rectangle: the middle of each long side is nearly straight.
        let track = Track::closed_loop(&[
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, -400.0),
            Vec3::new(100.0, 0.0, -400.0),
            Vec3::new(100.0, 0.0, 0.0),
        ]);
        let s = 100.0;
        let (pos, rot) = vehicle_pose(&track, s, 8.5);
        let forward = rot * -Vec3::Z;
        let chord = (track.position(s + 8.5) - track.position(s - 8.5)).normalize();
        assert!(forward.dot(chord) > 0.9999);
        assert!(forward.dot(track.tangent(s)) > 0.99);
        assert!((pos.y - RAIL_TOP).abs() < 1e-5);
    }

    #[test]
    fn pose_rotation_is_orthonormal_with_up_equal_y() {
        let track = Track::demo_loop();
        let mut s = 0.0;
        while s < track.length() {
            let (_, rot) = vehicle_pose(&track, s, CARRIAGE_BOGIE_HALF);
            assert!((rot.length() - 1.0).abs() < 1e-4);
            assert!((rot * Vec3::Y).dot(Vec3::Y) > 0.9999);
            let (x, y, z) = (rot * Vec3::X, rot * Vec3::Y, rot * Vec3::Z);
            assert!(x.cross(y).dot(z) > 0.9999, "left-handed at s={s}");
            s += 7.0;
        }
    }

    #[test]
    fn bogies_stay_close_to_the_track() {
        // Body centre sits on the chord between bogies; its distance from the true
        // centreline is the mid-ordinate b^2/(2R) <= 0.4 m at R >= 100 m.
        let track = Track::demo_loop();
        let mut s = 0.0;
        while s < track.length() {
            let (pos, _) = vehicle_pose(&track, s, CARRIAGE_BOGIE_HALF);
            let on_track = track.position(s) + Vec3::Y * RAIL_TOP;
            assert!(
                pos.distance(on_track) < 0.45,
                "off track by {} at s={s}",
                pos.distance(on_track)
            );
            s += 5.0;
        }
    }

    #[test]
    fn coupling_gaps_stay_near_one_metre_on_the_whole_loop() {
        let track = Track::demo_loop();
        let vehicles = consist_vehicles();
        let mut head = 0.0;
        while head < track.length() {
            let anchors: Vec<(Vec3, Vec3)> = vehicles
                .iter()
                .map(|v| {
                    let (pos, rot) = vehicle_pose(&track, head - v.centre_offset, v.bogie_half);
                    let half = v.length / 2.0;
                    (
                        pos + rot * Vec3::new(0.0, 0.0, -half),
                        pos + rot * Vec3::new(0.0, 0.0, half),
                    )
                })
                .collect();
            for pair in anchors.windows(2) {
                let gap = pair[0].1.distance(pair[1].0);
                assert!((0.8..=1.25).contains(&gap), "gap {gap} at head_s={head}");
            }
            head += 9.0;
        }
    }
}
