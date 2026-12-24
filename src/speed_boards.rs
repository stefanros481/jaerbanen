//! Speed boards: yellow triangles with the new limit in tens of km/h, and a small 5 after it
//! for a limit such as 85. Point up is a higher limit, which starts at the board; point down
//! warns of a lower one, whose start is marked by a blank triangle. Larger than real ones, to
//! be read in time on a small screen.

use bevy::prelude::*;

use crate::lineside::{Spot, Surroundings, View};
use crate::mesh_data::MeshData;
use crate::route::SpeedLimit;
use crate::scenery::srgb;
use crate::track::Track;

/// The warning of a lower limit stands where slowing down this gently is enough (m/s^2), but
/// never closer than this (m).
const WARNING_DECEL: f32 = 0.5;
const WARNING_DISTANCE: f32 = 487.0;

/// Distance of the pole from the centreline (m).
const LATERAL: f32 = 4.5;
/// Distance between the poles of two boards at the same change of limit (m). Closer than
/// this, the outer one would cover the signal at 640 m.
const SIDE_BY_SIDE: f32 = 5.0;
/// Lowest part of the triangle above the rails (m).
const BOTTOM: f32 = 2.2;
/// Side of the triangle (m).
const SIDE: f32 = 2.9;
/// Width of the black edge (m).
const EDGE: f32 = 0.15;
/// Thickness of each layer: back, edge, face and digits (m).
const LAYER: f32 = 0.03;

pub const DIGIT_HEIGHT: f32 = 0.95;
const DIGIT_WIDTH: f32 = 0.5;
const STROKE: f32 = 0.16;
/// Size of the 5 for half of ten km/h, next to the other digits, and of its strokes.
const FIVE_SCALE: f32 = 0.55;
const FIVE_STROKE: f32 = 0.75;
/// Space between two digits (m).
const DIGIT_GAP: f32 = 0.15;
/// Distance of the middle of the digits from the horizontal edge of the triangle (m).
const DIGIT_LINE: f32 = 0.68;

/// Linear RGBA. Brighter than white paper, as the tone mapping would turn plain yellow ochre.
const YELLOW: [f32; 4] = [1.7, 1.0, 0.01, 1.0];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BoardKind {
    /// Point up: this limit (km/h) applies from here.
    Higher(f32),
    /// Point down: this limit (km/h) applies further on.
    LowerAhead(f32),
    /// Blank, point down: the lower limit starts here.
    LowerStarts,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Board {
    pub s: f32,
    /// Direction of the trains it applies to, +1 or -1 along `s`.
    pub dir: f32,
    pub kind: BoardKind,
}

/// How far ahead of a limit of `to` its warning stands, where it was `from` (km/h).
fn warning_distance(from: f32, to: f32) -> f32 {
    let slowing = (from * from - to * to) / (3.6 * 3.6) / (2.0 * WARNING_DECEL);
    slowing.max(WARNING_DISTANCE)
}

/// The boards for the given limits, which are in order of `s`, in both directions.
pub fn speed_boards(limits: &[SpeedLimit]) -> Vec<Board> {
    let mut boards = Vec::new();
    for w in limits.windows(2) {
        let change = w[1].s0;
        for (dir, from, to) in [(1.0, w[0].kmh, w[1].kmh), (-1.0, w[1].kmh, w[0].kmh)] {
            let mut push = |s: f32, kind| boards.push(Board { s, dir, kind });
            if to > from {
                push(change, BoardKind::Higher(to));
            } else if to < from {
                let ahead = warning_distance(from, to);
                push(change - dir * ahead, BoardKind::LowerAhead(to));
                push(change, BoardKind::LowerStarts);
            }
        }
    }
    boards
}

/// The boards that have a place to stand, clear of what already stands at `taken`.
pub fn placed_boards(
    around: &Surroundings,
    limits: &[SpeedLimit],
    taken: &[Vec3],
) -> Vec<(Board, Spot)> {
    let on_line = |b: &Board| (0.0..around.track.length()).contains(&b.s);
    let height = BOTTOM + SIDE / 2.0;
    let mut placed: Vec<(Board, Spot)> = Vec::new();
    for b in speed_boards(limits).into_iter().filter(on_line) {
        // A change of limit has a board for each direction: they stand side by side, as
        // one behind the other could not be seen.
        let shared = placed.iter().any(|(other, _)| other.s == b.s);
        let lateral = if shared {
            LATERAL + SIDE_BY_SIDE
        } else {
            LATERAL
        };
        let spot = around.best_spot(b.s, b.dir, lateral, height, taken);
        placed.extend(spot.map(|spot| (b, spot)));
    }
    placed
}

/// Where the given boards stand.
pub fn board_points(track: &Track, boards: &[(Board, Spot)]) -> Vec<Vec3> {
    boards
        .iter()
        .map(|(_, spot)| spot.view(track).origin)
        .collect()
}

/// Strokes of a digit as lines between points in a unit square, y up.
fn strokes(digit: u32) -> &'static [&'static [(f32, f32)]] {
    const BOX: &[(f32, f32)] = &[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (0.0, 0.0)];
    match digit {
        0 => &[BOX],
        1 => &[&[(0.5, 0.0), (0.5, 1.0), (0.0, 0.75)]],
        2 => &[&[(0.0, 1.0), (1.0, 1.0), (1.0, 0.5), (0.0, 0.0), (1.0, 0.0)]],
        3 => &[
            &[(0.0, 1.0), (1.0, 1.0), (1.0, 0.0), (0.0, 0.0)],
            &[(0.3, 0.5), (1.0, 0.5)],
        ],
        4 => &[&[(0.75, 0.0), (0.75, 1.0), (0.0, 0.35), (1.0, 0.35)]],
        5 => &[&[
            (1.0, 1.0),
            (0.0, 1.0),
            (0.0, 0.5),
            (1.0, 0.5),
            (1.0, 0.0),
            (0.0, 0.0),
        ]],
        6 => &[&[
            (1.0, 1.0),
            (0.0, 1.0),
            (0.0, 0.0),
            (1.0, 0.0),
            (1.0, 0.5),
            (0.0, 0.5),
        ]],
        7 => &[&[(0.0, 1.0), (1.0, 1.0), (0.35, 0.0)]],
        8 => &[BOX, &[(0.0, 0.5), (1.0, 0.5)]],
        _ => &[&[
            (0.0, 0.0),
            (1.0, 0.0),
            (1.0, 1.0),
            (0.0, 1.0),
            (0.0, 0.5),
            (1.0, 0.5),
        ]],
    }
}

/// Adds `number` with its middle at `centre` (right, up) and its front at `front`.
pub fn push_number(m: &mut MeshData, view: &View, number: u32, centre: Vec2, front: f32) {
    let digits: Vec<u32> = number
        .to_string()
        .chars()
        .filter_map(|c| c.to_digit(10))
        .collect();
    let mut left = centre.x - number_width(&digits) / 2.0;
    for d in &digits {
        let corner = Vec2::new(left, centre.y - DIGIT_HEIGHT / 2.0);
        let size = Vec2::new(digit_width(*d), DIGIT_HEIGHT);
        push_digit(m, view, *d, corner, size, STROKE, front);
        left += digit_width(*d) + DIGIT_GAP;
    }
}

fn digit_width(digit: u32) -> f32 {
    if digit == 1 {
        DIGIT_WIDTH * 0.6
    } else {
        DIGIT_WIDTH
    }
}

fn number_width(digits: &[u32]) -> f32 {
    digits.iter().map(|d| digit_width(*d)).sum::<f32>() + DIGIT_GAP * (digits.len() - 1) as f32
}

/// Adds one digit with its lower left corner at `corner`.
fn push_digit(
    m: &mut MeshData,
    view: &View,
    digit: u32,
    corner: Vec2,
    size: Vec2,
    stroke: f32,
    front: f32,
) {
    // The lines run along the middle of the strokes.
    let (corner, size) = (corner + stroke / 2.0, size - stroke);
    for line in strokes(digit) {
        for ends in line.windows(2) {
            let at = |(x, y): (f32, f32)| corner + Vec2::new(x, y) * size;
            let (a, b) = (at(ends[0]), at(ends[1]));
            let along = (b - a).normalize();
            // Lengthened so that the strokes close the corner between them; less for
            // slanted ones, whose corners would otherwise stick out.
            let half = a.distance(b) / 2.0
                + stroke / 2.0 * if along.x * along.y == 0.0 { 1.0 } else { 0.4 };
            let mid = (a + b) / 2.0;
            let u = view.right * along.x + Vec3::Y * along.y;
            m.push_oriented_box(
                view.at(mid.x, mid.y, front - LAYER / 2.0),
                [u, view.towards.cross(u), view.towards],
                Vec3::new(half, stroke / 2.0, LAYER / 2.0),
            );
        }
    }
}

/// Adds a limit (km/h) in tens, with the small 5 at the wide side of the triangle, where
/// there is room for it.
fn push_limit(m: &mut MeshData, view: &View, kmh: f32, point_up: bool, line: f32, front: f32) {
    let fives = (kmh / 5.0).round() as u32;
    let tens = fives / 2;
    if fives.is_multiple_of(2) {
        push_number(m, view, tens, Vec2::new(0.0, line), front);
        return;
    }
    let five = Vec2::new(DIGIT_WIDTH, DIGIT_HEIGHT) * FIVE_SCALE;
    let digits: Vec<u32> = if tens < 10 {
        vec![tens]
    } else {
        vec![tens / 10, tens % 10]
    };
    let width = number_width(&digits);
    let gap = DIGIT_GAP / 2.0;
    let left = -(width + gap + five.x) / 2.0;
    push_number(m, view, tens, Vec2::new(left + width / 2.0, line), front);
    let bottom = line - DIGIT_HEIGHT / 2.0 + if point_up { 0.0 } else { DIGIT_HEIGHT - five.y };
    let corner = Vec2::new(left + width + gap, bottom);
    push_digit(m, view, 5, corner, five, STROKE * FIVE_STROKE, front);
}

/// Corners of the triangle around its middle, `inset` in from the edge.
fn triangle(point_up: bool, inset: f32) -> [Vec2; 3] {
    let up = if point_up { 1.0 } else { -1.0 };
    // Radius of the inscribed circle; the corners are twice as far out.
    let r = SIDE / 12f32.sqrt() - inset;
    let half = r * 3f32.sqrt();
    [
        Vec2::new(-half, -r * up),
        Vec2::new(half, -r * up),
        Vec2::new(0.0, 2.0 * r * up),
    ]
}

/// The boards as one mesh per material.
#[derive(Default, Debug)]
pub struct BoardsData {
    /// Poles and the grey backs.
    pub frame: MeshData,
    /// The fronts, drawn at full brightness as if reflecting, like the gradient posts.
    pub faces: MeshData,
}

fn push_board(m: &mut BoardsData, kind: BoardKind, view: &View, ground: f32) {
    let point_up = matches!(kind, BoardKind::Higher(_));
    let r = SIDE / 12f32.sqrt();
    let middle = BOTTOM + if point_up { r } else { 2.0 * r };
    let layer = |m: &mut MeshData, inset: f32, back: f32, colour| {
        let profile = triangle(point_up, inset).map(|p| p + Vec2::Y * middle);
        // The prism is built around the world origin, so it is moved afterwards.
        let start = m.positions.len();
        m.push_prism(
            &profile,
            view.right,
            Vec3::Y,
            view.towards,
            back,
            back + LAYER,
        );
        for p in &mut m.positions[start..] {
            *p = (Vec3::from_array(*p) + view.origin).to_array();
        }
        m.fill_color(colour);
    };
    let black = srgb(0.02, 0.02, 0.02);
    layer(&mut m.frame, 0.0, 0.0, srgb(0.35, 0.35, 0.37));
    layer(&mut m.faces, 0.0, LAYER, black);
    layer(&mut m.faces, EDGE, 2.0 * LAYER, YELLOW);
    if let BoardKind::Higher(kmh) | BoardKind::LowerAhead(kmh) = kind {
        let line = if point_up {
            middle - r + DIGIT_LINE
        } else {
            middle + r - DIGIT_LINE
        };
        push_limit(&mut m.faces, view, kmh, point_up, line, 4.0 * LAYER);
        m.faces.fill_color(black);
    }
    let pole = view.at(0.0, 0.0, -0.06);
    m.frame.push_beam(
        Vec3::new(pole.x, ground - 0.5, pole.z),
        view.at(0.0, middle, -0.06),
        0.12,
        0.12,
    );
    m.frame.fill_color(srgb(0.35, 0.35, 0.37));
}

pub fn boards_data(around: &Surroundings, boards: &[(Board, Spot)]) -> BoardsData {
    let mut m = BoardsData::default();
    for (board, spot) in boards {
        let view = spot.view(around.track);
        let ground = around.terrain.height_at(view.origin.x, view.origin.z);
        push_board(&mut m, board.kind, &view, ground);
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gradient_posts::post_points;
    use crate::lineside::SPACING;
    use crate::lineside::test_util::{assert_well_placed, with_real};
    use crate::mesh_data::test_util::assert_valid;

    /// Seen by a driver looking along -Z.
    const VIEW: View = View {
        origin: Vec3::ZERO,
        right: Vec3::X,
        towards: Vec3::Z,
    };

    fn limits(kmh: &[f32]) -> Vec<SpeedLimit> {
        let limit = |(i, &kmh): (usize, &f32)| SpeedLimit {
            s0: i as f32 * 1000.0,
            s1: (i + 1) as f32 * 1000.0,
            kmh,
        };
        kmh.iter().enumerate().map(limit).collect()
    }

    #[test]
    fn boards_follow_from_the_limits() {
        use BoardKind::*;
        let board = |s, dir, kind| Board { s, dir, kind };
        assert_eq!(
            speed_boards(&limits(&[40.0, 100.0, 70.0])),
            [
                board(1000.0, 1.0, Higher(100.0)),
                board(
                    1000.0 + warning_distance(100.0, 40.0),
                    -1.0,
                    LowerAhead(40.0)
                ),
                board(1000.0, -1.0, LowerStarts),
                board(2000.0 - WARNING_DISTANCE, 1.0, LowerAhead(70.0)),
                board(2000.0, 1.0, LowerStarts),
                board(2000.0, -1.0, Higher(100.0)),
            ]
        );
        assert!(speed_boards(&limits(&[80.0, 80.0])).is_empty());
        assert!(speed_boards(&[]).is_empty());
    }

    #[test]
    fn real_boards_stand_free_and_apart() {
        use BoardKind::*;
        with_real(|around, route| {
            let taken = post_points(around.track, &around.placed_posts());
            let boards = placed_boards(around, &route.speed_limits, &taken);
            let kinds: Vec<_> = boards.iter().map(|(b, _)| b.kind).collect();
            assert_eq!(
                kinds,
                [
                    Higher(100.0),
                    LowerAhead(40.0),
                    LowerStarts,
                    Higher(130.0),
                    LowerAhead(100.0),
                    LowerStarts,
                    LowerAhead(115.0),
                    LowerStarts,
                    Higher(130.0),
                    Higher(130.0),
                    LowerAhead(115.0),
                    LowerStarts,
                    LowerAhead(100.0),
                    LowerStarts,
                    Higher(130.0),
                    Higher(125.0),
                    LowerAhead(100.0),
                    LowerStarts,
                    LowerAhead(85.0),
                    LowerStarts,
                    Higher(125.0),
                ]
            );
            // 40 km/h into Stavanger, from 100.
            assert!((boards[1].0.s - 1161.0).abs() < 5.0);
            let points = board_points(around.track, &boards);
            for (i, p) in points.iter().enumerate() {
                assert!(points[..i].iter().all(|q| p.distance(*q) >= SPACING - 0.01));
            }
            for (board, spot) in &boards {
                let m = boards_data(around, &[(*board, *spot)]);
                assert_valid(&m.frame, "board frame");
                assert_valid(&m.faces, "board faces");
                assert_eq!(m.frame.colors.len(), m.frame.positions.len());
                assert_eq!(m.faces.colors.len(), m.faces.positions.len());
                assert_well_placed(around, spot, board.s, &[&m.frame, &m.faces]);
                // Beyond the second track there is room on the right too.
                let left = spot.side == -1.0 || spot.s > 15_600.0;
                assert!(left, "not on the left: {spot:?}");
                let foot = spot.view(around.track).origin;
                assert!(taken.iter().all(|p| p.xz().distance(foot.xz()) >= SPACING));
                // The face is on the driver's side of the back.
                let middle = |m: &MeshData| {
                    let sum: Vec3 = m.positions.iter().map(|p| Vec3::from_array(*p)).sum();
                    sum / m.positions.len() as f32
                };
                let forward = around.track.tangent(spot.s) * board.dir;
                assert!((middle(&m.faces) - foot).dot(forward) < 0.0, "{board:?}");
            }
        });
    }

    #[test]
    fn triangles_point_the_right_way() {
        for (kind, up) in [
            (BoardKind::Higher(100.0), true),
            (BoardKind::LowerAhead(40.0), false),
            (BoardKind::LowerStarts, false),
        ] {
            let mut m = BoardsData::default();
            push_board(&mut m, kind, &VIEW, 0.0);
            let (lo, hi) = m.faces.bounds();
            assert!((hi.x - lo.x - SIDE).abs() < 1e-3 && (lo.y - BOTTOM).abs() < 1e-3);
            assert!((hi.y - lo.y - SIDE * 3f32.sqrt() / 2.0).abs() < 1e-3);
            // Only the point is in the middle.
            let tip = if up { hi.y } else { lo.y };
            for p in m
                .faces
                .positions
                .iter()
                .filter(|p| (p[1] - tip).abs() < 0.01)
            {
                assert!(p[0].abs() < 0.01, "{kind:?}: {p:?}");
            }
        }
    }

    #[test]
    fn numbers_fit_inside_the_edge() {
        // Every limit there can be, on both kinds of board.
        for (i, up) in (4..=27).flat_map(|i| [(i, true), (i, false)]) {
            let number = 5.0 * i as f32;
            let mut m = MeshData::default();
            let r = SIDE / 12f32.sqrt();
            let line = if up { DIGIT_LINE - r } else { r - DIGIT_LINE };
            push_limit(&mut m, &VIEW, number, up, line, 0.0);
            assert_valid(&m, "number");
            let (lo, hi) = m.bounds();
            assert!(hi.y - lo.y > 0.9 * DIGIT_HEIGHT, "{number}: {lo} {hi}");
            assert!((lo.x + hi.x).abs() < 0.1, "{number} off centre: {lo} {hi}");
            for p in &m.positions {
                // Distance to the slanted edges and to the horizontal one.
                let y = if up { p[1] } else { -p[1] };
                let slanted = r - (p[0].abs() * 3f32.sqrt() / 2.0 + y / 2.0);
                let gap = slanted.min(y + r);
                assert!(gap > EDGE + 0.02, "{number}: {gap} m at {p:?}");
            }
        }
    }

    #[test]
    fn every_digit_has_its_own_shape() {
        let shapes: Vec<_> = (0..10).map(strokes).collect();
        for (i, a) in shapes.iter().enumerate() {
            assert!(shapes[..i].iter().all(|b| a != b), "{i}");
            for (x, y) in a.iter().flat_map(|l| l.iter()) {
                assert!((0.0..=1.0).contains(x) && (0.0..=1.0).contains(y));
            }
        }
    }
}
