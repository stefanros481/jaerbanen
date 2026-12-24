//! The passengers: they wait on the platforms, get off and on while the doors are open and
//! walk away afterwards. See `docs/plan-passengers.md`.
//!
//! On a platform, places are (distance along, distance from) the track in metres. The people
//! move by [`Crowd::step`], which knows nothing of Bevy's systems and runs in small steps of
//! its own, so whole stops are unit tested.

use std::collections::HashMap;

use bevy::prelude::*;

use crate::lineside::{SECOND_TRACK_CLEARANCE, Surroundings};
use crate::mesh_data::{MeshData, hash01};
use crate::route::{Building, Platform, Road};
use crate::scenery::{
    LAMP_GAP, PLATFORM_HEIGHT, beside, inside, platform_lamps, platform_posts, srgb,
};
use crate::service::{Phase, Service};
use crate::terrain::Terrain;
use crate::track::Track;
use crate::track_mesh::RAIL_TOP;
use crate::train::{DoorPlace, Step, Train, door_places};

/// How many wait for a train, get off at Paradis, and get off at the end of a leg.
const WAITING: usize = 16;
const OFF_BETWEEN: usize = 8;
const OFF_AT_END: usize = 24;

/// The first leg of the game always has the same people.
pub const FIRST_SEED: u32 = 1;

/// Longest step of the movement (s).
const MAX_STEP: f32 = 1.0 / 60.0;

// Distances from the platform edge (m).
/// Queues beside the doors: between the edge and the stop marks.
const QUEUE_OUT: f32 = 0.6;
/// People keep this far from the edge, except in a doorway.
const EDGE: f32 = 0.35;
/// Those waiting stand between these.
const HOME_OUT: (f32, f32) = (2.05, 3.0);
/// Those leaving walk between these, behind the ones waiting.
const LANE_OUT: (f32, f32) = (3.8, 4.4);
/// Middle of the ramp, from the back edge of the platform.
const RAMP_OUT: f32 = 0.8;

/// Distances from the track (m): inside the carriage and out of sight, and the threshold.
const INSIDE: f32 = 0.9;
const THRESHOLD: f32 = 1.55;
/// Floor of the carriages above the rail head (m).
const DOOR_FLOOR: f32 = 1.1;
/// The next one steps in once the one before is this far in (m from the track).
const DOOR_FREE: f32 = 1.75;

/// Someone getting off is out of the way of the doors from here (m from the track).
const OFF_THE_TRAIN: f32 = 2.6;

/// First place in the queue from the middle of the door, and the ones after it (m).
const QUEUE_START: f32 = 0.95;
const QUEUE_GAP: f32 = 0.65;
/// A person in line ahead counts as this many metres of walking when choosing a door.
const QUEUE_COST: f32 = 1.5;

/// Walking and stepping through a door, and the fastest run for a door far away (m/s).
const WALK: f32 = 1.4;
const STEP_SPEED: f32 = 1.2;
const RUN: f32 = 3.2;
/// Nobody passes the middle of a post or somebody standing closer than this (m).
const KEEP_OFF: f32 = 0.38;
const LOOK_AHEAD: f32 = 1.3;
/// Turning rate (1/s).
const TURN: f32 = 8.0;

/// The house over stairs down from a platform (m).
const STAIRS_LENGTH: f32 = 4.0;
const STAIRS_HALF_WIDTH: f32 = 1.3;
/// Length and half width of a ramp, and of the landing at its top (m).
const RAMP_LENGTH: f32 = 10.0;
const RAMP_HALF_WIDTH: f32 = 0.8;
const LANDING_HALF: f32 = 0.8;
/// Half the width, height and thickness of a door into a building (m).
const DOOR_HALF: Vec3 = Vec3::new(1.0, 1.15, 0.12);
/// Longest walk from the foot of a ramp (m).
const PATH_LENGTH: f32 = 150.0;
/// Out of sight at this distance, or in a direction this far from the middle of the view.
const UNSEEN_DISTANCE: f32 = 200.0;
const UNSEEN_COS: f32 = 0.35;

/// The way from a platform to a path nearby, or into a building at its end.
#[derive(Clone, Debug)]
pub struct Exit {
    /// Where the landing meets the platform (m along the track).
    pub s: f32,
    /// Direction down the ramp along the track (+1 / -1).
    pub dir: f32,
    /// Distance of its middle from the track (m).
    pub out: f32,
    /// Through a door instead of down a ramp.
    pub indoors: bool,
    /// They go down stairs from a small house on the platform, which stands above the streets.
    pub stairs: bool,
    /// Feet of someone leaving: the landing, the foot of the ramp and on along the path.
    pub way: Vec<Vec3>,
}

/// A platform where the train stops.
#[derive(Clone, Debug)]
pub struct Area {
    pub platform: Platform,
    /// Posts, poles and marks that people walk around.
    posts: Vec<Vec2>,
    pub exit: Exit,
    /// Lamps, as (distance along, distance from) the track. They are among the posts too.
    pub lamps: Vec<Vec2>,
}

impl Area {
    /// `things` stand beside the track, `poles` belong to the overhead line, and `sights` are
    /// the views of the signals to be kept free.
    pub fn new(
        around: &Surroundings,
        p: &Platform,
        things: &[Vec3],
        poles: &[Vec3],
        sights: &[(Vec3, Vec3)],
    ) -> Self {
        let track = around.track;
        let on_platform = |at: &Vec3| {
            let (s, right) = track.nearest(*at);
            let place = Vec2::new(s, right * p.side);
            ((p.s0..=p.s1).contains(&s) && (0.0..p.outer).contains(&place.y)).then_some(place)
        };
        let mut posts = platform_posts(p, track);
        posts.extend(things.iter().chain(poles).filter_map(on_platform));
        let exit = place_exit(around, p, poles);
        // Not in the way out either: the landing, and the ramp or path down from it.
        let mut keep_off: Vec<_> = (things.iter().chain(poles))
            .map(|&t| (t, LAMP_GAP))
            .collect();
        keep_off.push((exit.way[0], 1.8));
        for w in exit.way.windows(2).take(3) {
            keep_off.extend(between(w[0], w[1], 1.0).map(|q| (q, 1.0)));
        }
        let lamps = platform_lamps(around, track, p, &keep_off, sights);
        posts.extend(&lamps);
        Self {
            exit,
            lamps,
            platform: p.clone(),
            posts,
        }
    }

    /// Points along the ways where people walk, for a camera to keep away from.
    pub fn walked(&self, track: &Track) -> Vec<Vec3> {
        let p = &self.platform;
        let lane = |s: f32, out: f32| beside(track, p.side, s, p.inner + out, 0.0);
        let mut points = self.exit.way.clone();
        let n = (p.s1 - p.s0.max(0.0)) as usize;
        for i in 0..=n {
            let s = p.s0.max(0.0) + i as f32;
            points.extend([HOME_OUT.0, HOME_OUT.1, LANE_OUT.0, LANE_OUT.1].map(|o| lane(s, o)));
        }
        points
    }
}

/// Points at most `step` apart from `a` to `b`.
fn between(a: Vec3, b: Vec3, step: f32) -> impl Iterator<Item = Vec3> {
    let n = (a.distance(b) / step).ceil().max(1.0) as usize;
    (0..=n).map(move |i| a.lerp(b, i as f32 / n as f32))
}

/// The walk along a road from its point nearest to `from`, the longer way, on the ground and
/// ending before it gets near a track. The map cuts roads into pieces, so it goes on along
/// others that begin where one ends.
fn along_road(around: &Surroundings, road: &Road, from: Vec3) -> Vec<Vec3> {
    let mut way = along_piece(around, road, from.xz(), PATH_LENGTH);
    let mut walked = vec![road];
    loop {
        let length: f32 = way.windows(2).map(|w| w[0].distance(w[1])).sum();
        let end = way[way.len() - 1].xz();
        let left = PATH_LENGTH - length;
        let next = around
            .near
            .roads(end, 1.0)
            .filter(|r| {
                r.points
                    .iter()
                    .any(|p| Vec2::from_array(*p).distance(end) < 1.0)
            })
            .filter(|r| !walked.iter().any(|w| std::ptr::eq(*w, *r)))
            .map(|r| (r, along_piece(around, r, end, left)))
            .max_by_key(|(_, piece)| piece.len())
            .filter(|(_, piece)| piece.len() > 1);
        let Some((road, piece)) = next.filter(|_| left > 1.0) else {
            return way;
        };
        walked.push(road);
        way.extend(&piece[1..]);
    }
}

/// Where people's feet are at `p`.
fn on_ground(around: &Surroundings, p: Vec2) -> Vec3 {
    Vec3::new(p.x, around.terrain.height_at(p.x, p.y) + 0.12, p.y)
}

/// The place on a road that is nearest to `from`, and the number of the piece it is on.
fn nearest_on(road: &Road, from: Vec2) -> (usize, Vec2) {
    let mut best = (f32::INFINITY, 0, from);
    for (i, w) in road.points.windows(2).enumerate() {
        let (a, b) = (Vec2::from_array(w[0]), Vec2::from_array(w[1]));
        let ab = b - a;
        let u = ((from - a).dot(ab) / ab.length_squared().max(1e-6)).clamp(0.0, 1.0);
        let p = a + ab * u;
        if p.distance(from) < best.0 {
            best = (p.distance(from), i, p);
        }
    }
    (best.1, best.2)
}

/// The part of [`along_road`] on one road, at most `longest` metres.
fn along_piece(around: &Surroundings, road: &Road, from: Vec2, longest: f32) -> Vec<Vec3> {
    let points: Vec<Vec2> = road.points.iter().map(|p| Vec2::from_array(*p)).collect();
    let (i, start) = nearest_on(road, from);
    let ground = |p: Vec2| on_ground(around, p);
    let walk = |rest: &mut dyn Iterator<Item = Vec2>| {
        let (mut out, mut length) = (vec![ground(start)], 0.0);
        let mut at = start;
        for next in rest {
            for p in between(ground(at), ground(next), 2.0).skip(1) {
                let p = ground(p.xz());
                length += p.distance(out[out.len() - 1]);
                if length > longest || !off_tracks(around, p, 3.0) {
                    return (length, out);
                }
                out.push(p);
            }
            at = next;
        }
        (length, out)
    };
    let onwards = walk(&mut points[i + 1..].iter().copied());
    let back = walk(&mut points[..=i].iter().rev().copied());
    if onwards.0 >= back.0 {
        onwards.1
    } else {
        back.1
    }
}

fn off_tracks(around: &Surroundings, p: Vec3, gap: f32) -> bool {
    std::iter::once(around.track)
        .chain(around.second)
        .all(|t| t.position(t.nearest(p).0).xz().distance(p.xz()) > gap)
}

/// Whether a ramp at `p` would run into a platform of the second track.
fn on_other_platform(around: &Surroundings, p: Vec3) -> bool {
    around.second.is_some_and(|second| {
        let (s, right) = second.nearest(p);
        around.other_platforms.iter().any(|pl| {
            (pl.s0 - 0.5..pl.s1 + 0.5).contains(&s)
                && (0.0..pl.outer + RAMP_HALF_WIDTH).contains(&(right * pl.side))
        })
    })
}

/// The door to a building that stands against an end of the platform.
fn station_door(around: &Surroundings, p: &Platform) -> Option<Exit> {
    let track = around.track;
    let out = p.inner + (LANE_OUT.0 + LANE_OUT.1) / 2.0;
    let at = |s: f32| beside(track, p.side, s, out, RAIL_TOP + PLATFORM_HEIGHT);
    let built = |s: f32| {
        let q = at(s);
        let holds = |b: &Building| {
            b.base + b.height > q.y + 2.0 * DOOR_HALF.y && inside(&b.rings[0], q.x, q.z)
        };
        around.near.buildings(q.xz(), 0.0).any(holds)
    };
    for (end, dir) in [(p.s1, 1.0), (p.s0, -1.0)] {
        // Up to the wall in small steps, from on the platform to just beyond its end.
        let near = (0..60).map(|i| end + dir * (i as f32 * 0.05 - 2.0));
        let on_line = |s: &f32| (0.0..track.length()).contains(s);
        if let Some(wall) = near.filter(on_line).find(|&s| built(s)) {
            let s = wall - dir * 0.4;
            let way = vec![at(s), at(wall + dir * 0.6)];
            return Some(Exit {
                s,
                dir,
                out,
                indoors: true,
                stairs: false,
                way,
            });
        }
    }
    None
}

/// Finds room for a ramp at the platform with the shortest way on to a path. Without any,
/// the way ends at the end of the platform.
fn place_exit(around: &Surroundings, p: &Platform, poles: &[Vec3]) -> Exit {
    if let Some(door) = station_door(around, p) {
        return door;
    }
    let track = around.track;
    let (s0, s1) = (p.s0.max(0.0), p.s1.min(track.length()));
    let top = RAIL_TOP + PLATFORM_HEIGHT;
    let mut best: Option<(f32, Exit)> = None;
    // Off either end of the platform, or along its back edge.
    let end_out = p.inner + (LANE_OUT.0 + LANE_OUT.1) / 2.0;
    let mut places = vec![
        (s0 - LANDING_HALF, -1.0, end_out),
        (s1 + LANDING_HALF, 1.0, end_out),
    ];
    for i in 0..30 {
        for s in [s0 + 1.0 + i as f32, s1 - 1.0 - i as f32] {
            places.extend([-1.0, 1.0].map(|dir| (s, dir, p.outer + RAMP_OUT)));
        }
    }
    for (s, dir, out) in places {
        let foot_s = s + dir * (LANDING_HALF + RAMP_LENGTH);
        if !(0.5..track.length() - 0.5).contains(&foot_s) {
            continue;
        }
        let landing = beside(track, p.side, s, out, top);
        let mut foot = beside(track, p.side, foot_s, out, 0.0);
        foot.y = around.terrain.height_at(foot.x, foot.z) + 0.05;
        if !(0.3..1.8).contains(&(landing.y - foot.y)) {
            continue;
        }
        let clear = between(landing, foot, 1.0).all(|q| {
            around.terrain.height_at(q.x, q.z) < q.y
                && !around.has_no_room_for_path(q, 1.0)
                && !on_other_platform(around, q)
                && off_tracks(around, q, SECOND_TRACK_CLEARANCE + RAMP_HALF_WIDTH)
                && poles.iter().all(|t| t.xz().distance(q.xz()) > 1.4)
        });
        if !clear {
            continue;
        }
        let near = |r: &&Road| {
            (r.points.iter())
                .map(|q| Vec2::from_array(*q).distance(foot.xz()))
                .fold(f32::INFINITY, f32::min)
                < 60.0
        };
        for road in around.near.roads(foot.xz(), 60.0).filter(near) {
            // Planning the walk takes long, so not for a way that is too long already.
            let start = on_ground(around, nearest_on(road, foot.xz()).1);
            if best.as_ref().is_some_and(|b| foot.distance(start) >= b.0) {
                continue;
            }
            let on = along_road(around, road, foot);
            let blocked = between(foot, on[0], 1.0)
                .any(|q| around.skyline.top_at(q.x, q.z) > f32::MIN || !off_tracks(around, q, 3.0));
            let cost = foot.distance(on[0]) + if on.len() < 30 { 20.0 } else { 0.0 };
            if !blocked && best.as_ref().is_none_or(|b| cost < b.0) {
                let way = [landing, foot].into_iter().chain(on).collect();
                best = Some((
                    cost,
                    Exit {
                        s,
                        dir,
                        out,
                        indoors: false,
                        stairs: false,
                        way,
                    },
                ));
            }
        }
    }
    if best.is_none() && p.outer - p.inner > 3.0 * STAIRS_HALF_WIDTH {
        let (s, out) = (s1 - STAIRS_LENGTH - 2.0, p.outer - STAIRS_HALF_WIDTH - 0.4);
        return Exit {
            s,
            dir: 1.0,
            out,
            indoors: true,
            stairs: true,
            way: vec![
                beside(track, p.side, s, out, top),
                beside(track, p.side, s + 1.0, out, top),
            ],
        };
    }
    best.map_or_else(
        || Exit {
            s: s1 - 1.0,
            dir: 0.0,
            out: p.outer - 0.5,
            indoors: false,
            stairs: false,
            way: vec![beside(track, p.side, s1 - 1.0, p.outer - 0.5, top)],
        },
        |b| b.1,
    )
}

/// The house over the stairs down from a platform, behind the wall with the door.
fn stairs_data(p: &Platform, exit: &Exit, track: &Track) -> MeshData {
    let mut m = MeshData::default();
    let middle = exit.s + exit.dir * (0.4 + STAIRS_LENGTH / 2.0);
    let t = track.tangent(middle);
    let axes = [
        track.right(middle),
        Vec3::Y,
        Vec3::new(t.x, 0.0, t.z).normalize(),
    ];
    let at = |up: f32| {
        beside(
            track,
            p.side,
            middle,
            exit.out,
            RAIL_TOP + PLATFORM_HEIGHT + up,
        )
    };
    let half = Vec3::new(STAIRS_HALF_WIDTH, 1.4, STAIRS_LENGTH / 2.0);
    m.push_oriented_box(at(half.y - 0.1), axes, half);
    m.fill_color(srgb(0.62, 0.64, 0.65));
    let roof = Vec3::new(half.x + 0.2, 0.08, half.z + 0.2);
    m.push_oriented_box(at(2.0 * half.y - 0.02), axes, roof);
    m.fill_color(srgb(0.25, 0.27, 0.29));
    m
}

/// The dark opening of an exit into a building, in front of the wall.
fn door_data(p: &Platform, exit: &Exit, track: &Track) -> MeshData {
    let mut m = MeshData::default();
    let wall = exit.s + exit.dir * 0.4;
    let up = RAIL_TOP + PLATFORM_HEIGHT + DOOR_HALF.y;
    let t = track.tangent(wall);
    let axes = [
        track.right(wall),
        Vec3::Y,
        Vec3::new(t.x, 0.0, t.z).normalize(),
    ];
    let centre = beside(track, p.side, wall, exit.out, up);
    m.push_oriented_box(centre, axes, DOOR_HALF + Vec3::new(0.12, 0.12, -0.04));
    m.fill_color(srgb(0.20, 0.30, 0.45));
    m.push_oriented_box(centre, axes, DOOR_HALF);
    m.fill_color(srgb(0.05, 0.055, 0.07));
    m
}

/// What an exit looks like: a door, or a ramp from a landing at the height of the platform.
pub fn exit_data(p: &Platform, exit: &Exit, track: &Track, terrain: &Terrain) -> MeshData {
    let mut m = MeshData::default();
    if exit.dir == 0.0 {
        return m;
    }
    if exit.indoors {
        let mut door = door_data(p, exit, track);
        if exit.stairs {
            door.append(stairs_data(p, exit, track));
        }
        return door;
    }
    let top = track.position(exit.s).y + RAIL_TOP + PLATFORM_HEIGHT;
    let foot = exit.way[1].y;
    // (distance down the ramp, height of the surface)
    let mut rows = vec![(-LANDING_HALF, top)];
    for i in 0..=5 {
        let u = i as f32 / 5.0;
        rows.push((LANDING_HALF + RAMP_LENGTH * u, top + (foot - top) * u));
    }
    let edge = |along: f32, out: f32, y: f32| {
        let mut q = beside(
            track,
            p.side,
            exit.s + exit.dir * along,
            exit.out + out,
            0.0,
        );
        q.y = y;
        q
    };
    let (near, far) = (-RAMP_HALF_WIDTH, RAMP_HALF_WIDTH);
    let bottom = |q: Vec3| Vec3::new(q.x, terrain.height_at(q.x, q.z).min(q.y) - 0.5, q.z);
    for w in rows.windows(2) {
        let [a, b, c, d] = [
            edge(w[0].0, near, w[0].1),
            edge(w[1].0, near, w[1].1),
            edge(w[1].0, far, w[1].1),
            edge(w[0].0, far, w[0].1),
        ];
        let up = (b - a).cross(d - a).normalize();
        m.push_quad([a, b, c, d], if up.y < 0.0 { -up } else { up });
        let out = track.right(exit.s) * p.side;
        for (e, f, n) in [(d, c, out), (a, b, -out)] {
            // Exactly square to the wall, as it follows the curve of the track.
            let wall = (f - e).cross(Vec3::Y).normalize();
            let wall = if wall.dot(n) < 0.0 { -wall } else { wall };
            m.push_quad([e, f, bottom(f), bottom(e)], wall);
        }
    }
    let (a, d) = (
        edge(-LANDING_HALF, near, top),
        edge(-LANDING_HALF, far, top),
    );
    let end = (d - a).cross(Vec3::Y).normalize();
    let back = -track.tangent(exit.s) * exit.dir;
    let end = if end.dot(back) < 0.0 { -end } else { end };
    m.push_quad([a, d, bottom(d), bottom(a)], end);
    m.fill_color(srgb(0.56, 0.55, 0.52));
    m
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    Waiting,
    /// In line for a door; place 0 is next.
    Queue {
        door: usize,
        place: usize,
    },
    Entering {
        door: usize,
    },
    /// On the train until this stop of the leg.
    Riding {
        stop: usize,
    },
    /// Behind an open door, about to get off after `order` others.
    Inside {
        door: usize,
        order: usize,
    },
    Alighting {
        door: usize,
    },
    /// Along the platform to the exit.
    Leaving,
    /// This far along the way of the exit.
    Away(f32),
    Gone,
}

#[derive(Clone, Debug)]
pub struct Person {
    pub id: u32,
    /// Index into [`Crowd::areas`].
    area: usize,
    stage: Stage,
    /// Place on the platform.
    at: Vec2,
    /// Where they walk along the platform (m from the track).
    lane: f32,
    /// Their usual speed (m/s).
    pace: f32,
    speed: f32,
    /// Feet, in the world.
    pub pos: Vec3,
    /// Horizontal.
    pub facing: Vec3,
    /// For the legs (m).
    pub walked: f32,
    /// How fast they moved in the last step (m/s).
    pub moving: f32,
}

impl Person {
    /// Whether they can be seen: not on the train.
    pub fn is_out(&self) -> bool {
        !matches!(
            self.stage,
            Stage::Riding { .. } | Stage::Inside { .. } | Stage::Gone
        )
    }

    /// Whether the train has to wait for them.
    fn holds_doors(&self) -> bool {
        match self.stage {
            Stage::Queue { .. } | Stage::Entering { .. } | Stage::Inside { .. } => true,
            Stage::Alighting { .. } => self.at.y < OFF_THE_TRAIN,
            _ => false,
        }
    }
}

/// Everybody on the platforms where the train stops, and those on board who will get off.
#[derive(Resource, Clone, Debug)]
pub struct Crowd {
    areas: Vec<Area>,
    pub people: Vec<Person>,
    /// As they were when the leg began, for a restart.
    at_start: Vec<Person>,
    doors: Vec<DoorPlace>,
    /// The doors were open in the last step.
    open: bool,
    next_id: u32,
}

/// Speed for a walk of `distance` to a door: far away they have to run. Whoever is nearer
/// still gets there first.
fn hurry(distance: f32) -> f32 {
    (WALK + 0.1 * (distance - 6.0)).clamp(WALK, RUN)
}

/// Where to go now to get from `at` to `to` past `posts`: straight on, or beside the nearest
/// one in the way.
fn around_posts(at: Vec2, to: Vec2, posts: &[Vec2]) -> Vec2 {
    let way = to - at;
    let Some(dir) = way.try_normalize() else {
        return to;
    };
    let blocking = |c: &&Vec2| {
        let ahead = (**c - at).dot(dir);
        ahead > 0.0
            && ahead < LOOK_AHEAD.min(way.length() + KEEP_OFF)
            && (**c - at).perp_dot(dir).abs() < KEEP_OFF
    };
    let first = posts
        .iter()
        .filter(blocking)
        .min_by(|a, b| at.distance(**a).total_cmp(&at.distance(**b)));
    first.map_or(to, |c| {
        // On the side where they already are.
        let side = if (*c - at).perp_dot(dir) >= 0.0 {
            dir.perp()
        } else {
            -dir.perp()
        };
        *c + side * (KEEP_OFF + 0.12)
    })
}

/// Point and direction at `along` metres on a line of points; the direction is zero at its end.
fn on_way(way: &[Vec3], mut along: f32) -> (Vec3, Vec3) {
    for w in way.windows(2) {
        let length = w[0].distance(w[1]);
        if along < length {
            return (w[0].lerp(w[1], along / length), (w[1] - w[0]) / length);
        }
        along -= length;
    }
    (way[way.len() - 1], Vec3::ZERO)
}

impl Crowd {
    /// For the first leg of the game.
    pub fn new(areas: Vec<Area>, service: &Service, track: &Track, seed: u32) -> Self {
        let mut crowd = Self {
            areas,
            people: Vec::new(),
            at_start: Vec::new(),
            doors: Vec::new(),
            open: false,
            next_id: 0,
        };
        crowd.begin_leg(service, track, seed);
        crowd
    }

    /// The area at the train on the side of the open doors.
    fn area_at(&self, service: &Service) -> Option<usize> {
        let stop = &service.stop().platform;
        let mid = (stop.s0 + stop.s1) / 2.0;
        self.areas.iter().position(|a| {
            a.platform.side == service.door_side && (a.platform.s0..a.platform.s1).contains(&mid)
        })
    }

    fn area_of(&self, platform: &Platform) -> Option<usize> {
        self.areas
            .iter()
            .position(|a| a.platform.side == platform.side && a.platform.s0 == platform.s0)
    }

    /// Fills the platforms and the train for a leg. Whoever is at its first stop stays, as
    /// the player can see them.
    pub fn begin_leg(&mut self, service: &Service, track: &Track, seed: u32) {
        let areas: Vec<Option<usize>> = service
            .stops
            .iter()
            .map(|s| self.area_of(&s.platform))
            .collect();
        self.people.retain(|p| match p.stage {
            Stage::Waiting => Some(p.area) == areas[0],
            Stage::Riding { .. } | Stage::Gone => false,
            _ => true,
        });
        // Any still on board get off when the doors count as open again.
        for p in &mut self.people {
            if matches!(p.stage, Stage::Inside { .. }) {
                p.stage = Stage::Riding { stop: 0 };
            }
        }
        self.open = false;
        let last = areas.len() - 1;
        for (i, area) in areas.into_iter().enumerate() {
            let Some(area) = area else { continue };
            let waits = |p: &Person| p.stage == Stage::Waiting && p.area == area;
            if !self.people.iter().any(waits) {
                self.fill(area, service.stops[i].head_s, track, seed);
            }
            let off = match i {
                0 => 0,
                _ if i == last => OFF_AT_END,
                _ => OFF_BETWEEN,
            };
            for _ in 0..off {
                self.add(area, Stage::Riding { stop: i }, Vec2::ZERO, seed);
            }
        }
        self.at_start = self.people.clone();
    }

    /// Everybody as they were at the beginning of the leg.
    pub fn restart(&mut self) {
        self.people = self.at_start.clone();
        self.open = false;
    }

    fn add(&mut self, area: usize, stage: Stage, at: Vec2, seed: u32) {
        let id = self.next_id;
        self.next_id += 1;
        let p = &self.areas[area].platform;
        let lane = p.inner + LANE_OUT.0 + (LANE_OUT.1 - LANE_OUT.0) * hash01(id, 21, seed);
        self.people.push(Person {
            id,
            area,
            stage,
            at,
            lane,
            pace: 1.2 + 0.4 * hash01(id, 22, seed),
            speed: WALK,
            pos: Vec3::ZERO,
            facing: Vec3::X,
            walked: 0.0,
            moving: 0.0,
        });
    }

    /// People waiting around where the doors will be after a perfect stop.
    fn fill(&mut self, area: usize, head_s: f32, track: &Track, seed: u32) {
        let doors = door_places(track, head_s);
        let Area {
            platform, posts, ..
        } = self.areas[area].clone();
        let mut homes: Vec<Vec2> = Vec::new();
        for try_ in 0..2000 {
            if homes.len() == WAITING {
                break;
            }
            let r = |salt: u32| hash01(try_, salt, seed.wrapping_add(area as u32 * 7919));
            let door = doors[(r(1) * doors.len() as f32) as usize % doors.len()];
            let out = HOME_OUT.0 + (HOME_OUT.1 - HOME_OUT.0) * r(3);
            let at = Vec2::new(door.s + 5.0 * (r(2) * 2.0 - 1.0), platform.inner + out);
            let free = (platform.s0 + 1.0..platform.s1 - 1.0).contains(&at.x)
                && doors.iter().all(|d| (d.s - at.x).abs() > 0.8)
                && posts.iter().all(|p| p.distance(at) > 0.7)
                && homes.iter().all(|h| h.distance(at) > 0.9);
            if free {
                homes.push(at);
            }
        }
        for at in homes {
            self.add(area, Stage::Waiting, at, seed);
            let i = self.people.len() - 1;
            let person = &mut self.people[i];
            person.pos = beside(track, platform.side, at.x, at.y, RAIL_TOP + PLATFORM_HEIGHT);
            // More or less towards the track.
            let turn = 1.6 * (hash01(person.id, 23, seed) - 0.5);
            let towards = -track.right(at.x) * platform.side;
            person.facing = Quat::from_rotation_y(turn) * towards;
        }
    }

    /// How many still have to get on or off before the doors can close.
    pub fn holding(&self) -> usize {
        self.people.iter().filter(|p| p.holds_doors()).count()
    }

    /// Gives everyone at the train a door.
    fn open_doors(&mut self, service: &Service, train: &Train, track: &Track) {
        let Some(area) = self.area_at(service) else {
            return;
        };
        self.doors = door_places(track, train.head_s);
        let n = self.doors.len();
        let first = (self.next_id as usize * 5) % n;
        let mut off = 0;
        for p in &mut self.people {
            if matches!(p.stage, Stage::Riding { stop } if stop <= service.at) {
                let door = (first + off * 3) % n;
                p.stage = Stage::Inside {
                    door,
                    order: off / n,
                };
                p.at = Vec2::new(self.doors[door].s, INSIDE);
                let platform = &self.areas[area].platform;
                p.lane += platform.inner - self.areas[p.area].platform.inner;
                p.area = area;
                p.pos = beside(track, platform.side, p.at.x, INSIDE, RAIL_TOP + DOOR_FLOOR);
                p.facing = track.right(p.at.x) * platform.side;
                off += 1;
            }
        }
        if service.at_terminus() {
            return; // those waiting take the train back
        }
        let doors = &self.doors;
        let nearest = |p: &Person| {
            let to = doors.iter().map(|d| (d.s - p.at.x).abs());
            to.fold(f32::INFINITY, f32::min)
        };
        let mut boarding: Vec<usize> = (0..self.people.len())
            .filter(|&i| self.people[i].stage == Stage::Waiting && self.people[i].area == area)
            .collect();
        boarding.sort_by(|&a, &b| nearest(&self.people[a]).total_cmp(&nearest(&self.people[b])));
        let mut queues: Vec<Vec<usize>> = vec![Vec::new(); n];
        for i in boarding {
            let s = self.people[i].at.x;
            let cost = |d: usize| (doors[d].s - s).abs() + QUEUE_COST * queues[d].len() as f32;
            let door = (0..n).min_by(|&a, &b| cost(a).total_cmp(&cost(b)));
            queues[door.unwrap_or(0)].push(i);
        }
        for (door, mut queue) in queues.into_iter().enumerate() {
            let far = |p: &Person| (doors[door].s - p.at.x).abs();
            queue.sort_by(|&a, &b| far(&self.people[a]).total_cmp(&far(&self.people[b])));
            for (place, i) in queue.into_iter().enumerate() {
                let p = &mut self.people[i];
                let distance = far(p);
                p.stage = Stage::Queue { door, place };
                p.lane = p.at.y;
                p.speed = hurry(distance);
            }
        }
    }

    /// Lets the next one through each door that is free: first off, then on.
    fn direct(&mut self) {
        for d in 0..self.doors.len() {
            let mut blocked = false;
            let (mut next_off, mut next_on) = (None, None);
            for (i, p) in self.people.iter().enumerate() {
                let edge = self.areas[p.area].platform.inner;
                match p.stage {
                    Stage::Alighting { door } if door == d => {
                        // Right behind another one getting off, but not into them.
                        blocked |= p.at.y < edge + 0.5;
                    }
                    Stage::Entering { door } if door == d => blocked |= p.at.y > DOOR_FREE,
                    Stage::Inside { door, order } if door == d => {
                        if next_off.is_none_or(|(o, _)| order < o) {
                            next_off = Some((order, i));
                        }
                    }
                    Stage::Queue { door, place: 0 } if door == d => {
                        let there = p.at.distance(self.queue_place(p, d, 0)) < 0.15;
                        next_on = there.then_some(i);
                    }
                    _ => {}
                }
            }
            if blocked {
                continue;
            }
            if let Some((_, i)) = next_off {
                self.people[i].stage = Stage::Alighting { door: d };
                continue;
            }
            // Nobody steps in while the last one off is still in front of the door.
            let coming = |p: &Person| {
                p.stage == Stage::Alighting { door: d }
                    && p.at.y < self.areas[p.area].platform.inner + 1.2
            };
            if let Some(i) = next_on.filter(|_| !self.people.iter().any(coming)) {
                self.people[i].stage = Stage::Entering { door: d };
                for p in &mut self.people {
                    if let Stage::Queue { door, place } = &mut p.stage
                        && *door == d
                    {
                        *place = place.saturating_sub(1);
                        p.speed = p.speed.max(WALK);
                    }
                }
            }
        }
    }

    fn queue_place(&self, p: &Person, door: usize, place: usize) -> Vec2 {
        let d = self.doors[door];
        Vec2::new(
            d.s + d.inwards * (QUEUE_START + QUEUE_GAP * place as f32),
            self.areas[p.area].platform.inner + QUEUE_OUT,
        )
    }

    /// Where someone on a platform is heading, how fast, and what they walk around.
    fn aim(&self, p: &Person) -> Option<(Vec2, f32)> {
        let area = &self.areas[p.area];
        let edge = area.platform.inner;
        Some(match p.stage {
            Stage::Queue { door, place } => {
                let goal = self.queue_place(p, door, place);
                // Along the platform first, then up to the edge. Never back again, or a post
                // in the way could turn them round for ever.
                let far = p.at.y > p.lane - 0.05 && (p.at.x - goal.x).abs() > 0.15;
                let goal = if far { Vec2::new(goal.x, p.lane) } else { goal };
                (goal, p.speed)
            }
            Stage::Entering { door } => {
                let s = self.doors[door].s;
                let before = (p.at.x - s).abs() > 0.1 && p.at.y > THRESHOLD + 0.2;
                let out = if before { edge + 0.4 } else { INSIDE };
                (Vec2::new(s, out), STEP_SPEED)
            }
            Stage::Alighting { door } => {
                let out = p.at.y < edge + 0.5;
                let speed = if out { STEP_SPEED } else { p.pace };
                (Vec2::new(self.doors[door].s, p.lane), speed)
            }
            Stage::Leaving => {
                let across = (p.at.x - area.exit.s).abs() < 0.3;
                let out = if across { area.exit.out } else { p.lane };
                (Vec2::new(area.exit.s, out), p.pace)
            }
            _ => return None,
        })
    }

    /// Whether someone else who is leaving is right in front of `p`.
    fn is_behind(&self, p: &Person) -> bool {
        self.people.iter().any(|o| {
            let to = o.pos - p.pos;
            o.id != p.id
                && matches!(o.stage, Stage::Leaving | Stage::Away(_))
                && to.length_squared() < 0.64
                && to.dot(p.facing) > 0.3
        })
    }

    /// Moves everyone by `dt` seconds. `seen` tells whether a place is in the player's view.
    pub fn step(
        &mut self,
        service: &Service,
        train: &Train,
        track: &Track,
        dt: f32,
        seen: &dyn Fn(Vec3) -> bool,
    ) {
        let open = service.doors >= 1.0
            && matches!(
                service.phase,
                Phase::Boarding | Phase::Ready | Phase::Finished
            );
        if open && !self.open {
            self.open_doors(service, train, track);
        }
        self.open = open;
        let n = (dt / MAX_STEP).ceil().max(1.0);
        for _ in 0..n as usize {
            if self.open {
                self.direct();
            }
            self.walk(track, dt / n);
        }
        // Gone once through the door, or at the foot of the ramp or further, unless the player
        // is looking.
        for p in &mut self.people {
            let exit = &self.areas[p.area].exit;
            let first = (exit.way.get(1)).map_or(0.0, |f| f.distance(exit.way[0]));
            let hidden = exit.indoors || !seen(p.pos);
            if matches!(p.stage, Stage::Away(along) if along >= first - 0.05 && hidden) {
                p.stage = Stage::Gone;
            }
        }
        self.people.retain(|p| p.stage != Stage::Gone);
    }

    fn walk(&mut self, track: &Track, dt: f32) {
        // Those waiting stand still, so others walk around them too.
        let standing: Vec<(usize, Vec2)> = self
            .people
            .iter()
            .filter(|p| p.stage == Stage::Waiting)
            .map(|p| (p.area, p.at))
            .collect();
        for i in 0..self.people.len() {
            let p = &self.people[i];
            if !p.is_out() || p.stage == Stage::Waiting {
                continue;
            }
            let area = &self.areas[p.area];
            let platform = &area.platform;
            let slow = match p.stage {
                Stage::Leaving | Stage::Away(_) if self.is_behind(p) => 0.4,
                _ => 1.0,
            };
            let mut next = p.clone();
            if let Stage::Away(along) = p.stage {
                // At the end of the way they stand in line until nobody looks.
                let before = |o: &&Person| {
                    o.area == p.area
                        && matches!(o.stage, Stage::Away(a) if a > along || a == along && o.id < p.id)
                };
                let ahead = self.people.iter().filter(before).count();
                let way: f32 = (area.exit.way.windows(2))
                    .map(|w| w[0].distance(w[1]))
                    .sum();
                let line = if area.exit.indoors {
                    0.0
                } else {
                    0.7 * ahead as f32
                };
                let end = (way - line - 0.01).max(along);
                let along = (along + p.pace * slow * dt).min(end);
                let (pos, dir) = on_way(&area.exit.way, along);
                next.pos = pos;
                if dir != Vec3::ZERO {
                    next.stage = Stage::Away(along);
                }
            } else if let Some((goal, speed)) = self.aim(p) {
                let mut posts = area.posts.clone();
                posts.extend(standing.iter().filter(|s| s.0 == p.area).map(|s| s.1));
                let to = around_posts(p.at, goal, &posts);
                next.at = p.at.move_towards(to, speed * slow * dt);
                let edge = platform.inner + EDGE;
                if matches!(p.stage, Stage::Queue { .. } | Stage::Leaving) {
                    next.at.y = next.at.y.max(edge);
                }
                next.stage = match p.stage {
                    Stage::Entering { .. } if next.at.y <= INSIDE + 0.05 => Stage::Gone,
                    Stage::Alighting { .. } if next.at.y >= p.lane - 0.05 => Stage::Leaving,
                    Stage::Leaving
                        if (next.at.x - area.exit.s).abs() < 0.3
                            && (next.at.y - area.exit.out).abs() < 0.05 =>
                    {
                        Stage::Away(0.0)
                    }
                    stage => stage,
                };
                // Up the step to the floor of the carriage in front of the door.
                let u = ((edge + 0.05 - next.at.y) / (edge + 0.05 - THRESHOLD)).clamp(0.0, 1.0);
                let height = PLATFORM_HEIGHT + (DOOR_FLOOR - PLATFORM_HEIGHT) * u;
                next.pos = beside(
                    track,
                    platform.side,
                    next.at.x,
                    next.at.y,
                    RAIL_TOP + height,
                );
            }
            let moved = (next.pos - p.pos).with_y(0.0);
            let ease = 1.0 - (-TURN * dt).exp();
            let want = if moved.length() > 0.05 * dt {
                moved.normalize()
            } else if let Stage::Queue { .. } = p.stage {
                -track.right(p.at.x) * platform.side
            } else {
                p.facing
            };
            next.facing = (p.facing + (want - p.facing) * ease)
                .with_y(0.0)
                .try_normalize()
                .unwrap_or(want);
            next.walked += moved.length();
            next.moving += (moved.length() / dt.max(1e-6) - p.moving) * ease;
            self.people[i] = next;
        }
    }
}

/// How many builds and colours of figures there are.
const BUILDS: usize = 3;
const COATS: [[f32; 3]; 7] = [
    [0.10, 0.13, 0.22],
    [0.07, 0.07, 0.08],
    [0.45, 0.10, 0.10],
    [0.20, 0.30, 0.22],
    [0.55, 0.42, 0.25],
    [0.75, 0.55, 0.10],
    [0.42, 0.45, 0.50],
];
const TROUSERS: [[f32; 3]; 3] = [[0.09, 0.11, 0.18], [0.06, 0.06, 0.07], [0.30, 0.26, 0.20]];
const SKIN: [[f32; 3]; 3] = [[0.80, 0.60, 0.48], [0.62, 0.43, 0.31], [0.36, 0.23, 0.16]];
const HAIR: [[f32; 3]; 4] = [
    [0.10, 0.07, 0.05],
    [0.30, 0.18, 0.09],
    [0.62, 0.47, 0.25],
    [0.45, 0.44, 0.43],
];
/// Figures are modelled this tall and scaled (m).
#[cfg(test)]
const FIGURE_HEIGHT: f32 = 1.75;
const HIP: f32 = 0.86;
/// Length of two steps (m) and the widest swing of a leg (rad).
const STRIDE: f32 = 1.45;
const SWING: f32 = 0.5;

/// Body of a figure without its legs, feet at the origin, looking along -Z.
pub fn body_data(build: usize, coat: usize) -> MeshData {
    let mut m = MeshData::default();
    let colour = |c: [f32; 3]| srgb(c[0], c[1], c[2]);
    let coat_colour = COATS[coat % COATS.len()];
    // A long coat, a short jacket with a rucksack, a jacket with a bag in the hand.
    let hem = if build == 0 { 0.55 } else { HIP - 0.04 };
    let (hip, shoulder) = ([0.17, 0.115], [0.215, 0.125]);
    let torso = [
        Vec2::new(-hip[0], hem),
        Vec2::new(hip[0], hem),
        Vec2::new(shoulder[0], 1.38),
        Vec2::new(0.10, 1.48),
        Vec2::new(-0.10, 1.48),
        Vec2::new(-shoulder[0], 1.38),
    ];
    m.push_prism(&torso, Vec3::X, Vec3::Y, Vec3::Z, -hip[1], shoulder[1]);
    for side in [-1.0_f32, 1.0] {
        let top = Vec3::new(side * 0.25, 1.40, 0.0);
        m.push_beam(top, Vec3::new(side * 0.27, 0.86, -0.05), 0.095, 0.11);
    }
    m.fill_color(colour(coat_colour));
    let skin = colour(SKIN[(coat * 2 + build) % SKIN.len()]);
    for side in [-1.0_f32, 1.0] {
        let hand = Vec3::new(side * 0.27, 0.81, -0.055);
        m.push_aabb(
            hand - Vec3::new(0.035, 0.06, 0.045),
            hand + Vec3::new(0.035, 0.06, 0.045),
        );
    }
    m.push_cylinder(Vec3::Y * 1.50, Vec3::Y, 0.055, 0.10, 8);
    m.push_cylinder(Vec3::Y * 1.62, Vec3::Y, 0.095, 0.18, 12);
    m.fill_color(skin);
    // Hair or a hat, reaching further down behind.
    let hair = colour(HAIR[(coat + build) % HAIR.len()]);
    m.push_cylinder(Vec3::Y * 1.72, Vec3::Y, 0.105, 0.06, 12);
    m.push_aabb(Vec3::new(-0.095, 1.55, 0.035), Vec3::new(0.095, 1.72, 0.11));
    m.fill_color(hair);
    match build {
        1 => m.push_aabb(Vec3::new(-0.15, 0.95, 0.12), Vec3::new(0.15, 1.38, 0.29)),
        2 => m.push_aabb(Vec3::new(0.225, 0.45, -0.22), Vec3::new(0.315, 0.74, 0.12)),
        _ => {}
    }
    let bag = coat_colour.map(|c| 0.12 + c * 0.3);
    m.fill_color(colour(bag));
    m
}

/// A leg hanging from the hip at the origin.
pub fn leg_data(trousers: usize) -> MeshData {
    let mut m = MeshData::default();
    m.push_beam(Vec3::Y * 0.02, Vec3::Y * (0.08 - HIP), 0.13, 0.14);
    let t = TROUSERS[trousers % TROUSERS.len()];
    m.fill_color(srgb(t[0], t[1], t[2]));
    m.push_aabb(
        Vec3::new(-0.055, -HIP, -0.17),
        Vec3::new(0.055, 0.09 - HIP, 0.08),
    );
    m.fill_color(srgb(0.05, 0.045, 0.04));
    m
}

/// Angle of the leg on `side` (+1 / -1) of a walking figure.
fn leg_angle(p: &Person, side: f32) -> f32 {
    let phase = p.walked / STRIDE * std::f32::consts::TAU;
    side * phase.sin() * SWING * (p.moving / WALK).clamp(0.0, 1.3)
}

/// The figure of the person with this id.
#[derive(Component)]
pub struct Figure(u32);

#[derive(Component)]
pub struct FigureLeg {
    id: u32,
    side: f32,
}

/// Models that the figures share.
#[derive(Resource)]
pub struct Wardrobe {
    bodies: Vec<Handle<Mesh>>,
    legs: Vec<Handle<Mesh>>,
    material: Handle<StandardMaterial>,
}

impl Wardrobe {
    pub fn new(meshes: &mut Assets<Mesh>, materials: &mut Assets<StandardMaterial>) -> Self {
        let bodies = (0..BUILDS * COATS.len()).map(|i| body_data(i % BUILDS, i / BUILDS));
        Self {
            bodies: bodies.map(|b| meshes.add(b.into_mesh())).collect(),
            legs: (0..TROUSERS.len())
                .map(|t| meshes.add(leg_data(t).into_mesh()))
                .collect(),
            material: materials.add(StandardMaterial {
                base_color: Color::WHITE, // coloured per vertex
                perceptual_roughness: 0.9,
                ..default()
            }),
        }
    }
}

/// Lets this much time pass at once when the doors open, for screenshots (s).
#[derive(Resource)]
pub struct Ahead(pub f32);

/// Moves the passengers and tells the service whom the doors wait for.
#[allow(clippy::too_many_arguments)]
pub fn run_crowd(
    mut commands: Commands,
    mut crowd: ResMut<Crowd>,
    mut service: ResMut<Service>,
    train: Res<Train>,
    track: Res<Track>,
    step: Res<Step>,
    ahead: Option<Res<Ahead>>,
    camera: Single<&Transform, With<Camera3d>>,
) {
    let eye = camera.translation;
    let forward = camera.forward().as_vec3();
    let seen = |p: Vec3| {
        let to = p - eye;
        to.length() < UNSEEN_DISTANCE && to.normalize_or_zero().dot(forward) > UNSEEN_COS
    };
    crowd.step(&service, &train, &track, step.dt, &seen);
    if let Some(ahead) = ahead.filter(|_| crowd.open) {
        crowd.step(&service, &train, &track, ahead.0, &seen);
        commands.remove_resource::<Ahead>();
    }
    let holding = crowd.holding();
    if service.holding != holding {
        service.holding = holding;
    }
}

/// Shows a figure for everyone who is not on the train.
pub fn place_figures(
    mut commands: Commands,
    crowd: Res<Crowd>,
    wardrobe: Res<Wardrobe>,
    mut figures: Query<(Entity, &Figure, &mut Transform), Without<FigureLeg>>,
    mut legs: Query<(&FigureLeg, &mut Transform), Without<Figure>>,
) {
    let mut missing: HashMap<u32, &Person> = crowd
        .people
        .iter()
        .filter(|p| p.is_out())
        .map(|p| (p.id, p))
        .collect();
    let shown = missing.clone();
    let size = |id: u32| 0.92 + 0.13 * hash01(id, 31, 3);
    let pose = |p: &Person| {
        Transform::from_translation(p.pos)
            .looking_to(p.facing, Vec3::Y)
            .with_scale(Vec3::splat(size(p.id)))
    };
    for (entity, figure, mut transform) in &mut figures {
        match missing.remove(&figure.0) {
            Some(p) => {
                transform.set_if_neq(pose(p));
            }
            None => commands.entity(entity).despawn(),
        }
    }
    for (leg, mut transform) in &mut legs {
        if let Some(p) = shown.get(&leg.id) {
            let rotation = Quat::from_rotation_x(leg_angle(p, leg.side));
            if transform.rotation != rotation {
                transform.rotation = rotation;
            }
        }
    }
    for p in missing.into_values() {
        let pick = |salt: u32, n: usize| (hash01(p.id, salt, 3) * n as f32) as usize % n;
        let body = &wardrobe.bodies[pick(32, wardrobe.bodies.len())];
        let leg = &wardrobe.legs[pick(33, wardrobe.legs.len())];
        let material = MeshMaterial3d(wardrobe.material.clone());
        commands
            .spawn((Figure(p.id), pose(p), Visibility::default()))
            .with_children(|parent| {
                parent.spawn((Mesh3d(body.clone()), material.clone()));
                for side in [-1.0, 1.0] {
                    parent.spawn((
                        FigureLeg { id: p.id, side },
                        Mesh3d(leg.clone()),
                        material.clone(),
                        Transform::from_xyz(side * 0.085, HIP, 0.0)
                            .with_rotation(Quat::from_rotation_x(leg_angle(p, side))),
                    ));
                }
            });
    }
}

#[cfg(test)]
pub mod test_util {
    use std::sync::OnceLock;

    use super::*;
    use crate::lineside::test_util::with_real;
    use crate::scenery::{passenger_areas, place_lineside};
    use crate::wires::supports;

    /// The areas of the real route, worked out once for all tests.
    pub fn real_areas() -> Vec<Area> {
        static AREAS: OnceLock<Vec<Area>> = OnceLock::new();
        let areas = AREAS.get_or_init(|| {
            let found = OnceLock::new();
            with_real(|around, route| {
                let avoid = place_lineside(around, route).avoid;
                let poles: Vec<Vec3> = supports(around, &avoid)
                    .iter()
                    .flat_map(|s| s.poles.iter().map(|p| p.base))
                    .collect();
                let _ = found.set(passenger_areas(
                    around,
                    route,
                    &avoid.things,
                    &poles,
                    &avoid.sights,
                ));
            });
            found.into_inner().unwrap()
        });
        areas.clone()
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::test_util::real_areas;
    use super::*;
    use crate::lineside::test_util::with_real;
    use crate::mesh_data::test_util::assert_valid;
    use crate::route::{ASSET_DIR, Route, load_route};
    use crate::service::Leg;
    use crate::service::Section;

    const DT: f32 = 1.0 / 60.0;

    fn real() -> (Track, Route) {
        load_route(Path::new(ASSET_DIR)).expect("route data")
    }

    fn never(_: Vec3) -> bool {
        false
    }

    /// A service standing at stop `at` with open doors, and the train `off` metres past the mark.
    fn standing(route: &Route, leg: Leg, at: usize, off: f32) -> (Service, Train) {
        let mut service = Service::new(route, Section::North, leg).unwrap();
        (service.at, service.phase, service.doors) = (at, Phase::Boarding, 1.0);
        service.door_side = service.stop().platform.side;
        let head_s = service.stop().head_s + off;
        (service, Train { head_s, speed: 0.0 })
    }

    /// Asserts that nobody is where they cannot be.
    fn check_places(crowd: &Crowd, what: &str) {
        for p in crowd.people.iter().filter(|p| p.is_out()) {
            if matches!(p.stage, Stage::Away(_)) {
                continue;
            }
            let area = &crowd.areas[p.area];
            let at = p.at;
            if at.y < area.platform.inner + EDGE - 0.01 {
                let door = crowd.doors.iter().map(|d| (d.s - at.x).abs());
                let off = door.fold(f32::INFINITY, f32::min);
                assert!(
                    off < 0.3,
                    "{what}: {p:?} over the edge, {off} m from a door"
                );
            }
            for post in &area.posts {
                assert!(post.distance(at) > 0.3, "{what}: {p:?} in a post at {post}");
            }
            let along = area.platform.s0 - LANDING_HALF..=area.platform.s1 + LANDING_HALF;
            assert!(along.contains(&at.x), "{what}: {p:?}");
        }
    }

    /// Runs until the doors may close; returns how long it took.
    fn board(crowd: &mut Crowd, service: &Service, train: &Train, track: &Track, dt: f32) -> f32 {
        let what = format!("{:?} {} head {}", service.leg, service.at, train.head_s);
        let mut t = 0.0;
        loop {
            crowd.step(service, train, track, dt, &|_| true);
            t += dt;
            check_places(crowd, &what);
            if crowd.holding() == 0 {
                return t;
            }
            let stuck = crowd.people.iter().find(|p| p.holds_doors());
            let posts = |p: &Person| {
                let posts = crowd.areas[p.area].posts.iter();
                posts.filter(|q| q.distance(p.at) < 2.0).collect::<Vec<_>>()
            };
            assert!(
                t < 60.0,
                "{what}: never done: {stuck:?} aim {:?} near {:?}",
                stuck.map(|p| crowd.aim(p)),
                stuck.map(posts)
            );
        }
    }

    fn count(crowd: &Crowd, is: impl Fn(&Stage) -> bool) -> usize {
        crowd.people.iter().filter(|p| is(&p.stage)).count()
    }

    #[test]
    fn everyone_gets_on_or_off_wherever_the_train_may_stop() {
        let (track, route) = real();
        let mut slowest: Vec<(f32, f32)> = Vec::new();
        for leg in [Leg::Outbound, Leg::Return] {
            for at in 0..3 {
                for off in [0.0_f32, 2.0, 10.0, 20.0, 40.0] {
                    for (seed, sign) in (0..24).map(|i| (i, if i % 2 == 0 { 1.0 } else { -1.0 })) {
                        let (service, train) = standing(&route, leg, at, off * sign);
                        if service.alignment(&train) != crate::service::Alignment::Full {
                            continue;
                        }
                        let start = Service::new(&route, Section::North, leg).unwrap();
                        let mut crowd = Crowd::new(real_areas(), &start, &track, seed);
                        let waiting = count(&crowd, |s| *s == Stage::Waiting);
                        assert_eq!(waiting, 3 * WAITING);
                        let t = board(&mut crowd, &service, &train, &track, DT);
                        let off_here = [0, OFF_BETWEEN, OFF_BETWEEN + OFF_AT_END][at];
                        let on_here = if at == 2 { 0 } else { WAITING };
                        let riding = count(&crowd, |s| matches!(s, Stage::Riding { .. }));
                        assert_eq!(riding, OFF_BETWEEN + OFF_AT_END - off_here);
                        let waiting = count(&crowd, |s| *s == Stage::Waiting);
                        assert_eq!(waiting, 3 * WAITING - on_here);
                        // Some may be out of the door of the station already.
                        let leaving = crowd.people.len() - riding - waiting;
                        assert!(leaving <= off_here && leaving + 3 >= off_here);
                        if at < 2 {
                            match slowest.iter_mut().find(|s| s.0 == off) {
                                Some(s) => s.1 = s.1.max(t),
                                None => slowest.push((off, t)),
                            }
                        }
                    }
                }
            }
        }
        println!("slowest boarding by distance from the mark: {slowest:?}");
        for (off, t) in slowest {
            assert!(t < if off <= 2.0 { 15.0 } else { 25.0 }, "{t} s at {off} m");
        }
    }

    #[test]
    fn those_who_got_off_all_find_the_way_out() {
        let (track, route) = real();
        for (leg, side) in [
            (Leg::Outbound, -1.0),
            (Leg::Return, 1.0),
            (Leg::Return, -1.0),
        ] {
            let (mut service, train) = standing(&route, leg, 2, 0.0);
            service.door_side = side;
            let mut crowd = Crowd::new(real_areas(), &service, &track, 5);
            board(&mut crowd, &service, &train, &track, DT);
            let mut t = 0.0;
            while count(&crowd, |s| *s != Stage::Waiting) > 0 {
                crowd.step(&service, &train, &track, 0.1, &never);
                check_places(&crowd, "leaving");
                t += 0.1;
                assert!(t < 240.0, "{leg:?} {side}: {:?}", crowd.people.last());
            }
            println!("{leg:?} {side}: all gone after {t:.0} s");
            // While somebody looks, nobody vanishes.
            let mut crowd = Crowd::new(real_areas(), &service, &track, 5);
            for _ in 0..3000 {
                crowd.step(&service, &train, &track, 0.1, &|_| true);
            }
            let gone = count(&crowd, |s| *s != Stage::Waiting);
            assert_eq!(gone, OFF_BETWEEN + OFF_AT_END);
        }
    }

    #[test]
    fn the_frame_rate_does_not_matter() {
        let (track, route) = real();
        let (service, train) = standing(&route, Leg::Outbound, 1, 6.0);
        let [a, b] = [30.0, 144.0].map(|fps: f32| {
            let mut crowd = Crowd::new(real_areas(), &service, &track, 3);
            board(&mut crowd, &service, &train, &track, 1.0 / fps)
        });
        assert!((a - b).abs() < 0.4, "{a} s and {b} s");
    }

    #[test]
    fn a_restart_repeats_the_people_and_the_next_leg_keeps_those_in_view() {
        let (track, route) = real();
        let (out, train) = standing(&route, Leg::Outbound, 2, 0.0);
        let mut crowd = Crowd::new(real_areas(), &out, &track, 9);
        let places = |c: &Crowd| -> Vec<(u32, Vec3, Stage)> {
            c.people.iter().map(|p| (p.id, p.pos, p.stage)).collect()
        };
        let before = places(&crowd);
        // Straight on after a second, with people still on board.
        for _ in 0..60 {
            crowd.step(&out, &train, &track, DT, &never);
        }
        assert!(count(&crowd, |s| matches!(s, Stage::Inside { .. })) > 0);
        let mut again = crowd.clone();
        again.restart();
        assert_eq!(places(&again), before);

        let mariero = crowd.area_of(&out.stop().platform).unwrap();
        let there = |c: &Crowd| -> Vec<(u32, Vec3)> {
            let here = c.people.iter().filter(|p| p.is_out() && p.area == mariero);
            here.map(|p| (p.id, p.pos)).collect()
        };
        let visible = there(&crowd);
        let back = Service::new(&route, Section::North, Leg::Return).unwrap();
        crowd.begin_leg(&back, &track, 10);
        assert_eq!(there(&crowd), visible);
        board(&mut crowd, &back, &train, &track, DT);
        // Everyone from the outbound leg is off, and those for the return leg on.
        let left = |s: &Stage| matches!(s, Stage::Riding { stop: 0 } | Stage::Inside { .. });
        assert_eq!(count(&crowd, left), 0);
        let waits = |p: &&Person| p.stage == Stage::Waiting && p.area == mariero;
        assert_eq!(crowd.people.iter().filter(waits).count(), 0);
    }

    #[test]
    fn those_waiting_stay_when_the_train_passes() {
        let (track, route) = real();
        let (mut service, train) = standing(&route, Leg::Outbound, 1, 0.0);
        let mut crowd = Crowd::new(real_areas(), &service, &track, 2);
        (service.phase, service.doors) = (Phase::Running, 0.0);
        let before: Vec<Vec3> = crowd.people.iter().map(|p| p.pos).collect();
        for _ in 0..600 {
            crowd.step(&service, &train, &track, DT, &never);
        }
        let after: Vec<Vec3> = crowd.people.iter().map(|p| p.pos).collect();
        assert_eq!((before, crowd.holding()), (after, 0));
    }

    #[test]
    fn real_ramps_lead_to_paths_clear_of_the_tracks() {
        with_real(|around, _| {
            for area in real_areas() {
                let (p, exit) = (&area.platform, &area.exit);
                assert!(exit.dir != 0.0, "no way out of {p:?}");
                // Paradis, Gausel and Skeiane; at Sandnes the platform is above the streets.
                let sandnes = (14_000.0..15_000.0).contains(&p.s0);
                let station = [1000.0..2000.0, 8700.0..9000.0, 15_000.0..16_000.0]
                    .iter()
                    .any(|at| at.contains(&p.s0));
                assert_eq!(exit.indoors, station || sandnes, "{exit:?}");
                assert_eq!(exit.stairs, sandnes);
                assert_valid(&exit_data(p, exit, around.track, around.terrain), "ramp");
                if exit.indoors {
                    println!("a door at {:.1}", exit.s);
                    continue;
                }
                let drop = exit.way[0].y - exit.way[1].y;
                let to_path = exit.way[1].distance(exit.way[2]);
                println!(
                    "side {} at {:.0}: ramp at {:.0} ({:+}), {drop:.2} m down, {to_path:.1} m \
                     to the path, {} points",
                    p.side,
                    p.s0,
                    exit.s,
                    exit.dir,
                    exit.way.len()
                );
                assert!(drop / RAMP_LENGTH < 0.18, "{drop} m");
                assert!(to_path < 25.0, "{to_path} m to the path");
                for w in exit.way.windows(2) {
                    for q in between(w[0], w[1], 1.0) {
                        assert!(!on_other_platform(around, q), "{q} in a platform");
                        assert!(off_tracks(around, q, 2.3), "{q} too near a track");
                    }
                }
            }
        });
    }

    #[test]
    fn figures_are_valid_and_fit_through_the_doors() {
        for build in 0..BUILDS {
            for coat in 0..COATS.len() {
                let body = body_data(build, coat);
                assert_valid(&body, "body");
                let (lo, hi) = body.bounds();
                assert!((hi.y - FIGURE_HEIGHT).abs() < 0.03 && hi.x.max(-lo.x) < 0.4);
            }
        }
        for t in 0..TROUSERS.len() {
            let leg = leg_data(t);
            assert_valid(&leg, "leg");
            assert!((leg.bounds().0.y + HIP).abs() < 1e-3);
        }
    }

    #[test]
    fn figures_appear_and_disappear_with_the_people() {
        use bevy::ecs::system::RunSystemOnce;
        let (track, route) = real();
        let (service, train) = standing(&route, Leg::Outbound, 1, 0.0);
        let mut world = World::new();
        let (mut meshes, mut materials) = (Assets::default(), Assets::default());
        world.insert_resource(Wardrobe::new(&mut meshes, &mut materials));
        world.insert_resource(Crowd::new(real_areas(), &service, &track, 1));
        for _ in 0..40 {
            world
                .resource_mut::<Crowd>()
                .step(&service, &train, &track, 0.5, &never);
            world.run_system_once(place_figures).unwrap();
            let people = world.resource::<Crowd>().people.clone();
            let mut want: Vec<u32> = people.iter().filter(|p| p.is_out()).map(|p| p.id).collect();
            let mut figures = world.query::<&Figure>();
            let mut have: Vec<u32> = figures.iter(&world).map(|f| f.0).collect();
            want.sort();
            have.sort();
            assert_eq!(want, have);
            let mut legs = world.query::<&FigureLeg>();
            assert_eq!(legs.iter(&world).count(), 2 * have.len());
        }
    }
}
