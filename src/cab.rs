//! The driver's cab, seen from inside in the cab view: walls, desk, dials, levers and lamps.
//! One model serves both ends of the train. While it is shown, the vehicle around it is not.
//!
//! Cab axes: +X right, +Y up, forwards = -Z. The origin is on the rail head at the leading end
//! of the train, so `z` is the distance behind that end.

use std::f32::consts::PI;

use bevy::prelude::*;

use crate::camera::{CameraRig, CameraView, anchor};
use crate::controls::Controls;
use crate::lineside::View;
use crate::mesh_data::MeshData;
use crate::physics::Reverser;
use crate::route::Route;
use crate::scenery::srgb;
use crate::service::{Service, is_speeding};
use crate::sound::applied;
use crate::speed_boards::{DIGIT_HEIGHT, push_number};
use crate::track::Track;
use crate::train::{
    CAB_LENGTH, CAB_ROOF, CAB_WINDOWS, NOSE_BASE, NOSE_RAKE, Step, Train, Vehicle, WINDSCREEN_HALF,
    WINDSCREEN_PART, train_length,
};

/// The driver's eye.
pub const EYE: Vec3 = Vec3::new(0.0, 2.9, 2.1);

/// Inner and outer face of the side walls, from the middle (m).
const WALL: (f32, f32) = (1.38, 1.44);
const FLOOR: f32 = 1.2;
const CEILING: f32 = CAB_ROOF - 0.08;
const DESK_TOP: f32 = 2.05;
/// Edge of the desk on the driver's side.
const DESK_Z: f32 = 1.05;

/// Middle of the instrument panel, and how far it leans back from upright (radians).
const PANEL: Vec3 = Vec3::new(0.0, 2.235, 0.97);
const PANEL_LEAN: f32 = 32.0 * PI / 180.0;
const PANEL_HALF: Vec2 = Vec2::new(0.74, 0.205);
const PANEL_DEPTH: f32 = 0.03;

const SPEED_RADIUS: f32 = 0.17;
const SMALL_RADIUS: f32 = 0.12;
/// Middles of the small dials (traction, brake) to either side of the speedometer.
const SMALL_X: f32 = 0.34;
/// End of the scale of the speedometer (km/h), a little above the top speed.
const DIAL_KMH: f32 = 150.0;
/// Angle of the needles from upright at either end of a scale (radians).
const SWEEP: f32 = 125.0 * PI / 180.0;

const LAMP_X: f32 = 0.60;
const LAMP_STEP: f32 = 0.1;

/// Furthest that a lever leans from upright (radians).
const LEVER_LEAN: f32 = 35.0 * PI / 180.0;
const LEVER_LENGTH: f32 = 0.2;

const WHITE: [f32; 4] = [0.85, 0.85, 0.80, 1.0];
const RED: [f32; 4] = [1.0, 0.03, 0.02, 1.0];
const AMBER: [f32; 4] = [1.3, 0.55, 0.02, 1.0];
const GREEN: [f32; 4] = [0.05, 0.6, 0.12, 1.0];

/// The whole cab.
#[derive(Component)]
pub struct Interior;

/// The parts of the desk that move or light up.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Speed,
    Limit,
    Traction,
    Brake,
    ThrottleLever,
    BrakeLever,
    ReverserLever,
    Lamp(Lamp),
    /// Digit of the speed in figures, from the left, and the point before the last one.
    Digit(usize),
    Point,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lamp {
    Doors,
    Emergency,
    Speeding,
    Slipping,
}

const LAMPS: [Lamp; 4] = [Lamp::Doors, Lamp::Emergency, Lamp::Speeding, Lamp::Slipping];

/// Meshes of the digits 0 to 9 for the speed in figures.
#[derive(Resource)]
pub struct Figures([Handle<Mesh>; 10]);

/// What the desk shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub kmh: f32,
    pub limit: Option<f32>,
    /// Traction and brake that act on the train, 0..=1.
    pub traction: f32,
    pub brake: f32,
    /// Where the levers are.
    pub throttle_lever: f32,
    pub brake_lever: f32,
    pub reverser: Reverser,
    pub doors_open: bool,
    pub emergency: bool,
    pub speeding: bool,
    pub slipping: bool,
}

impl Reading {
    pub fn new(
        train: &Train,
        controls: &Controls,
        service: Option<&Service>,
        limit: Option<f32>,
    ) -> Self {
        let input = controls.drive_input();
        let (traction, brake) = applied(&service.map_or(input, |s| s.interlock(input)));
        Self {
            kmh: train.speed.abs() * 3.6,
            limit,
            traction,
            brake,
            throttle_lever: controls.throttle,
            brake_lever: controls.brake,
            reverser: controls.reverser(),
            doors_open: service.is_some_and(|s| s.doors > 0.0),
            emergency: controls.emergency,
            speeding: limit.is_some_and(|l| is_speeding(train.speed, l)),
            slipping: false,
        }
    }

    fn is_lit(&self, lamp: Lamp) -> bool {
        match lamp {
            Lamp::Doors => self.doors_open,
            Lamp::Emergency => self.emergency,
            Lamp::Speeding => self.speeding,
            Lamp::Slipping => self.slipping,
        }
    }

    /// Angle of a needle or lever around its own axis (radians).
    fn angle(&self, part: Part) -> f32 {
        match part {
            Part::Speed => needle(self.kmh / DIAL_KMH),
            Part::Limit => needle(self.limit.unwrap_or(0.0) / DIAL_KMH),
            Part::Traction => needle(self.traction),
            Part::Brake => needle(self.brake),
            // The throttle opens and the train goes forwards when pushed away; the brake is
            // pulled on.
            Part::ThrottleLever => lever(self.throttle_lever),
            Part::BrakeLever => lever(1.0 - self.brake_lever),
            Part::ReverserLever => lever((1.0 + self.reverser.direction()) / 2.0),
            Part::Lamp(_) | Part::Digit(_) | Part::Point => 0.0,
        }
    }

    fn is_shown(&self, part: Part) -> bool {
        match part {
            Part::Limit => self.limit.is_some(),
            Part::Lamp(lamp) => self.is_lit(lamp),
            Part::Digit(i) => figures(self.kmh).0[i].is_some(),
            Part::Point => figures(self.kmh).1,
            _ => true,
        }
    }
}

/// Angle of a needle for a share of the scale: clockwise is negative, around the axis that
/// points at the driver. It stops just past either end.
fn needle(share: f32) -> f32 {
    SWEEP * (1.0 - 2.0 * share.clamp(0.0, 1.03))
}

/// Lean of a lever: from towards the driver at 0 to away at 1.
fn lever(share: f32) -> f32 {
    LEVER_LEAN * (1.0 - 2.0 * share.clamp(0.0, 1.0))
}

/// The speed in up to three digits, and whether the last one is a tenth. Tenths are shown at
/// walking pace, where releasing the brake at the right moment matters.
fn figures(kmh: f32) -> ([Option<usize>; 3], bool) {
    let tenths = kmh < 9.95;
    let shown = (if tenths { kmh * 10.0 } else { kmh }).round().max(0.0) as usize;
    let digit = |unit: usize, always: bool| (always || shown >= unit).then_some(shown / unit % 10);
    (
        [digit(100, false), digit(10, tenths), digit(1, true)],
        tenths,
    )
}

/// Runs from the end of the leading vehicle up its sloping nose: a point `up` (0..=1) of the way.
fn nose(up: f32) -> Vec2 {
    Vec2::new(NOSE_RAKE * up, NOSE_BASE + (CAB_ROOF - NOSE_BASE) * up)
}

/// Where the nose has reached a height.
fn nose_z(y: f32) -> f32 {
    (y - NOSE_BASE) / (CAB_ROOF - NOSE_BASE) * NOSE_RAKE
}

/// Height of the windscreen along its slope (m).
pub fn glass_height() -> f32 {
    2.0 * WINDSCREEN_PART * nose(0.0).distance(nose(1.0))
}

/// A place on the windscreen, `x` to the right and `y` up from the middle of its lower edge.
/// Turned so that Y points up the glass and Z at the driver.
pub fn glass(x: f32, y: f32) -> Transform {
    let slope = nose(1.0) - nose(0.0);
    let at = nose(0.5 - WINDSCREEN_PART + y / slope.length());
    Transform::from_xyz(x, at.y, at.x).with_rotation(Quat::from_rotation_x(slope.x.atan2(slope.y)))
}

/// Walls, roof, floor, windscreen frame and desk.
pub fn room_data() -> MeshData {
    let mut m = MeshData::default();
    let v = Vec3::new;
    let (inner, outer) = WALL;
    let back = CAB_LENGTH;

    // Floor, roof and back wall with a door.
    m.push_aabb(v(-outer, FLOOR - 0.1, 0.02), v(outer, FLOOR, back));
    m.fill_color(srgb(0.16, 0.16, 0.17));
    m.push_aabb(
        v(-outer, CEILING, nose_z(CEILING) + 0.05),
        v(outer, CEILING + 0.05, back),
    );
    m.push_aabb(v(-outer, FLOOR, back - 0.05), v(outer, CEILING, back));
    m.fill_color(srgb(0.62, 0.63, 0.60));
    m.push_aabb(v(-0.4, FLOOR, back - 0.07), v(0.4, 3.3, back - 0.05));
    m.fill_color(srgb(0.45, 0.47, 0.47));

    // Side walls: what is left around the windows, as convex pieces of (z, y).
    let [front, rear] = CAB_WINDOWS;
    let (sill, top) = (front[0].y, front[2].y);
    let at = Vec2::new;
    let pieces: [Vec<Vec2>; 5] = [
        vec![
            at(0.02, FLOOR),
            at(0.02, NOSE_BASE),
            at(nose_z(sill), sill),
            at(back, sill),
            at(back, FLOOR),
        ],
        vec![
            at(nose_z(sill), sill),
            front[0],
            front[3],
            at(nose_z(top), top),
        ],
        vec![front[1], rear[0], rear[3], front[2]],
        vec![rear[1], at(back, sill), at(back, top), rear[2]],
        vec![
            at(nose_z(top), top),
            at(back, top),
            at(back, CEILING),
            at(nose_z(CEILING), CEILING),
        ],
    ];
    for side in [-1.0_f32, 1.0] {
        let (a, b) = (side * inner, side * outer);
        for piece in &pieces {
            m.push_prism(piece, Vec3::Z, Vec3::Y, Vec3::X, a.min(b), a.max(b));
        }
    }
    m.fill_color(srgb(0.62, 0.63, 0.60));

    // Frame of the windscreen, just under the nose.
    let slope = (nose(1.0) - nose(0.0)).normalize();
    let along = v(0.0, slope.y, slope.x);
    let inwards = v(0.0, -slope.x, slope.y);
    let length = nose(0.0).distance(nose(1.0));
    let (low, high) = (0.5 - WINDSCREEN_PART, 0.5 + WINDSCREEN_PART);
    let mut bar = |x0: f32, x1: f32, from: f32, to: f32| {
        let mid = nose((from + to) / 2.0);
        m.push_oriented_box(
            v((x0 + x1) / 2.0, mid.y, mid.x) + inwards * 0.03,
            [Vec3::X, along, inwards],
            v((x1 - x0) / 2.0, (to - from) / 2.0 * length, 0.03),
        );
    };
    bar(-outer, outer, 0.0, low);
    bar(-outer, outer, high, 0.97);
    bar(-outer, -WINDSCREEN_HALF, low, high);
    bar(WINDSCREEN_HALF, outer, low, high);
    m.fill_color(srgb(0.30, 0.31, 0.32));

    // Desk, with the instrument panel standing on it.
    m.push_aabb(
        v(-inner, FLOOR, 0.08),
        v(inner, DESK_TOP - 0.04, DESK_Z - 0.1),
    );
    m.push_aabb(v(-inner, DESK_TOP - 0.04, 0.08), v(inner, DESK_TOP, DESK_Z));
    m.fill_color(srgb(0.13, 0.14, 0.16));
    let turn = panel_rotation();
    m.push_oriented_box(
        PANEL - turn * Vec3::Z * (PANEL_DEPTH / 2.0),
        [turn * Vec3::X, turn * Vec3::Y, turn * Vec3::Z],
        v(PANEL_HALF.x, PANEL_HALF.y, PANEL_DEPTH / 2.0),
    );
    m.fill_color(srgb(0.20, 0.21, 0.23));
    // The slots of the levers.
    for (x, _) in LEVERS {
        m.push_aabb(
            v(x - 0.05, DESK_TOP, LEVER_Z - 0.16),
            v(x + 0.05, DESK_TOP + 0.015, LEVER_Z + 0.16),
        );
    }
    m.fill_color(srgb(0.05, 0.05, 0.06));
    m
}

const LEVER_Z: f32 = 0.86;
/// Levers from left to right: where they are, and which part of the desk they are.
const LEVERS: [(f32, Part); 3] = [
    (-1.16, Part::ReverserLever),
    (-0.92, Part::ThrottleLever),
    (0.92, Part::BrakeLever),
];

fn panel_rotation() -> Quat {
    Quat::from_rotation_x(-PANEL_LEAN)
}

/// Everything on the panel is this much deeper than its model. Far from the origin of the map,
/// places are rounded to about a millimetre, and layers closer than that show through.
const RELIEF: f32 = 2.0;

/// Lies on the panel at `x`, `y` from its middle, `out` in front of it, turned by `angle`.
fn on_panel(x: f32, y: f32, out: f32, angle: f32) -> Transform {
    let turn = panel_rotation();
    Transform::from_translation(PANEL + turn * Vec3::new(x, y, out * RELIEF))
        .with_rotation(turn * Quat::from_rotation_z(angle))
        .with_scale(Vec3::new(1.0, 1.0, RELIEF))
}

/// `number` in the plane of the panel around `centre`, facing +Z.
fn number_data(number: u32, centre: Vec2, height: f32, z: f32) -> MeshData {
    let mut m = MeshData::default();
    let view = View {
        origin: Vec3::ZERO,
        right: Vec3::X,
        towards: Vec3::Z,
    };
    push_number(&mut m, &view, number, Vec2::ZERO, 0.0);
    let scale = height / DIGIT_HEIGHT;
    for p in &mut m.positions {
        *p = [
            p[0] * scale + centre.x,
            p[1] * scale + centre.y,
            p[2] * scale + z,
        ];
    }
    m
}

/// A dial around the origin, facing +Z: face, rim, ticks and numbers. `marks` are the shares of
/// the scale with a number; a coloured arc covers `arc`.
fn dial_data(radius: f32, ticks: usize, marks: &[(f32, u32)], arc: Option<[f32; 4]>) -> MeshData {
    let mut m = MeshData::default();
    // The rim is a ring, as the face would not hide a whole disc behind it everywhere.
    const PARTS: usize = 48;
    let edge = |i: usize| {
        let (y, x) = (2.0 * PI * i as f32 / PARTS as f32).sin_cos();
        Vec3::new(x, y, 0.0)
    };
    for i in 0..PARTS {
        let (a, b) = (edge(i), edge(i + 1));
        let (inner, front) = (radius * 0.94, Vec3::Z * 0.005);
        m.push_quad(
            [
                a * inner + front,
                b * inner + front,
                b * radius + front,
                a * radius + front,
            ],
            Vec3::Z,
        );
        m.push_quad(
            [
                a * radius,
                b * radius,
                b * radius + front,
                a * radius + front,
            ],
            (a + b).normalize(),
        );
    }
    m.fill_color(srgb(0.45, 0.46, 0.48));
    m.push_cylinder(Vec3::Z * 0.0015, Vec3::Z, radius * 0.95, 0.003, 48);
    m.fill_color(srgb(0.03, 0.035, 0.045));
    let direction = |share: f32| Quat::from_rotation_z(needle(share)) * Vec3::Y;
    let z = Vec3::Z * 0.006;
    if let Some(colour) = arc {
        const PIECES: usize = 24;
        for i in 0..PIECES {
            let (a, b) = (i as f32 / PIECES as f32, (i + 1) as f32 / PIECES as f32);
            m.push_beam(
                direction(a) * radius * 0.9 + Vec3::Z * 0.0045,
                direction(b) * radius * 0.9 + Vec3::Z * 0.0045,
                0.001,
                0.0025,
            );
        }
        m.fill_color(colour);
    }
    for i in 0..=ticks {
        let share = i as f32 / ticks as f32;
        let numbered = marks.iter().any(|(at, _)| (at - share).abs() < 1e-3);
        let (from, width) = if numbered {
            (0.76, 0.03)
        } else {
            (0.83, 0.018)
        };
        let d = direction(share);
        let side = d.cross(Vec3::Z);
        m.push_oriented_box(
            d * radius * (from + 0.92) / 2.0 + z,
            [side, d, side.cross(d)],
            Vec3::new(radius * width / 2.0, radius * (0.92 - from) / 2.0, 0.001),
        );
    }
    for &(share, number) in marks {
        let centre = direction(share) * radius * 0.59;
        m.append_uncoloured(number_data(number, centre.xy(), radius * 0.15, 0.007));
    }
    m.fill_color(WHITE);
    m
}

/// A tick for every 10 km/h and a number for every 20.
fn speedometer_data() -> MeshData {
    let numbers = (0..DIAL_KMH as u32).step_by(20);
    let marks: Vec<(f32, u32)> = numbers.map(|n| (n as f32 / DIAL_KMH, n)).collect();
    dial_data(SPEED_RADIUS, (DIAL_KMH / 10.0) as usize, &marks, None)
}

/// All dials and the dark fields of the lamps, on the panel in cab axes.
pub fn dials_data() -> MeshData {
    let mut m = MeshData::default();
    let mut add = |x: f32, y: f32, data: MeshData| {
        let place = on_panel(x, y, 0.0, 0.0);
        let mut data = data;
        for p in &mut data.positions {
            *p = place.transform_point(Vec3::from_array(*p)).to_array();
        }
        for n in &mut data.normals {
            *n = (place.rotation * Vec3::from_array(*n)).to_array();
        }
        m.append(data);
    };
    add(0.0, 0.0, speedometer_data());
    let percent = [(0.0, 0), (0.5, 50), (1.0, 100)];
    for (x, colour) in [(-SMALL_X, GREEN), (SMALL_X, RED)] {
        add(x, 0.0, dial_data(SMALL_RADIUS, 10, &percent, Some(colour)));
    }
    for (i, lamp) in LAMPS.into_iter().enumerate() {
        add(LAMP_X, lamp_y(i), lamp_field(lamp));
    }
    m
}

fn lamp_y(i: usize) -> f32 {
    LAMP_STEP * ((LAMPS.len() - 1) as f32 / 2.0 - i as f32)
}

/// The dark field of a lamp, on which its sign can be made out while it is not lit.
fn lamp_field(lamp: Lamp) -> MeshData {
    let mut field = MeshData::default();
    let half = LAMP_STEP * 0.44;
    field.push_aabb(Vec3::new(-half, -half, 0.0), Vec3::new(half, half, 0.004));
    field.fill_color(srgb(0.06, 0.065, 0.075));
    let mut sign = lamp_data(lamp);
    for p in &mut sign.positions {
        p[2] -= 0.002;
    }
    sign.colors.clear();
    sign.fill_color(srgb(0.17, 0.18, 0.20));
    field.append(sign);
    field
}

/// The sign of a lamp around the origin, facing +Z: two door leaves with a gap, an exclamation
/// mark, a speed board pointing down, and a wheel over skid marks.
fn lamp_data(lamp: Lamp) -> MeshData {
    let mut m = MeshData::default();
    let (z0, z1) = (0.004, 0.008);
    let mut plate = |x0: f32, y0: f32, x1: f32, y1: f32| {
        m.push_aabb(Vec3::new(x0, y0, z0), Vec3::new(x1, y1, z1));
    };
    let colour = match lamp {
        Lamp::Doors => {
            plate(-0.04, -0.035, -0.012, 0.035);
            plate(0.012, -0.035, 0.04, 0.035);
            AMBER
        }
        Lamp::Emergency => {
            plate(-0.009, -0.012, 0.009, 0.04);
            plate(-0.009, -0.038, 0.009, -0.022);
            RED
        }
        Lamp::Speeding => {
            let corners = [
                Vec2::new(-0.043, 0.032),
                Vec2::new(0.043, 0.032),
                Vec2::new(0.0, -0.04),
            ];
            m.push_prism(&corners, Vec3::X, Vec3::Y, Vec3::Z, z0, z1);
            AMBER
        }
        Lamp::Slipping => {
            let middle = Vec3::new(0.0, 0.014, (z0 + z1) / 2.0);
            m.push_cylinder(middle, Vec3::Z, 0.025, z1 - z0, 24);
            for x in [-0.026, 0.0, 0.026] {
                let mark = [
                    Vec2::new(x - 0.014, -0.038),
                    Vec2::new(x - 0.004, -0.038),
                    Vec2::new(x + 0.014, -0.018),
                    Vec2::new(x + 0.004, -0.018),
                ];
                m.push_prism(&mark, Vec3::X, Vec3::Y, Vec3::Z, z0, z1);
            }
            AMBER
        }
    };
    m.fill_color(colour);
    m
}

/// A needle pointing up from the origin, with its hub.
fn needle_data(radius: f32, colour: [f32; 4]) -> MeshData {
    let mut m = MeshData::default();
    let (tail, tip, half) = (-0.12 * radius, 0.84 * radius, 0.022 * radius);
    let shape = [
        Vec2::new(-half, tail),
        Vec2::new(half, tail),
        Vec2::new(half * 0.5, tip),
        Vec2::new(-half * 0.5, tip),
    ];
    m.push_prism(&shape, Vec3::X, Vec3::Y, Vec3::Z, 0.0, 0.002);
    m.fill_color(colour);
    m.push_cylinder(Vec3::Z * 0.002, Vec3::Z, radius * 0.075, 0.004, 20);
    m.fill_color(srgb(0.35, 0.36, 0.38));
    m
}

/// Red mark on the rim of the speedometer, pointing inwards at the limit.
fn limit_data() -> MeshData {
    let mut m = MeshData::default();
    let r = SPEED_RADIUS;
    let shape = [
        Vec2::new(-0.055 * r, 1.0 * r),
        Vec2::new(0.055 * r, 1.0 * r),
        Vec2::new(0.0, 0.84 * r),
    ];
    m.push_prism(&shape, Vec3::X, Vec3::Y, Vec3::Z, 0.0, 0.002);
    m.fill_color(RED);
    m
}

/// A lever standing on the origin, which is its pivot.
fn lever_data(part: Part) -> MeshData {
    let mut m = MeshData::default();
    m.push_cylinder(
        Vec3::Y * LEVER_LENGTH / 2.0,
        Vec3::Y,
        0.012,
        LEVER_LENGTH,
        12,
    );
    m.fill_color(srgb(0.55, 0.56, 0.58));
    let (colour, half) = match part {
        Part::BrakeLever => (srgb(0.60, 0.06, 0.05), 0.055),
        Part::ReverserLever => (srgb(0.08, 0.08, 0.09), 0.02),
        _ => (srgb(0.08, 0.08, 0.09), 0.055),
    };
    m.push_cylinder(Vec3::Y * LEVER_LENGTH, Vec3::X, 0.024, 2.0 * half, 16);
    m.fill_color(colour);
    m
}

const FIGURE_HEIGHT: f32 = 0.036;
const FIGURE_STEP: f32 = 0.027;
/// Middle of the speed in figures, below the middle of the speedometer.
const FIGURE_Y: f32 = -0.115;

/// Where a part belongs, turned the way its needle or lever stands.
fn part_transform(part: Part, reading: &Reading) -> Transform {
    let angle = reading.angle(part);
    // Two digits are centred without the one for the hundreds.
    let shift = if figures(reading.kmh).0[0].is_none() {
        0.5
    } else {
        0.0
    };
    if let Some((x, _)) = LEVERS.iter().find(|(_, p)| *p == part) {
        return Transform::from_xyz(*x, DESK_TOP, LEVER_Z)
            .with_rotation(Quat::from_rotation_x(angle));
    }
    match part {
        Part::Speed => on_panel(0.0, 0.0, 0.010, angle),
        Part::Limit => on_panel(0.0, 0.0, 0.007, angle),
        Part::Traction => on_panel(-SMALL_X, 0.0, 0.010, angle),
        Part::Brake => on_panel(SMALL_X, 0.0, 0.010, angle),
        Part::Lamp(lamp) => {
            let i = LAMPS.iter().position(|l| *l == lamp).unwrap_or(0);
            on_panel(LAMP_X, lamp_y(i), 0.0, 0.0)
        }
        Part::Digit(i) => on_panel((i as f32 - 1.0 - shift) * FIGURE_STEP, FIGURE_Y, 0.007, 0.0),
        Part::Point => on_panel(
            (0.5 - shift) * FIGURE_STEP,
            FIGURE_Y - FIGURE_HEIGHT / 2.0,
            0.007,
            0.0,
        ),
        Part::ThrottleLever | Part::BrakeLever | Part::ReverserLever => Transform::IDENTITY,
    }
}

pub fn spawn_cab(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    // Both are coloured per vertex. The dials are lit from within, to be read in any light.
    let painted = materials.add(StandardMaterial {
        perceptual_roughness: 0.8,
        ..default()
    });
    let glowing = materials.add(StandardMaterial {
        unlit: true,
        fog_enabled: false,
        ..default()
    });
    let white = |mut m: MeshData| {
        m.fill_color(WHITE);
        m
    };
    let digits: [Handle<Mesh>; 10] = std::array::from_fn(|d| {
        let data = white(number_data(d as u32, Vec2::ZERO, FIGURE_HEIGHT, 0.0));
        meshes.add(data.into_mesh())
    });
    let mut point = MeshData::default();
    point.push_aabb(
        Vec3::new(-0.0025, 0.0, -0.001),
        Vec3::new(0.0025, 0.005, 0.0),
    );

    let mut parts = vec![
        (Part::Speed, needle_data(SPEED_RADIUS, WHITE)),
        (Part::Limit, limit_data()),
        (Part::Traction, needle_data(SMALL_RADIUS, WHITE)),
        (Part::Brake, needle_data(SMALL_RADIUS, WHITE)),
        (Part::Point, white(point)),
    ];
    parts.extend(LEVERS.map(|(_, part)| (part, lever_data(part))));
    parts.extend(LAMPS.map(|lamp| (Part::Lamp(lamp), lamp_data(lamp))));
    commands
        .spawn((Interior, Transform::default(), Visibility::Hidden))
        .with_children(|cab| {
            cab.spawn((
                Mesh3d(meshes.add(room_data().into_mesh())),
                MeshMaterial3d(painted.clone()),
            ));
            cab.spawn((
                Mesh3d(meshes.add(dials_data().into_mesh())),
                MeshMaterial3d(glowing.clone()),
            ));
            for (part, data) in parts {
                let lever = LEVERS.iter().any(|(_, p)| *p == part);
                cab.spawn((
                    part,
                    Mesh3d(meshes.add(data.into_mesh())),
                    MeshMaterial3d(if lever { &painted } else { &glowing }.clone()),
                    Transform::default(),
                    Visibility::Inherited,
                ));
            }
            for i in 0..3 {
                cab.spawn((
                    Part::Digit(i),
                    Mesh3d(digits[0].clone()),
                    MeshMaterial3d(glowing.clone()),
                    Transform::default(),
                    Visibility::Inherited,
                ));
            }
        });
    commands.insert_resource(Figures(digits));
}

/// Whether the cab in direction `dir` is in this vehicle.
fn has_cab(vehicle: &Vehicle, dir: f32) -> bool {
    let half = vehicle.length / 2.0;
    if dir >= 0.0 {
        vehicle.centre_offset <= half + 0.1
    } else {
        vehicle.centre_offset + half >= train_length() - 0.1
    }
}

/// Shows the cab at the leading end of the train in the cab view, in place of the vehicle that
/// it is in.
pub fn place_cab(
    rig: Res<CameraRig>,
    track: Res<Track>,
    train: Res<Train>,
    mut cab: Single<(&mut Transform, &mut Visibility), With<Interior>>,
    mut vehicles: Query<(&Vehicle, &mut Visibility), Without<Interior>>,
) {
    let inside = rig.view == CameraView::Cab;
    let shown = |show: bool| {
        if show {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        }
    };
    let (transform, visibility) = &mut *cab;
    visibility.set_if_neq(shown(inside));
    for (vehicle, mut visibility) in &mut vehicles {
        visibility.set_if_neq(shown(!(inside && has_cab(vehicle, rig.dir()))));
    }
    if inside {
        let a = anchor(&track, &train, rig.dir());
        **transform = Transform::from_translation(a.pos + a.rot * Vec3::NEG_Z * a.half_length)
            .with_rotation(a.rot);
    }
}

/// Moves the needles and levers and switches the lamps.
#[allow(clippy::too_many_arguments)]
pub fn move_parts(
    rig: Res<CameraRig>,
    train: Res<Train>,
    controls: Res<Controls>,
    service: Option<Res<Service>>,
    route: Option<Res<Route>>,
    step: Res<Step>,
    digits: Res<Figures>,
    mut parts: Query<(&Part, &mut Transform, &mut Visibility, &mut Mesh3d)>,
) {
    if rig.view != CameraView::Cab {
        return;
    }
    let limit = route.and_then(|r| r.limit_at(&train));
    let reading = Reading {
        slipping: step.slips,
        ..Reading::new(&train, &controls, service.as_deref(), limit)
    };
    for (part, mut transform, mut visibility, mut mesh) in &mut parts {
        transform.set_if_neq(part_transform(*part, &reading));
        visibility.set_if_neq(if reading.is_shown(*part) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        if let Part::Digit(i) = *part
            && let Some(d) = figures(reading.kmh).0[i]
        {
            mesh.set_if_neq(Mesh3d(digits.0[d].clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh_data::test_util::assert_valid;
    use crate::physics::V_MAX;

    fn at_rest() -> Reading {
        let train = Train {
            head_s: 500.0,
            speed: 0.0,
        };
        Reading::new(&train, &Controls::default(), None, Some(100.0))
    }

    #[test]
    fn meshes_are_valid() {
        assert_valid(&room_data(), "room");
        assert_valid(&dials_data(), "dials");
        assert_valid(&needle_data(SPEED_RADIUS, WHITE), "needle");
        assert_valid(&limit_data(), "limit");
        for (_, part) in LEVERS {
            assert_valid(&lever_data(part), "lever");
        }
        for lamp in LAMPS {
            assert_valid(&lamp_data(lamp), "lamp");
        }
    }

    #[test]
    fn the_room_fits_inside_both_vehicles() {
        let (lo, hi) = room_data().bounds();
        assert!(lo.x > -1.45 && hi.x < 1.45 && hi.y < CAB_ROOF && lo.y > 1.0);
        assert!(hi.z <= CAB_LENGTH);
        for p in &room_data().positions {
            assert!(p[1] <= NOSE_BASE || p[2] > nose_z(p[1]) - 0.01, "{p:?}");
        }
    }

    #[test]
    fn the_view_ahead_is_clear() {
        let room = room_data();
        // From the track 10 m in front of the nose to the wire, and to both sides of it.
        for x in [-6.0, -3.0, 0.0, 3.0, 6.0] {
            for y in [0.0, 1.0, 2.5, 5.5] {
                let at = Vec3::new(x, y, -10.0);
                assert!(!room.crosses(EYE, at), "{at}");
            }
        }
        // Out of the side windows.
        for side in [-1.0, 1.0] {
            for z in [1.3, 2.6] {
                let window = Vec3::new(1.41 * side, 2.85, z);
                assert!(!room.crosses(EYE, EYE + (window - EYE) * 3.0), "{window}");
            }
            assert!(room.crosses(EYE, Vec3::new(5.0 * side, 0.0, 2.1)));
        }
        assert!(room.crosses(EYE, EYE + Vec3::Z * 5.0) && room.crosses(EYE, EYE + Vec3::Y * 2.0));
    }

    #[test]
    fn layers_on_the_panel_are_far_enough_apart() {
        // Front faces over a point, from the panel outwards: how far out, and their colour.
        let layers = |m: &MeshData, x: f32, y: f32| {
            let mut out: Vec<(f32, [f32; 4])> = Vec::new();
            for t in m.indices.as_chunks::<3>().0 {
                let [a, b, c] = t.map(|i| Vec3::from_array(m.positions[i as usize]));
                let side = |p: Vec3, q: Vec3| (q - p).xy().perp_dot(Vec2::new(x, y) - p.xy());
                let (u, v, w) = (side(b, c), side(c, a), side(a, b));
                if u > 0.0 && v > 0.0 && w > 0.0 {
                    let z = (a.z * u + b.z * v + c.z * w) / (u + v + w);
                    out.push((z * RELIEF, m.colors[t[0] as usize]));
                }
            }
            out.sort_by(|a, b| a.0.total_cmp(&b.0));
            out
        };
        let raised = |mut m: MeshData, out: f32| {
            m.positions.iter_mut().for_each(|p| p[2] += out);
            m
        };
        let percent = [(0.0, 0), (0.5, 50), (1.0, 100)];
        let mut speed = speedometer_data();
        speed.append(raised(limit_data(), 0.007));
        speed.append(raised(needle_data(SPEED_RADIUS, WHITE), 0.010));
        let mut small = dial_data(SMALL_RADIUS, 10, &percent, Some(GREEN));
        small.append(raised(needle_data(SMALL_RADIUS, WHITE), 0.010));
        let mut dials = vec![speed, small];
        for lamp in LAMPS {
            let mut m = lamp_field(lamp);
            m.append(lamp_data(lamp));
            dials.push(m);
        }
        for (i, m) in dials.iter().enumerate() {
            let mut deepest = 0;
            for k in 0..200 * 200 {
                let at = |k: usize| (k as f32 + 0.37) / 100.0 - 1.0;
                let (x, y) = (at(k % 200) * SPEED_RADIUS, at(k / 200) * SPEED_RADIUS);
                let over = layers(m, x, y);
                deepest = deepest.max(over.len());
                for pair in over.windows(2) {
                    let gap = pair[1].0 - pair[0].0;
                    let same = pair[0].1 == pair[1].1;
                    assert!(same || gap > 0.0035, "{i}: {gap} at {x}, {y}");
                }
            }
            assert!(deepest >= 3, "{i}: nothing lies on top of anything");
        }
    }

    #[test]
    fn the_dials_are_in_sight_and_do_not_touch() {
        const {
            assert!(SPEED_RADIUS + SMALL_RADIUS < SMALL_X);
            assert!(SMALL_X + SMALL_RADIUS < LAMP_X - LAMP_STEP / 2.0);
            assert!(2.0 * LAMP_STEP < PANEL_HALF.y);
            assert!(LAMP_X + LAMP_STEP / 2.0 < PANEL_HALF.x && SPEED_RADIUS < PANEL_HALF.y);
        }
        let room = room_data();
        for x in [-SMALL_X - SMALL_RADIUS, 0.0, SMALL_X + SMALL_RADIUS] {
            for y in [-SPEED_RADIUS, SPEED_RADIUS] {
                assert!(!room.crosses(EYE, on_panel(x, y, 0.02, 0.0).translation));
            }
        }
    }

    #[test]
    fn needles_follow_the_speed_and_stay_on_the_dial() {
        // Where the tip points, seen by the driver: x to the right, y up.
        let tip = |kmh: f32| Quat::from_rotation_z(needle(kmh / DIAL_KMH)) * Vec3::Y;
        assert!(tip(0.0).x < -0.5 && tip(0.0).y < 0.0);
        assert!(tip(75.0).distance(Vec3::Y) < 1e-4);
        assert!(tip(140.0).x > 0.5 && tip(140.0).y < 0.0 && V_MAX * 3.6 < DIAL_KMH);
        assert!(needle(5.0) > -PI && needle(5.0) == needle(1.03) && needle(-1.0) == SWEEP);
        let mut reading = at_rest();
        for (speed, kmh) in [(25.0, 90.0), (-10.0, 36.0), (125.0 / 3.6, 125.0)] {
            let train = Train {
                head_s: 500.0,
                speed,
            };
            reading = Reading::new(&train, &Controls::default(), None, Some(kmh));
            assert!((reading.kmh - kmh).abs() < 1e-3);
            // At the limit the needle is at the mark.
            assert!((reading.angle(Part::Speed) - reading.angle(Part::Limit)).abs() < 1e-4);
        }
        reading.limit = None;
        assert!(!reading.is_shown(Part::Limit) && reading.is_shown(Part::Speed));
    }

    #[test]
    fn figures_match_the_speed() {
        assert_eq!(figures(0.0), ([None, Some(0), Some(0)], true));
        assert_eq!(figures(4.13), ([None, Some(4), Some(1)], true));
        assert_eq!(figures(9.94), ([None, Some(9), Some(9)], true));
        assert_eq!(figures(9.96), ([None, Some(1), Some(0)], false));
        assert_eq!(figures(83.4), ([None, Some(8), Some(3)], false));
        assert_eq!(figures(120.0), ([Some(1), Some(2), Some(0)], false));
        assert_eq!(figures(139.6), ([Some(1), Some(4), Some(0)], false));
        assert_eq!(figures(100.4), ([Some(1), Some(0), Some(0)], false));
    }

    #[test]
    fn levers_and_dials_follow_the_controls() {
        let train = Train {
            head_s: 500.0,
            speed: 10.0,
        };
        let mut controls = Controls {
            throttle: 1.0,
            ..default()
        };
        let read = |c: &Controls| Reading::new(&train, c, None, Some(100.0));
        // Pushed away from the driver, who sits towards +Z.
        let top = |r: &Reading, p: Part| part_transform(p, r).transform_point(Vec3::Y);
        let r = read(&controls);
        assert!(top(&r, Part::ThrottleLever).z < LEVER_Z - 0.3);
        assert!(top(&r, Part::BrakeLever).z < LEVER_Z - 0.3);
        assert!(top(&r, Part::ReverserLever).z < LEVER_Z - 0.3);
        assert_eq!((r.traction, r.brake), (1.0, 0.0));
        // Braking cuts the traction, while its lever stays where it is.
        controls.brake = 1.0;
        let r = read(&controls);
        assert!(top(&r, Part::BrakeLever).z > LEVER_Z + 0.3);
        assert_eq!((r.traction, r.brake, r.throttle_lever), (0.0, 1.0, 1.0));
        controls.reverser_index = 1;
        assert!((top(&read(&controls), Part::ReverserLever).z - LEVER_Z).abs() < 1e-4);
    }

    #[test]
    fn lamps_light_for_their_own_reason_only() {
        let lit = |r: &Reading| LAMPS.map(|l| r.is_shown(Part::Lamp(l)));
        assert_eq!(lit(&at_rest()), [false; 4]);
        let slipping = Reading {
            slipping: true,
            ..at_rest()
        };
        assert_eq!(lit(&slipping), [false, false, false, true]);
        let fast = Train {
            head_s: 500.0,
            speed: 110.0 / 3.6,
        };
        let mut controls = Controls::default();
        let r = Reading::new(&fast, &controls, None, Some(100.0));
        assert_eq!(lit(&r), [false, false, true, false]);
        controls.trip_emergency();
        let r = Reading::new(&fast, &controls, None, Some(120.0));
        assert_eq!(lit(&r), [false, true, false, false]);
        let dir = std::path::Path::new(crate::route::ASSET_DIR);
        let (_, route) = crate::route::load_route(dir).unwrap();
        let service = Service::new(
            &route,
            crate::service::Section::North,
            crate::service::Leg::Outbound,
        )
        .unwrap();
        let stand = Train {
            head_s: 500.0,
            speed: 0.0,
        };
        let r = Reading::new(&stand, &Controls::default(), Some(&service), None);
        assert_eq!(lit(&r), [true, false, false, false]);
    }

    #[test]
    fn only_the_vehicle_around_the_cab_is_hidden() {
        let hidden = |dir: f32| {
            crate::train::consist_vehicles()
                .iter()
                .map(|v| has_cab(v, dir))
                .collect::<Vec<_>>()
        };
        assert_eq!(hidden(1.0), [true, false, false, false, false]);
        assert_eq!(hidden(-1.0), [false, false, false, false, true]);
    }
}
