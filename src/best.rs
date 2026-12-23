//! The best result of each run, direction and weather, kept in a small file between games.
//! Trouble with the file never stops the game. See `docs/plan-pause-results.md`.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::conditions::{Conditions, Weather};
use crate::devshot;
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
        let text = match std::fs::read(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return Self {
                    path: Some(path),
                    ..default()
                };
            }
            Err(e) => {
                // It may be fine, so it must not be overwritten.
                warn!("could not read the best results in {}: {e}", path.display());
                return Self::default();
            }
        };
        match serde_json::from_slice::<Saved>(&text) {
            Ok(saved) if saved.version == VERSION => Self {
                path: Some(path),
                best: saved.best,
                outcome: None,
            },
            _ => {
                let aside = path.with_extension("json.bad");
                warn!("{} makes no sense; starting afresh", path.display());
                let moved = std::fs::rename(&path, aside).is_ok();
                Self {
                    path: moved.then_some(path),
                    ..default()
                }
            }
        }
    }

    /// The same best result everywhere, for screenshots.
    pub fn sample(points: u32) -> Self {
        let mut results = Self::default();
        for (section, stops) in [
            (Section::North, 2),
            (Section::South, 3),
            (Section::Whole, 5),
        ] {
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

    /// Writes a new file first, so that there is always a whole one.
    fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let text = serde_json::to_vec_pretty(&Saved {
            version: VERSION,
            best: self.best.clone(),
        })?;
        let new = path.with_extension("json.new");
        std::fs::write(&new, text)?;
        std::fs::rename(&new, path)
    }
}

/// Where the results of this user are kept.
fn results_path() -> Option<PathBuf> {
    let from = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let data = if cfg!(target_os = "macos") {
        from("HOME")?.join("Library/Application Support")
    } else {
        from("XDG_DATA_HOME").or_else(|| Some(from("HOME")?.join(".local/share")))?
    };
    Some(data.join("train_sim/results.json"))
}

pub fn plugin(app: &mut App) {
    // Screenshots show made-up points, which must not be saved.
    if devshot::requested() {
        app.init_resource::<BestResults>();
    } else {
        app.insert_resource(results_path().map_or_else(default, BestResults::load));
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
    use crate::service::{StopResult, score};
    use bevy::ecs::system::RunSystemOnce;

    /// A new folder of its own for each test.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("train_sim-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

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
