//! The best result of each run, direction and weather, kept in a small file between games.
//! Trouble with the file never stops the game. See `docs/plan-pause-results.md`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::conditions::{Conditions, Weather};
use crate::devshot;
use crate::saved;
use crate::service::{Leg, MAX_POINTS, Phase, Section, Service, update_service};

const VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    points: u32,
    max: u32,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    version: u32,
    best: BTreeMap<String, Entry>,
}

/// What the leg that has just ended means for the best result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    NewBest {
        was: Option<u32>,
        saved: bool,
    },
    /// Not better than this.
    Kept(u32),
    /// The leg went back to a station.
    NotCounted,
}

#[derive(Resource, Debug, Default)]
pub struct BestResults {
    /// Where they are saved, if they can be.
    path: Option<PathBuf>,
    best: BTreeMap<String, Entry>,
    /// Set while the results of a leg are shown.
    pub outcome: Option<Outcome>,
}

/// The name in the file. Changing one loses the results under it.
fn key(section: Section, leg: Leg, weather: Weather) -> String {
    let section = match section {
        Section::North => "stavanger-mariero",
        Section::South => "mariero-sandnes",
        Section::Whole => "stavanger-sandnes",
        Section::Far => "sandnes-bryne",
        Section::Full => "stavanger-bryne",
    };
    let leg = match leg {
        Leg::Outbound => "outbound",
        Leg::Return => "return",
    };
    let weather = match weather {
        Weather::Clear => "clear",
        Weather::Rain => "rain",
        Weather::Fog => "fog",
    };
    format!("{section} {leg} {weather}")
}

/// The most points for the leg of this service, or for the way back.
pub fn most_points(service: &Service) -> u32 {
    (service.stops.len() as u32 - 1) * MAX_POINTS
}

impl BestResults {
    /// Reads the file, if there is one. One that makes no sense is put aside.
    pub fn load(path: PathBuf) -> Self {
        let (saved, path) = saved::load(path, |s: &Saved| s.version == VERSION);
        Self {
            path,
            best: saved.map(|s| s.best).unwrap_or_default(),
            outcome: None,
        }
    }

    /// The same best result everywhere, for screenshots.
    pub fn sample(points: u32) -> Self {
        let mut results = Self::default();
        for section in Section::ALL {
            // One less than its stations, as every leg starts at one.
            let stops = section.stations().count() as u32 - 1;
            for leg in [Leg::Outbound, Leg::Return] {
                for weather in [Weather::Clear, Weather::Rain, Weather::Fog] {
                    let max = stops * MAX_POINTS;
                    let points = points.min(max);
                    (results.best).insert(key(section, leg, weather), Entry { points, max });
                }
            }
        }
        results
    }

    /// The best result so far, unless it is from when another number of points was possible.
    pub fn get(&self, section: Section, leg: Leg, weather: Weather, max: u32) -> Option<u32> {
        let entry = self.best.get(&key(section, leg, weather))?;
        (entry.max == max).then_some(entry.points)
    }

    /// Takes the result of a finished leg, and saves it if it is the best.
    fn enter(&mut self, service: &Service, weather: Weather) -> Outcome {
        if service.went_back {
            return Outcome::NotCounted;
        }
        let (points, _) = service.total();
        let max = most_points(service);
        let was = self.get(service.section, service.leg, weather, max);
        if let Some(best) = was.filter(|best| *best >= points) {
            return Outcome::Kept(best);
        }
        let key = key(service.section, service.leg, weather);
        self.best.insert(key, Entry { points, max });
        let saved = match self.path.as_deref().map(|p| self.save(p)) {
            Some(Ok(())) => true,
            Some(Err(e)) => {
                warn!("could not save the best results: {e}");
                false
            }
            None => false,
        };
        Outcome::NewBest { was, saved }
    }

    fn save(&self, path: &Path) -> std::io::Result<()> {
        let best = self.best.clone();
        saved::save(
            path,
            &Saved {
                version: VERSION,
                best,
            },
        )
    }
}

pub fn plugin(app: &mut App) {
    // Screenshots show made-up points, which must not be saved.
    if devshot::requested() {
        app.init_resource::<BestResults>();
    } else {
        app.insert_resource(saved::path("results.json").map_or_else(default, BestResults::load));
    }
    app.add_systems(
        Update,
        record
            .after(update_service)
            .before(crate::hud::update_service_hud)
            .run_if(resource_exists::<Service>),
    );
}

/// Enters each leg once, when it is finished.
pub fn record(
    service: Res<Service>,
    conditions: Res<Conditions>,
    mut results: ResMut<BestResults>,
) {
    let finished = service.phase == Phase::Finished;
    if finished && results.outcome.is_none() {
        let outcome = results.enter(&service, conditions.weather);
        results.outcome = Some(outcome);
    } else if !finished && results.outcome.is_some() {
        results.outcome = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conditions::TimeOfDay;
    use crate::route::{ASSET_DIR, load_route};
    use crate::saved::test_util::folder;
    use crate::service::test_util::long_service;
    use crate::service::{StopResult, score};
    use bevy::ecs::system::RunSystemOnce;

    /// A finished leg from Stavanger to Mariero, as late as this at both stops (s).
    fn finished(late: f32) -> Service {
        let (_, route) = load_route(Path::new(ASSET_DIR)).unwrap();
        let mut service = Service::new(&route, Section::North, Leg::Outbound).unwrap();
        service.phase = Phase::Finished;
        service.at = 2;
        for stop in &service.stops[1..] {
            service.results.push(StopResult {
                name: stop.name.clone(),
                missed: false,
                error_m: 0.0,
                late,
                points: score(0.0, Some(0.0), late, 0.0),
            });
        }
        service
    }

    #[test]
    fn only_a_better_result_replaces_the_best_one() {
        let mut results = BestResults::default();
        let new = |was| Outcome::NewBest { was, saved: false };
        let clear = Weather::Clear;
        assert_eq!(results.enter(&finished(60.0), clear), new(None));
        assert_eq!(results.enter(&finished(60.0), clear), Outcome::Kept(140));
        assert_eq!(results.enter(&finished(0.0), clear), new(Some(140)));
        assert_eq!(results.enter(&finished(60.0), clear), Outcome::Kept(200));
        // Another weather and another direction are on their own.
        assert_eq!(results.enter(&finished(60.0), Weather::Rain), new(None));
        let mut back = finished(60.0);
        back.leg = Leg::Return;
        assert_eq!(results.enter(&back, clear), new(None));
        let get = |leg, weather| results.get(Section::North, leg, weather, 200);
        assert_eq!(get(Leg::Outbound, clear), Some(200));
        assert_eq!(get(Leg::Outbound, Weather::Rain), Some(140));
        assert_eq!(get(Leg::Return, clear), Some(140));
        assert_eq!(get(Leg::Return, Weather::Fog), None);
        // Not from a run with another number of stops.
        assert_eq!(results.get(Section::North, Leg::Outbound, clear, 300), None);
    }

    #[test]
    fn results_of_the_shorter_line_are_still_found() {
        let dir = folder("older");
        let path = dir.join("results.json");
        std::fs::write(
            &path,
            r#"{"version": 1, "best": {
                "stavanger-mariero outbound clear": {"points": 180, "max": 200},
                "mariero-sandnes return rain": {"points": 270, "max": 300},
                "stavanger-sandnes outbound fog": {"points": 431, "max": 500}
            }}"#,
        )
        .unwrap();
        let (out, back) = (Leg::Outbound, Leg::Return);
        let old = [
            (Section::North, out, Weather::Clear, 200, 180),
            (Section::South, back, Weather::Rain, 300, 270),
            (Section::Whole, out, Weather::Fog, 500, 431),
        ];
        let mut results = BestResults::load(path.clone());
        // Results of the longer runs are kept beside them.
        for (section, max) in [(Section::Far, 500), (Section::Full, 1000)] {
            let mut service = long_service(section, back);
            assert_eq!(most_points(&service), max);
            for stop in &service.stops[1..] {
                service.results.push(StopResult {
                    name: stop.name.clone(),
                    missed: false,
                    error_m: 0.0,
                    late: 0.0,
                    points: score(0.0, Some(0.0), 0.0, 0.0),
                });
            }
            results.enter(&service, Weather::Clear);
        }
        let again = BestResults::load(path);
        for (section, leg, weather, max, points) in old {
            assert_eq!(again.get(section, leg, weather, max), Some(points));
        }
        for (name, points) in [("sandnes-bryne", 500), ("stavanger-bryne", 1000)] {
            let entry = again.best[&format!("{name} return clear")];
            assert_eq!((entry.points, entry.max), (points, points));
        }
        assert_eq!(again.best.len(), 5);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn every_run_has_a_name_of_its_own_in_the_file() {
        let names = Section::ALL.map(|s| key(s, Leg::Outbound, Weather::Clear));
        let different: std::collections::BTreeSet<_> = names.iter().collect();
        assert_eq!(different.len(), names.len());
    }

    #[test]
    fn a_leg_that_went_back_does_not_count() {
        let mut results = BestResults::default();
        let mut service = finished(0.0);
        service.went_back = true;
        assert_eq!(results.enter(&service, Weather::Clear), Outcome::NotCounted);
        assert!(results.best.is_empty());
    }

    #[test]
    fn results_come_back_from_the_file() {
        let dir = folder("back");
        // The folder does not exist yet.
        let path = dir.join("new/results.json");
        let mut results = BestResults::load(path.clone());
        let new = |was| Outcome::NewBest { was, saved: true };
        assert_eq!(results.enter(&finished(60.0), Weather::Fog), new(None));
        let mut again = BestResults::load(path.clone());
        assert_eq!(again.best, results.best);
        assert_eq!(again.enter(&finished(0.0), Weather::Fog), new(Some(140)));
        assert_eq!(BestResults::load(path.clone()).best, again.best);
        let files = std::fs::read_dir(path.parent().unwrap()).unwrap().count();
        assert_eq!(files, 1, "something was left behind");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_that_makes_no_sense_is_put_aside() {
        let dir = folder("bad");
        let path = dir.join("results.json");
        for text in [
            "",
            "{\"version\": 1, \"best\": {\"a",
            "[]",
            "{\"version\": 2, \"best\": {}}",
        ] {
            std::fs::write(&path, text).unwrap();
            let mut results = BestResults::load(path.clone());
            assert!(results.best.is_empty() && !path.exists(), "{text}");
            let aside = std::fs::read_to_string(dir.join("results.json.bad")).unwrap();
            assert_eq!(aside, text);
            let outcome = results.enter(&finished(0.0), Weather::Clear);
            assert!(matches!(outcome, Outcome::NewBest { saved: true, .. }));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn results_count_even_when_they_cannot_be_saved() {
        let dir = folder("unwritable");
        // A file where the folder should be.
        std::fs::write(dir.join("file"), "").unwrap();
        let mut results = BestResults {
            path: Some(dir.join("file/results.json")),
            ..default()
        };
        let outcome = results.enter(&finished(60.0), Weather::Clear);
        let (was, saved) = (None, false);
        assert_eq!(outcome, Outcome::NewBest { was, saved });
        let outcome = results.enter(&finished(60.0), Weather::Clear);
        assert_eq!(outcome, Outcome::Kept(140));
        // What cannot be read is left alone: here a folder.
        let results = BestResults::load(dir.clone());
        assert!(results.path.is_none() && dir.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_leg_is_entered_once_whatever_the_time_of_day() {
        let mut world = World::new();
        world.init_resource::<BestResults>();
        world.insert_resource(Conditions::default());
        world.insert_resource(finished(60.0));
        let new = Some(Outcome::NewBest {
            was: None,
            saved: false,
        });
        for _ in 0..3 {
            world.run_system_once(record).unwrap();
            assert_eq!(world.resource::<BestResults>().outcome, new);
        }
        world.resource_mut::<Service>().phase = Phase::Boarding;
        world.run_system_once(record).unwrap();
        assert_eq!(world.resource::<BestResults>().outcome, None);
        world.resource_mut::<Conditions>().time = TimeOfDay::Night;
        world.resource_mut::<Service>().phase = Phase::Finished;
        world.run_system_once(record).unwrap();
        let outcome = world.resource::<BestResults>().outcome;
        assert_eq!(outcome, Some(Outcome::Kept(140)));
    }
}
