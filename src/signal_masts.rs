//! Signal masts beside the track. The heads are static geometry; every lamp is an entity of
//! its own that swaps between a dark and a glowing material as the [`Signals`] change.
//!
//! Heads and lamps are far larger than real ones: at 300 m, a real lamp would be smaller
//! than a pixel.

use bevy::prelude::*;

use crate::lamps::beacon;
use crate::lineside::{Spot, Surroundings, View};
use crate::mesh_data::MeshData;
use crate::scenery::srgb;
use crate::signals::{DistantAspect, MainAspect, SIGNALS, Signals};

/// Distances of the mast from the centreline (m), the usual one first. Masts for the two
/// directions stand on the same side, some only 20 m apart, so one has to stand further out
/// to be seen past the other.
const LATERALS: [f32; 3] = [3.7, 5.0, 8.5];
/// Height of the lower end of the heads above the rails (m): over the driver's eye, so that
/// they stand out against the sky.
const HEAD_BOTTOM: f32 = 4.0;
/// The same for a mast with two heads.
const UPPER_HEAD_BOTTOM: f32 = 5.4;
const LOWER_HEAD_BOTTOM: f32 = 2.5;

const LAMP_RADIUS: f32 = 0.47;
/// Distance between the middles of two lamps (m).
const LAMP_SPACING: f32 = 1.2;
const HEAD_WIDTH: f32 = 1.2;
/// Width of the pale edge around a head (m).
const EDGE: f32 = 0.12;
/// Depth of a head (m), and of the pale and the dark plate on its front.
const HEAD_DEPTH: f32 = 0.24;
const PLATE: f32 = 0.03;

/// Time from one flash to the next (s); the lamp is lit for the first half.
const FLASH_PERIOD: f32 = 1.0;

/// A lamp's place in its head.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    MainUpperGreen,
    MainRed,
    MainLowerGreen,
    DistantYellow,
    DistantGreen,
}

use Place::*;

/// The lamps of a main head from the top. The red one in the middle keeps the two greens
/// apart, so that they can be told from one green at a distance.
const MAIN_HEAD: [Place; 3] = [MainUpperGreen, MainRed, MainLowerGreen];
/// The lamps of a distant head from the top.
const DISTANT_HEAD: [Place; 2] = [DistantYellow, DistantGreen];

/// A lamp of the main signal with this index in [`SIGNALS`], or of its distant signal.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lamp {
    pub signal: usize,
    pub place: Place,
}

/// Whether `lamp` is lit with the given aspects, `time` seconds into the game.
fn is_lit(lamp: Lamp, main: MainAspect, distant: DistantAspect, time: f32) -> bool {
    let flash = time.rem_euclid(FLASH_PERIOD) < FLASH_PERIOD / 2.0;
    match lamp.place {
        MainRed => main == MainAspect::Stop && (SIGNALS[lamp.signal].exit || flash),
        MainUpperGreen => matches!(main, MainAspect::Reduced | MainAspect::Go),
        MainLowerGreen => main == MainAspect::Go,
        DistantYellow => {
            flash
                && matches!(
                    distant,
                    DistantAspect::ExpectStop | DistantAspect::ExpectReduced
                )
        }
        DistantGreen => {
            flash
                && matches!(
                    distant,
                    DistantAspect::ExpectReduced | DistantAspect::ExpectGo
                )
        }
    }
}

/// A mast with one or two heads, each for the signal with that index in [`SIGNALS`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mast {
    pub s: f32,
    /// Direction of the trains it applies to, +1 or -1 along `s`.
    pub dir: f32,
    pub main: Option<usize>,
    pub distant: Option<usize>,
}

/// The masts of the line. A distant signal at a main signal of its leg shares that mast.
pub fn masts() -> Vec<Mast> {
    let mut masts: Vec<Mast> = Vec::new();
    for (i, signal) in SIGNALS.iter().enumerate() {
        masts.push(Mast {
            s: signal.s,
            dir: signal.leg.dir(),
            main: Some(i),
            distant: None,
        });
    }
    for (i, signal) in SIGNALS.iter().enumerate() {
        let Some(s) = signal.distant else { continue };
        let dir = signal.leg.dir();
        if let Some(mast) = masts.iter_mut().find(|m| m.s == s && m.dir == dir) {
            mast.distant = Some(i);
        } else {
            masts.push(Mast {
                s,
                dir,
                main: None,
                distant: Some(i),
            });
        }
    }
    masts
}

fn head_height(lamps: usize) -> f32 {
    LAMP_SPACING * lamps as f32
}

impl Mast {
    /// The heads as (signal, lamps from the top, lower end above the rails).
    fn heads(&self) -> Vec<(usize, &'static [Place], f32)> {
        let both = self.main.is_some() && self.distant.is_some();
        let (main, distant) = if both {
            (UPPER_HEAD_BOTTOM, LOWER_HEAD_BOTTOM)
        } else {
            (HEAD_BOTTOM, HEAD_BOTTOM)
        };
        let main = self.main.map(|i| (i, &MAIN_HEAD[..], main));
        let distant = self.distant.map(|i| (i, &DISTANT_HEAD[..], distant));
        main.into_iter().chain(distant).collect()
    }

    /// Every lamp with its height above the rails.
    fn lamps(&self) -> Vec<(Lamp, f32)> {
        let mut lamps = Vec::new();
        for (signal, places, bottom) in self.heads() {
            let top = bottom + head_height(places.len());
            for (k, &place) in places.iter().enumerate() {
                let height = top - LAMP_SPACING * (k as f32 + 0.5);
                lamps.push((Lamp { signal, place }, height));
            }
        }
        lamps
    }

    /// Middle of the lamps above the rails, which the driver has to see.
    fn sight_height(&self) -> f32 {
        let lamps = self.lamps();
        lamps.iter().map(|(_, height)| height).sum::<f32>() / lamps.len() as f32
    }
}

/// Further than this from a mast nothing can cover it from the places of [`eyes`] (m).
const COVER_RANGE: f32 = 320.0;

/// The driver's eye at every 10 m from 50 to 300 m before a mast.
fn eyes(around: &Surroundings, spot: &Spot) -> impl Iterator<Item = Vec3> {
    (5..=30).map(|k| around.eye(spot.s - spot.dir * 10.0 * k as f32))
}

/// Where the lamps of a mast are.
fn lamp_places(around: &Surroundings, (mast, spot): &(Mast, Spot)) -> impl Iterator<Item = Vec3> {
    let view = spot.view(around.track);
    mast.lamps()
        .into_iter()
        .map(move |(_, height)| lens_transform(&view, height).translation)
}

/// Number of distances, every 10 m from 50 to 300 m, from which the driver sees a lamp of the
/// mast behind `mesh`.
fn covered(around: &Surroundings, mast: &(Mast, Spot), mesh: &MeshData) -> usize {
    let lamps: Vec<Vec3> = lamp_places(around, mast).collect();
    eyes(around, &mast.1)
        .filter(|&eye| lamps.iter().any(|&lamp| mesh.crosses(eye, lamp)))
        .count()
}

/// Whether `mesh`, which stands at `s`, hides a signal further on from some distance, wherever
/// that signal stands on the left along `s`, where all of them belong.
pub fn hides_a_signal(around: &Surroundings, s: f32, mesh: &MeshData) -> bool {
    let ahead = |m: &Mast| (0.0..COVER_RANGE).contains(&((m.s - s) * m.dir));
    masts().into_iter().filter(ahead).any(|m| {
        LATERALS.into_iter().all(|lateral| {
            let spot = Spot {
                s: m.s,
                side: -1.0,
                dir: m.dir,
                lateral,
            };
            covered(around, &(m, spot), mesh) > 0
        })
    })
}

/// The masts that have a place to stand, clear of what already stands at `taken`, and where
/// they are covered as little as possible by that, `fixed`, and by each other. In the order
/// of [`masts`].
pub fn placed_masts(around: &Surroundings, taken: &[Vec3], fixed: &MeshData) -> Vec<(Mast, Spot)> {
    let all = masts();
    let mut placed: Vec<(usize, (Mast, Spot), MeshData)> = Vec::new();
    // Those for the return leg are placed last, and so are the ones to give way.
    for dir in [1.0, -1.0] {
        for (i, &m) in all.iter().enumerate().filter(|(_, m)| m.dir == dir) {
            let fixed = fixed.near(around.track.position(m.s), COVER_RANGE);
            let near: Vec<_> = (placed.iter())
                .filter(|(_, (other, _), _)| (other.s - m.s).abs() < COVER_RANGE)
                .collect();
            let best = LATERALS
                .into_iter()
                .flat_map(|l| around.spots(m.s, dir, l, m.sight_height(), taken))
                .map(|(hidden, spot)| {
                    let mast = (m, spot);
                    let mesh = masts_data(around, &[mast]).frame;
                    let mut views = covered(around, &mast, &fixed);
                    for (_, other, other_mesh) in &near {
                        views += covered(around, &mast, other_mesh);
                        views += covered(around, other, &mesh);
                    }
                    // The hidden ones are out of six distances, the covered ones of 26. A
                    // place on the right is the last resort.
                    ((spot.side > 0.0, 4 * hidden + views), (i, mast, mesh))
                })
                .min_by_key(|(cost, _)| *cost);
            placed.extend(best.map(|(_, mast)| mast));
        }
    }
    placed.sort_by_key(|(i, ..)| *i);
    placed.into_iter().map(|(_, mast, _)| mast).collect()
}

/// Lines from the driver's eye to the heads of the given masts, from the distances of
/// [`covered`].
pub fn sight_lines(around: &Surroundings, masts: &[(Mast, Spot)]) -> Vec<(Vec3, Vec3)> {
    let mut lines = Vec::new();
    for mast in masts {
        for eye in eyes(around, &mast.1) {
            lines.push((
                eye,
                mast.1
                    .view(around.track)
                    .at(0.0, mast.0.sight_height(), 0.0),
            ));
        }
    }
    lines
}

/// The masts as one mesh per material.
#[derive(Default, Debug)]
pub struct MastsData {
    /// Poles, heads and lamp hoods.
    pub frame: MeshData,
    /// The pale edges of the heads, drawn at full brightness as if reflecting.
    pub edges: MeshData,
}

/// Hood over the upper half of a lamp, against the sun.
fn push_hood(m: &mut MeshData, view: &View, height: f32) {
    const PARTS: u32 = 6;
    const DEPTH: f32 = 0.3;
    let radius = LAMP_RADIUS + 0.03;
    for i in 0..PARTS {
        let angle = std::f32::consts::PI * (i as f32 + 0.5) / PARTS as f32;
        let out = view.right * angle.cos() + Vec3::Y * angle.sin();
        let centre = view.at(0.0, height, HEAD_DEPTH / 2.0 + DEPTH / 2.0) + out * radius;
        let half_length = radius * (std::f32::consts::PI / PARTS as f32 / 2.0).tan() + 0.01;
        m.push_oriented_box(
            centre,
            [out, view.towards.cross(out), view.towards],
            Vec3::new(0.02, half_length, DEPTH / 2.0),
        );
    }
}

fn push_mast(m: &mut MastsData, mast: &Mast, view: &View, ground: f32) {
    let axes = [view.right, Vec3::Y, view.towards];
    let mut top = 0.0_f32;
    for (_, lamps, bottom) in mast.heads() {
        let height = head_height(lamps.len());
        let half = Vec3::new(HEAD_WIDTH, height, HEAD_DEPTH) / 2.0;
        let edge = Vec3::new(EDGE, EDGE, 0.0);
        let middle = bottom + height / 2.0;
        // A dark box with a pale plate on its front, and a smaller dark plate on that.
        m.frame
            .push_oriented_box(view.at(0.0, middle, 0.0), axes, half + edge);
        let plate = |size: Vec3| Vec3::new(size.x, size.y, PLATE / 2.0);
        let front = half.z + PLATE / 2.0;
        m.edges
            .push_oriented_box(view.at(0.0, middle, front), axes, plate(half + edge));
        m.frame
            .push_oriented_box(view.at(0.0, middle, front + PLATE), axes, plate(half));
        top = top.max(bottom + height);
    }
    for (_, height) in mast.lamps() {
        push_hood(&mut m.frame, view, height);
    }
    m.frame.fill_color(srgb(0.03, 0.03, 0.035));
    // Behind the heads.
    let back = -HEAD_DEPTH / 2.0 - 0.1;
    let foot = view.at(0.0, 0.0, back);
    m.frame.push_beam(
        Vec3::new(foot.x, ground - 0.5, foot.z),
        view.at(0.0, top, back),
        0.2,
        0.2,
    );
    m.frame.fill_color(srgb(0.45, 0.46, 0.48));
}

pub fn masts_data(around: &Surroundings, masts: &[(Mast, Spot)]) -> MastsData {
    let mut m = MastsData::default();
    for (mast, spot) in masts {
        let view = spot.view(around.track);
        let ground = around.terrain.height_at(view.origin.x, view.origin.z);
        push_mast(&mut m, mast, &view, ground);
    }
    m
}

/// Lens of a lamp around the origin, facing +Z.
fn lens_data() -> MeshData {
    let mut m = MeshData::default();
    m.push_cylinder(Vec3::ZERO, Vec3::Z, LAMP_RADIUS, 0.06, 24);
    m
}

/// Where the lens of a lamp at `height` above the rails goes.
fn lens_transform(view: &View, height: f32) -> Transform {
    let front = HEAD_DEPTH / 2.0 + 2.0 * PLATE + 0.02;
    Transform::from_translation(view.at(0.0, height, front)).looking_to(-view.towards, Vec3::Y)
}

/// What the lamps are made of when dark and when lit.
#[derive(Resource)]
pub struct LampMaterials {
    dark: Handle<StandardMaterial>,
    red: Handle<StandardMaterial>,
    yellow: Handle<StandardMaterial>,
    green: Handle<StandardMaterial>,
}

impl LampMaterials {
    fn new(commands: &mut Commands, materials: &mut Assets<StandardMaterial>) -> Self {
        // Not much above 1, as the tone mapping bleaches brighter colours.
        let mut glow =
            |r: f32, g: f32, b: f32| beacon(commands, materials, LinearRgba::rgb(r, g, b));
        Self {
            red: glow(1.1, 0.0, 0.0),
            yellow: glow(1.5, 0.75, 0.0),
            green: glow(0.0, 1.1, 0.2),
            dark: materials.add(StandardMaterial {
                base_color: Color::srgb(0.09, 0.09, 0.10),
                perceptual_roughness: 0.6,
                ..default()
            }),
        }
    }

    fn of(&self, place: Place, lit: bool) -> &Handle<StandardMaterial> {
        match place {
            _ if !lit => &self.dark,
            MainRed => &self.red,
            DistantYellow => &self.yellow,
            MainUpperGreen | MainLowerGreen | DistantGreen => &self.green,
        }
    }
}

/// Spawns the lamps of the given masts, dark until [`light_lamps`] runs.
pub fn spawn_lamps(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    around: &Surroundings,
    masts: &[(Mast, Spot)],
) {
    let lens = meshes.add(lens_data().into_mesh());
    let lamp_materials = LampMaterials::new(commands, materials);
    for (mast, spot) in masts {
        let view = spot.view(around.track);
        for (lamp, height) in mast.lamps() {
            commands.spawn((
                lamp,
                Mesh3d(lens.clone()),
                MeshMaterial3d(lamp_materials.dark.clone()),
                lens_transform(&view, height),
            ));
        }
    }
    commands.insert_resource(lamp_materials);
}

/// Makes every signal show these aspects, with flashing lamps held lit; for screenshots.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct ForcedAspect {
    pub main: MainAspect,
    pub distant: DistantAspect,
}

/// Lights the lamps as the signals say. Without [`Signals`] they stay dark, and without
/// signal masts, as on the demo loop, there is nothing to do.
pub fn light_lamps(
    time: Res<Time>,
    signals: Option<Res<Signals>>,
    forced: Option<Res<ForcedAspect>>,
    materials: Option<Res<LampMaterials>>,
    mut lamps: Query<(&Lamp, &mut MeshMaterial3d<StandardMaterial>)>,
) {
    let Some(materials) = materials else { return };
    for (&lamp, mut material) in &mut lamps {
        let i = lamp.signal;
        let lit = match (&forced, &signals) {
            (Some(f), _) => is_lit(lamp, f.main, f.distant, 0.0),
            (None, Some(s)) => is_lit(lamp, s.main[i], s.distant[i], time.elapsed_secs()),
            (None, None) => false,
        };
        // Only a real change may mark the component as changed: that costs a new draw setup.
        let wanted = materials.of(lamp.place, lit);
        if material.0 != *wanted {
            material.0 = wanted.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gradient_posts::post_points;
    use crate::lineside::SPACING;
    use crate::lineside::test_util::{assert_well_placed, with_real};
    use crate::mesh_data::test_util::assert_valid;
    use crate::route::Route;
    use crate::scenery::place_lineside;
    use crate::service::{Leg, Section, Service};
    use crate::speed_boards::{board_points, placed_boards};
    use crate::train::train_length;
    use std::time::Duration;

    #[test]
    fn every_signal_has_its_heads_on_a_mast_for_its_leg() {
        let masts = masts();
        // 34 main signals; 32 distant ones, of which five share a mast.
        assert_eq!(masts.len(), 61);
        for (i, signal) in SIGNALS.iter().enumerate() {
            let main: Vec<_> = masts.iter().filter(|m| m.main == Some(i)).collect();
            assert_eq!(main.len(), 1);
            assert_eq!((main[0].s, main[0].dir), (signal.s, signal.leg.dir()));
            let distant: Vec<_> = masts.iter().filter(|m| m.distant == Some(i)).collect();
            assert_eq!(distant.len(), usize::from(signal.distant.is_some()));
            for m in distant {
                assert_eq!((Some(m.s), m.dir), (signal.distant, signal.leg.dir()));
            }
        }
        let shared: Vec<_> = masts
            .iter()
            .filter(|m| m.main.is_some() && m.distant.is_some())
            .collect();
        let places: Vec<_> = shared.iter().map(|m| (m.s, m.dir)).collect();
        let (out, back) = (Leg::Outbound.dir(), Leg::Return.dir());
        // At Sandnes, before and at Skeiane, and at Paradis.
        let want = [
            (14_810.0, out),
            (16_900.0, out),
            (16_420.0, back),
            (15_180.0, back),
            (1215.0, back),
        ];
        assert_eq!(places, want);
        // The distant head hangs below the main one.
        for mast in shared {
            let lamps = mast.lamps();
            assert_eq!(lamps.len(), 5);
            for w in lamps.windows(2) {
                assert!(w[0].1 - w[1].1 > 2.0 * LAMP_RADIUS, "{w:?}");
            }
            assert_eq!(lamps[4].0.place, DistantGreen);
        }
    }

    /// Where posts and boards stand, their mesh, and the masts placed around them.
    fn place_all(around: &Surroundings, route: &Route) -> (Vec<Vec3>, MeshData, Vec<(Mast, Spot)>) {
        let posts = around.placed_posts();
        let mut taken = post_points(around.track, &posts);
        let boards = placed_boards(around, &route.speed_limits, &taken);
        taken.extend(board_points(around.track, &boards));
        let placed = place_lineside(around, route);
        let mut fixed = placed.posts.frame;
        fixed.append(placed.boards.frame);
        (taken, fixed, placed.masts)
    }

    #[test]
    fn real_masts_stand_free_and_face_their_driver() {
        with_real(|around, route| {
            let (taken, _, placed) = place_all(around, route);
            assert_eq!(placed.len(), masts().len());
            for (mast, spot) in &placed {
                let m = masts_data(around, &[(*mast, *spot)]);
                assert_valid(&m.frame, "mast frame");
                assert_valid(&m.edges, "mast edges");
                assert_eq!(m.frame.colors.len(), m.frame.positions.len());
                assert_well_placed(around, spot, mast.s, &[&m.frame, &m.edges]);

                let view = spot.view(around.track);
                let foot = view.origin.xz();
                assert!(taken.iter().all(|p| p.xz().distance(foot) >= SPACING));
                let lens = lens_transform(&view, HEAD_BOTTOM);
                let forward = around.track.tangent(spot.s) * mast.dir;
                assert!((lens.rotation * Vec3::Z).dot(forward) < -0.99, "{mast:?}");
                assert!((lens.translation - view.origin).dot(forward) < 0.0);
            }
        });
    }

    /// Distances of [`SIGHT`] from which a mast is hidden by trees, a hill or the corner of a
    /// house, by nominal place. All others are seen from every distance.
    const HIDDEN: [(f32, &[f32]); 6] = [
        (620.0, &[200.0, 250.0, 300.0]),
        (3520.0, &[300.0]),
        (2015.0, &[300.0]),
        // Behind the corner of a house.
        (9280.0, &[300.0]),
        // Behind trees or a bank.
        (25_820.0, &[300.0]),
        (28_300.0, &[300.0]),
    ];
    const SIGHT: [f32; 6] = [50.0, 100.0, 150.0, 200.0, 250.0, 300.0];

    #[test]
    fn real_signals_are_seen_from_afar() {
        with_real(|around, route| {
            let (_, fixed, placed) = place_all(around, route);
            for (i, (mast, spot)) in placed.iter().enumerate() {
                assert_eq!(spot.side, -1.0, "not on the left: {spot:?}");
                let view = spot.view(around.track);
                let target = view.at(0.0, mast.sight_height(), 0.0);
                let mut others = fixed.clone();
                let rest = [&placed[..i], &placed[i + 1..]].concat();
                others.append(masts_data(around, &rest).frame);
                let hidden: Vec<f32> = SIGHT
                    .into_iter()
                    .filter(|d| {
                        let s = spot.s - spot.dir * d;
                        around.hidden_from(&[s], target) > 0
                            || others.crosses(around.eye(s), target)
                    })
                    .collect();
                let known = HIDDEN
                    .iter()
                    .find(|(s, _)| *s == mast.s)
                    .map_or(&[][..], |(_, d)| d);
                assert!(
                    hidden.len() <= known.len(),
                    "{mast:?} {spot:?}: hidden from {hidden:?}, not {known:?}"
                );
            }
        });
    }

    #[test]
    fn real_signals_are_not_hidden_by_posts_boards_or_each_other() {
        with_real(|around, route| {
            let (_, fixed, masts) = place_all(around, route);
            for (i, (mast, spot)) in masts.iter().enumerate() {
                let others = [&masts[..i], &masts[i + 1..]].concat();
                let other = masts_data(around, &others).frame;
                let view = spot.view(around.track);
                // Another mast may slide past in front, but not stay there.
                for (lamp, height) in mast.lamps() {
                    let target = lens_transform(&view, height).translation;
                    let hidden: Vec<f32> = (4..=60)
                        .map(|k| 5.0 * k as f32)
                        .filter(|d| {
                            let from = spot.s - spot.dir * d;
                            let eye = around.eye(from);
                            around.hidden_from(&[from], target) == 0
                                && (fixed.crosses(eye, target) || other.crosses(eye, target))
                        })
                        .collect();
                    assert!(hidden.len() <= 5, "{lamp:?} hidden at {hidden:?} m");
                }
            }
        });
    }

    #[test]
    fn a_departure_signal_is_seen_from_the_stop_before_it() {
        with_real(|around, route| {
            let (_, fixed, placed) = place_all(around, route);
            for leg in [Leg::Outbound, Leg::Return] {
                let stops = Service::new(route, Section::Full, leg).unwrap().stops;
                // The last stop is where the leg ends.
                for stop in &stops[..stops.len() - 1] {
                    let front = match leg {
                        Leg::Outbound => stop.head_s,
                        Leg::Return => stop.head_s - train_length(),
                    };
                    let ahead = |(m, _): &&(Mast, Spot)| {
                        m.main.is_some() && m.dir == leg.dir() && (m.s - front) * m.dir > 0.0
                    };
                    let next = (placed.iter().filter(ahead))
                        .min_by(|a, b| (a.0.s - front).abs().total_cmp(&(b.0.s - front).abs()))
                        .unwrap();
                    let view = next.1.view(around.track);
                    for (lamp, height) in next.0.lamps() {
                        let target = lens_transform(&view, height).translation;
                        let hidden = fixed.crosses(around.eye(front), target);
                        assert!(!hidden, "{lamp:?} from {}", stop.name);
                    }
                }
            }
        });
    }

    /// Lit lamps as "main distant", each lamp by its colour from the top.
    fn shown(signal: usize, main: MainAspect, distant: DistantAspect, time: f32) -> String {
        let head = |places: &[Place]| -> String {
            let lit = |&place: &Place| is_lit(Lamp { signal, place }, main, distant, time);
            let name = |place: &Place| match place {
                MainRed => 'r',
                DistantYellow => 'y',
                _ => 'g',
            };
            places.iter().filter(|p| lit(p)).map(name).collect()
        };
        format!("{} {}", head(&MAIN_HEAD), head(&DISTANT_HEAD))
    }

    #[test]
    fn lamps_show_the_aspects() {
        use {DistantAspect as D, MainAspect as M};
        let exit = SIGNALS.iter().position(|s| s.exit).unwrap();
        let block = SIGNALS.iter().position(|s| !s.exit).unwrap();
        // While flashing lamps are lit, and half a period later.
        for t in [0.1, 0.4, 1.2, 100.3] {
            let off = t + FLASH_PERIOD / 2.0;
            let both = |signal, main, distant| {
                (
                    shown(signal, main, distant, t),
                    shown(signal, main, distant, off),
                )
            };
            let is = |a: &str, b: &str| (a.to_string(), b.to_string());
            assert_eq!(both(exit, M::Stop, D::Dark), is("r ", "r "));
            assert_eq!(both(block, M::Stop, D::Dark), is("r ", " "));
            assert_eq!(both(block, M::Reduced, D::Dark), is("g ", "g "));
            assert_eq!(both(block, M::Go, D::Dark), is("gg ", "gg "));
            assert_eq!(both(block, M::Dark, D::Dark), is(" ", " "));
            assert_eq!(both(block, M::Dark, D::ExpectStop), is(" y", " "));
            assert_eq!(both(block, M::Dark, D::ExpectReduced), is(" yg", " "));
            assert_eq!(both(block, M::Dark, D::ExpectGo), is(" g", " "));
        }
    }

    #[derive(Resource, Default)]
    struct Touched(usize);

    fn count_touched(
        mut touched: ResMut<Touched>,
        lamps: Query<(), Changed<MeshMaterial3d<StandardMaterial>>>,
    ) {
        touched.0 = lamps.iter().count();
    }

    /// A world with every lamp but no signals yet.
    fn lamp_app() -> App {
        let mut app = App::new();
        let mut materials = Assets::<StandardMaterial>::default();
        let lamp_materials = LampMaterials::new(&mut app.world_mut().commands(), &mut materials);
        app.world_mut().flush();
        for (lamp, _) in masts().iter().flat_map(Mast::lamps) {
            let dark = MeshMaterial3d(lamp_materials.dark.clone());
            app.world_mut().spawn((lamp, dark));
        }
        app.insert_resource(lamp_materials)
            .init_resource::<Time>()
            .init_resource::<Touched>()
            .add_systems(Update, (light_lamps, count_touched).chain());
        app.update();
        app
    }

    fn step(app: &mut App, seconds: f32) -> usize {
        let mut time = app.world_mut().resource_mut::<Time>();
        time.advance_by(Duration::from_secs_f32(seconds));
        app.update();
        app.world().resource::<Touched>().0
    }

    #[test]
    fn lamps_change_only_when_the_signals_do() {
        let mut app = lamp_app();
        assert_eq!(step(&mut app, 0.1), 0, "no signals: dark");
        app.init_resource::<Signals>();
        assert_eq!(step(&mut app, 0.1), 0, "default signals: dark");

        let exit = SIGNALS.iter().position(|s| s.exit).unwrap();
        app.world_mut().resource_mut::<Signals>().main[exit] = MainAspect::Go;
        assert_eq!(step(&mut app, 0.1), 2);
        assert_eq!(step(&mut app, 0.1), 0);
        // One lamp flashes: it is lit at 1.05 s, then goes out and on again within a second.
        app.world_mut().resource_mut::<Signals>().distant[1] = DistantAspect::ExpectGo;
        assert_eq!(step(&mut app, 0.65), 1);
        let changes: usize = (0..10).map(|_| step(&mut app, 0.1)).sum();
        assert_eq!(changes, 2);

        app.insert_resource(ForcedAspect {
            main: MainAspect::Dark,
            distant: DistantAspect::Dark,
        });
        step(&mut app, 0.1);
        assert_eq!(step(&mut app, 0.5), 0, "forced aspects do not flash");
    }

    #[test]
    fn nothing_happens_without_masts() {
        let mut app = App::new();
        app.init_resource::<Time>()
            .init_resource::<Signals>()
            .add_systems(Update, light_lamps);
        app.update();
    }

    #[test]
    fn lens_faces_the_driver() {
        assert_valid(&lens_data(), "lens");
        let (lo, hi) = lens_data().bounds();
        assert!((hi.x - LAMP_RADIUS).abs() < 0.01 && hi.z - lo.z < 0.1);
        // Lamps fit in the head without touching.
        const { assert!(2.0 * LAMP_RADIUS < HEAD_WIDTH && 2.0 * LAMP_RADIUS < LAMP_SPACING) };
    }
}
