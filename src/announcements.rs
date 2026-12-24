//! What the voice on the train says, and when. The clips are made by `tools/announcements`; the
//! game runs without those that are missing. `sound.rs` plays them, and
//! `docs/plan-announcements.md` has the reasoning.

use std::collections::HashMap;
use std::path::Path;

use crate::hud::ascii_name;
use crate::service::{Leg, Phase, Section, Service};
use crate::synth::{self, SAMPLE_RATE};

pub const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/announcements");

/// From the start of the door chime until the voice, when the chime is fading (s).
const AFTER_CHIME: f32 = 0.9;
/// From leaving a station, or missing one, until the next is announced (s).
const AFTER_DEPARTURE: f32 = 3.0;
/// The other sounds make room for the voice this long before it starts (s).
const MAKE_ROOM: f32 = 0.3;
/// Between the next station and the news that it is the last (s).
const BETWEEN: f32 = 0.35;
/// The files have half the sample rate of the game.
const FILE_RATE: u32 = SAMPLE_RATE / 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Message {
    DoorsClosing,
    /// The next stop, by index along the line, and whether it is the last of the run.
    Next {
        station: usize,
        last: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// Say this, instead of anything that is still being said.
    Start(Message),
    Stop,
}

/// The part of the last frame that messages are detected from.
#[derive(Clone, Copy, Debug)]
struct Seen {
    section: Section,
    leg: Leg,
    phase: Phase,
    at: usize,
    clock: f32,
}

impl Seen {
    fn of(s: &Service) -> Self {
        Self {
            section: s.section,
            leg: s.leg,
            phase: s.phase,
            at: s.at,
            clock: s.clock,
        }
    }

    /// The run was not simply carried on: a restart, a new leg, or a crash.
    fn is_cut_off(&self, now: &Seen) -> bool {
        now.clock < self.clock
            || (now.section, now.leg) != (self.section, self.leg)
            || (now.phase == Phase::Failed && self.phase != Phase::Failed)
    }
}

/// Decides what is said, one thing at a time.
#[derive(Default)]
pub struct Speaker {
    seen: Option<Seen>,
    /// To be said in so many seconds.
    pending: Option<(Message, f32)>,
    /// What is being said lasts this much longer (s).
    left: f32,
}

impl Speaker {
    /// `length` is how long a message takes, or `None` if there is no clip for it.
    pub fn update(
        &mut self,
        service: &Service,
        dt: f32,
        length: impl Fn(Message) -> Option<f32>,
    ) -> Option<Order> {
        let now = Seen::of(service);
        let before = self.seen.replace(now)?;
        if before.is_cut_off(&now) {
            self.pending = None;
            let speaking = self.left > 0.0;
            self.left = 0.0;
            return speaking.then_some(Order::Stop);
        }
        self.left = (self.left - dt).max(0.0);
        if now.phase == Phase::Closing && before.phase != Phase::Closing {
            self.pending = Some((Message::DoorsClosing, AFTER_CHIME));
        } else if now.phase == Phase::Running && now.at > before.at {
            let next = Message::Next {
                station: service.stop().station,
                last: service.at_terminus(),
            };
            self.pending = Some((next, AFTER_DEPARTURE));
        } else if let Some((_, wait)) = &mut self.pending {
            *wait -= dt;
        }
        let (message, _) = self.pending.take_if(|(_, wait)| *wait <= 0.0)?;
        self.left = length(message)?;
        Some(Order::Start(message))
    }

    /// Whether other sounds have to make room for the voice.
    pub fn needs_room(&self) -> bool {
        self.left > 0.0 || self.pending.is_some_and(|(_, wait)| wait <= MAKE_ROOM)
    }
}

/// Name of the file that announces a station, without its ending.
fn station_file(name: &str) -> String {
    format!("next_{}", ascii_name(name).to_lowercase().replace(' ', "_"))
}

/// Reads a 16-bit mono WAV file of `FILE_RATE`, as samples of the game's own rate.
fn read_wav(bytes: &[u8]) -> Result<Vec<f32>, String> {
    let number = |at: usize, len: usize| {
        let b = bytes.get(at..at + len)?;
        Some(b.iter().rev().fold(0, |n, &b| n << 8 | b as usize))
    };
    if bytes.get(..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
        return Err("not a WAV file".into());
    }
    let mut at = 12;
    let mut format_fits = false;
    while let (Some(id), Some(len)) = (bytes.get(at..at + 4), number(at + 4, 4)) {
        let start = at + 8;
        if id == b"fmt " {
            let format = [(0, 2), (2, 2), (4, 4), (14, 2)].map(|(o, n)| number(start + o, n));
            format_fits = format == [1, 1, FILE_RATE as usize, 16].map(Some);
        } else if id == b"data" {
            if !format_fits {
                return Err(format!("not 16-bit mono at {FILE_RATE} Hz"));
            }
            let data = bytes.get(start..start + len).ok_or("cut short")?;
            let samples: Vec<f32> = data
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&b| i16::from_le_bytes(b) as f32 / 32768.0)
                .collect();
            if samples.is_empty() {
                return Err("empty".into());
            }
            return Ok(double_rate(&samples));
        }
        // Chunks start at even places.
        at = start + len + len % 2;
    }
    Err("no sound in it".into())
}

/// Puts a sample halfway between each two.
fn double_rate(samples: &[f32]) -> Vec<f32> {
    let next = samples.iter().skip(1).chain(samples.last());
    samples
        .iter()
        .zip(next)
        .flat_map(|(a, b)| [*a, (a + b) / 2.0])
        .collect()
}

/// Samples of each message there are files for, given the names of the stations along the line,
/// and what is wrong with the other files.
pub fn load(dir: &Path, stations: &[String]) -> (HashMap<Message, Vec<f32>>, Vec<String>) {
    let mut trouble = Vec::new();
    let mut read = |name: &str| {
        let file = format!("{name}.wav");
        let clip = std::fs::read(dir.join(&file))
            .map_err(|e| e.to_string())
            .and_then(|bytes| read_wav(&bytes));
        clip.map_err(|e| trouble.push(format!("{file}: {e}"))).ok()
    };
    let mut out = HashMap::new();
    if let Some(clip) = read("doors_closing") {
        out.insert(Message::DoorsClosing, clip);
    }
    let last_station = read("last_station").unwrap_or_default();
    let silence = vec![0.0; (BETWEEN * SAMPLE_RATE as f32) as usize];
    for (station, name) in stations.iter().enumerate() {
        let Some(clip) = read(&station_file(name)) else {
            continue;
        };
        let next = [synth::gong(), clip].concat();
        let last = [&next[..], &silence, &last_station].concat();
        out.insert(
            Message::Next {
                station,
                last: false,
            },
            next,
        );
        out.insert(
            Message::Next {
                station,
                last: true,
            },
            last,
        );
    }
    (out, trouble)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::route::{ASSET_DIR, Route, load_route};
    use crate::saved::test_util::folder;
    use crate::service::{ServiceInput, stop_points};
    use crate::train::{Step, Train};

    const DT: f32 = 1.0 / 60.0;
    /// Longer than any message may be (s).
    const LENGTH: f32 = 8.0;

    fn real() -> Route {
        load_route(Path::new(ASSET_DIR)).expect("route data").1
    }

    fn names(route: &Route) -> Vec<String> {
        stop_points(route).into_iter().map(|s| s.name).collect()
    }

    /// A service with its voice, and a train that is put where it has to be.
    struct Run<'a> {
        route: &'a Route,
        service: Service,
        speaker: Speaker,
        train: Train,
        orders: Vec<Order>,
    }

    impl<'a> Run<'a> {
        fn new(route: &'a Route, section: Section, leg: Leg) -> Self {
            let service = Service::new(route, section, leg).unwrap();
            let train = Train {
                head_s: service.stop().head_s,
                speed: 0.0,
            };
            Self {
                route,
                service,
                speaker: Speaker::default(),
                train,
                orders: Vec::new(),
            }
        }

        fn listen(&mut self) {
            let length = |message| match message {
                Message::DoorsClosing => 2.0,
                Message::Next { .. } => LENGTH,
            };
            let order = self.speaker.update(&self.service, DT, |m| Some(length(m)));
            self.orders.extend(order);
        }

        fn step(&mut self, input: ServiceInput) {
            let step = Step {
                dt: DT,
                ..Default::default()
            };
            self.service.update(&input, self.route, &self.train, &step);
            self.listen();
        }

        fn wait(&mut self, seconds: f32) {
            for _ in 0..(seconds / DT) as usize {
                self.step(ServiceInput::default());
            }
        }

        /// From open doors until under way.
        fn depart(&mut self) {
            for _ in 0..200_000 {
                let ready = self.service.phase == Phase::Ready;
                self.step(ServiceInput {
                    left: ready,
                    confirm: true,
                    ..Default::default()
                });
                if self.service.phase == Phase::Running {
                    return;
                }
            }
            panic!("the train never left");
        }

        /// Stops at the next station and opens the doors on the right side.
        fn arrive(&mut self) {
            self.train.head_s = self.service.stop().head_s;
            for left in [true, false] {
                if self.service.phase == Phase::Running {
                    self.step(ServiceInput {
                        left,
                        right: !left,
                        ..Default::default()
                    });
                }
            }
            assert_eq!(self.service.phase, Phase::Opening);
        }
    }

    #[test]
    fn a_run_announces_every_station_once_and_in_order() {
        let route = real();
        for section in [Section::North, Section::South, Section::Whole] {
            for leg in [Leg::Outbound, Leg::Return] {
                let mut run = Run::new(&route, section, leg);
                let mut want = Vec::new();
                let stops = run.service.stops.clone();
                for (i, stop) in stops.iter().enumerate().skip(1) {
                    run.depart();
                    run.wait(60.0);
                    run.arrive();
                    want.push(Order::Start(Message::DoorsClosing));
                    want.push(Order::Start(Message::Next {
                        station: stop.station,
                        last: i + 1 == stops.len(),
                    }));
                }
                run.wait(10.0);
                assert_eq!(run.service.phase, Phase::Finished);
                assert_eq!(run.orders, want, "{section:?} {leg:?}");
            }
        }
    }

    #[test]
    fn a_missed_station_is_followed_by_the_one_after() {
        let route = real();
        let mut run = Run::new(&route, Section::Whole, Leg::Outbound);
        run.depart();
        run.wait(20.0);
        run.orders.clear();
        run.train = Train {
            head_s: run.service.stop().platform.s1 + 300.0,
            speed: 20.0,
        };
        run.wait(10.0);
        let next = Message::Next {
            station: 2,
            last: false,
        };
        assert_eq!(run.orders, [Order::Start(next)]);
    }

    #[test]
    fn going_back_stops_the_voice_and_says_nothing() {
        let route = real();
        // Before the message, while it is spoken, and after it.
        for (seconds, want) in [(1.0, vec![]), (5.0, vec![Order::Stop]), (30.0, vec![])] {
            for whole_leg in [false, true] {
                let mut run = Run::new(&route, Section::Whole, Leg::Outbound);
                run.depart();
                let departure = run.service.clone();
                run.wait(seconds);
                run.orders.clear();
                run.service = if whole_leg {
                    Service::new(&route, Section::Whole, Leg::Outbound).unwrap()
                } else {
                    departure
                };
                run.listen();
                run.wait(10.0);
                assert_eq!(
                    run.orders, want,
                    "after {seconds} s, whole leg: {whole_leg}"
                );
                assert!(!run.speaker.needs_room());
            }
        }
    }

    #[test]
    fn a_message_without_a_clip_takes_no_room() {
        let route = real();
        let mut run = Run::new(&route, Section::Whole, Leg::Outbound);
        run.depart();
        for _ in 0..600 {
            run.service.clock += DT;
            assert_eq!(run.speaker.update(&run.service, DT, |_| None), None);
        }
        assert!(!run.speaker.needs_room());
    }

    /// A WAV file as the tool writes it.
    fn file(rate: u32, samples: &[i16]) -> Vec<u8> {
        let mut out = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
        out.extend(rate.to_le_bytes());
        out.extend((rate * 2).to_le_bytes());
        out.extend([2, 0, 16, 0]);
        out.extend(b"data");
        out.extend((samples.len() as u32 * 2).to_le_bytes());
        out.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
        out
    }

    #[test]
    fn a_file_is_read_at_the_rate_of_the_game() {
        let good = file(FILE_RATE, &[0, 16384, -16384]);
        assert_eq!(read_wav(&good).unwrap(), [0.0, 0.25, 0.5, 0.0, -0.5, -0.5]);
        assert!(read_wav(&file(SAMPLE_RATE, &[1, 2])).is_err());
        for n in 0..good.len() {
            assert!(read_wav(&good[..n]).is_err(), "cut off after {n} bytes");
        }
    }

    #[test]
    fn missing_and_damaged_files_only_cost_their_own_message() {
        let stations = ["Paradis", "Jåttåvågen"].map(String::from);
        let dir = folder("announcements");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("next_paradis.wav"), b"nonsense").unwrap();
        std::fs::write(
            dir.join("next_jaattaavaagen.wav"),
            file(FILE_RATE, &[1000; 100]),
        )
        .unwrap();
        let (clips, trouble) = load(&dir, &stations);
        assert_eq!(clips.len(), 2);
        let last = Message::Next {
            station: 1,
            last: true,
        };
        assert!(clips.contains_key(&last));
        assert_eq!(trouble.len(), 3, "{trouble:?}");
        assert_eq!(load(&dir.join("none"), &stations).0.len(), 0);
    }

    #[test]
    fn every_station_has_a_phrase() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tools/announcements/phrases.json"
        );
        let text = std::fs::read_to_string(path).unwrap();
        let phrases: HashMap<String, String> = serde_json::from_str(&text).unwrap();
        for name in names(&real()) {
            let phrase = phrases.get(&station_file(&name));
            assert!(phrase.is_some(), "{name}: no {}", station_file(&name));
        }
        assert!(phrases.contains_key("doors_closing") && phrases.contains_key("last_station"));
    }

    /// Only checks the clips that are there.
    #[test]
    fn the_clips_fit_into_the_time_there_is() {
        let (clips, _) = load(Path::new(DIR), &names(&real()));
        for (message, clip) in clips {
            let length = clip.len() as f32 / SAMPLE_RATE as f32;
            // The doors take 3 s to close.
            let room = match message {
                Message::DoorsClosing => 3.0 - AFTER_CHIME,
                Message::Next { .. } => LENGTH,
            };
            assert!(length <= room, "{message:?} takes {length} s of {room}");
        }
        // Even if the train could leave at full speed, Paradis is not reached before.
        let stops = stop_points(&real());
        let way = stops[1].platform.s0 - stops[0].head_s;
        assert!(way / crate::physics::V_MAX > AFTER_DEPARTURE + LENGTH);
    }
}
