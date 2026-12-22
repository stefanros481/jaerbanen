//! An index of the map features by place, so that looking around a point does not go through
//! everything on the map.

use std::collections::HashMap;

use bevy::prelude::*;

use crate::route::{Building, Features, Road};

/// Side of the square cells (m).
const CELL: f32 = 32.0;

/// Numbers of things by the cells that their bounding boxes touch.
#[derive(Debug, Default)]
struct Cells(HashMap<(i32, i32), Vec<u32>>);

fn cells(lo: Vec2, hi: Vec2) -> impl Iterator<Item = (i32, i32)> {
    let cell = |v: f32| (v / CELL).floor() as i32;
    let rows = cell(lo.y)..=cell(hi.y);
    (cell(lo.x)..=cell(hi.x)).flat_map(move |x| rows.clone().map(move |z| (x, z)))
}

impl Cells {
    fn add(&mut self, i: usize, lo: Vec2, hi: Vec2) {
        for key in cells(lo, hi) {
            let list = self.0.entry(key).or_default();
            // The pieces of one thing come one after the other.
            if list.last() != Some(&(i as u32)) {
                list.push(i as u32);
            }
        }
    }

    /// Everything that may reach within `r` of `p`, in order and once each.
    fn around(&self, p: Vec2, r: f32) -> Vec<usize> {
        let mut found: Vec<usize> = cells(p - r, p + r)
            .filter_map(|key| self.0.get(&key))
            .flatten()
            .map(|&i| i as usize)
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    }
}

/// The features with their index. The lists that it gives may hold a few things that are
/// further away than asked for, but none are missing, and they are in the order of the map.
#[derive(Debug)]
pub struct Nearby<'a> {
    pub features: &'a Features,
    trees: Cells,
    roads: Cells,
    buildings: Cells,
}

impl<'a> Nearby<'a> {
    pub fn new(features: &'a Features) -> Self {
        let (mut trees, mut roads, mut buildings) =
            (Cells::default(), Cells::default(), Cells::default());
        for (i, t) in features.trees.iter().enumerate() {
            let at = Vec2::new(t[0], t[1]);
            trees.add(i, at, at);
        }
        for (i, r) in features.roads.iter().enumerate() {
            for w in r.points.windows(2) {
                let (a, b) = (Vec2::from_array(w[0]), Vec2::from_array(w[1]));
                roads.add(i, a.min(b), a.max(b));
            }
        }
        for (i, b) in features.buildings.iter().enumerate() {
            let ring = b.rings[0].iter().map(|p| Vec2::from_array(*p));
            let (lo, hi) = ring.fold((Vec2::MAX, Vec2::MIN), |(lo, hi), p| (lo.min(p), hi.max(p)));
            buildings.add(i, lo, hi);
        }
        Self {
            features,
            trees,
            roads,
            buildings,
        }
    }

    /// Trees whose trunk is within `r` of `p`.
    pub fn trees(&self, p: Vec2, r: f32) -> impl Iterator<Item = &'a [f32; 5]> {
        let all = &self.features.trees;
        self.trees.around(p, r).into_iter().map(|i| &all[i])
    }

    /// Roads whose middle line comes within `r` of `p`.
    pub fn roads(&self, p: Vec2, r: f32) -> impl Iterator<Item = &'a Road> {
        let all = &self.features.roads;
        self.roads.around(p, r).into_iter().map(|i| &all[i])
    }

    /// Buildings that reach within `r` of `p`.
    pub fn buildings(&self, p: Vec2, r: f32) -> impl Iterator<Item = &'a Building> {
        let all = &self.features.buildings;
        self.buildings.around(p, r).into_iter().map(|i| &all[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_everything_within_reach_in_order() {
        let features = Features {
            // Rows of trees across several cells and on both sides of zero.
            trees: (0..400)
                .map(|i| {
                    [
                        (i % 20) as f32 * 9.0 - 90.0,
                        (i / 20) as f32 * 9.0 - 90.0,
                        0.0,
                        8.0,
                        0.0,
                    ]
                })
                .collect(),
            // Its ends are far away, but it passes close by.
            roads: vec![
                Road {
                    width: 4.0,
                    points: vec![[-500.0, 5.0], [500.0, 5.0]],
                },
                Road {
                    width: 4.0,
                    points: vec![[-500.0, 300.0], [500.0, 300.0]],
                },
            ],
            ..default()
        };
        let near = Nearby::new(&features);
        for (p, r) in [
            (Vec2::ZERO, 5.0),
            (Vec2::new(-31.0, 33.0), 40.0),
            (Vec2::splat(64.0), 1.0),
        ] {
            let within = |t: &&[f32; 5]| Vec2::new(t[0], t[1]).distance(p) <= r;
            let expected: Vec<_> = features.trees.iter().filter(within).collect();
            let found: Vec<_> = near.trees(p, r).filter(within).collect();
            assert_eq!(found, expected, "{p} {r}");
        }
        assert_eq!(near.roads(Vec2::ZERO, 10.0).count(), 1);
        assert_eq!(near.roads(Vec2::new(0.0, 150.0), 10.0).count(), 0);
        assert_eq!(near.buildings(Vec2::ZERO, 100.0).count(), 0);
    }
}
