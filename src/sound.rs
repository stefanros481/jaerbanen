//! Plays the generated sounds, and the voice of the announcements. Loops run all the time and
//! only change volume and pitch with the state of the train; one-shots are started by events.
//! What is heard is decided in pure functions (`loop_mix`, `other_mix`, `Meeting`, `events`);
//! `docs/plan-sound.md` has the reasoning.

use std::collections::HashMap;
use std::num::NonZero;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use bevy::audio::{AddAudioSource, ChannelCount, Decodable, SampleRate, Source, Volume};
use bevy::prelude::*;

use crate::announcements::{self, Message, Order, Speaker};
use crate::camera::{CameraRig, CameraView, damp_factor, update_camera};
use crate::conditions::{Conditions, Weather};
use crate::controls::Controls;
use crate::oncoming::{self, Oncoming};
use crate::pause;
use crate::physics::{BRAKE_INTERLOCK, DriveInput, MAX_DT, Reverser, V_MAX, curve_speed_limit};
use crate::route::Route;
use crate::service::{Phase, Service, is_speeding, stop_points};
use crate::settings::{Menu, Settings};
use crate::signals::{DistantAspect, Signals};
use crate::synth::{self, SAMPLE_RATE};
use crate::track::Track;
use crate::train::{
    CARRIAGE_BOGIE_HALF, CARRIAGE_LENGTH, LOCO_BOGIE_HALF, LOCO_LENGTH, Step, Train, Vehicle,
    WHEELBASE, train_length,
};
use crate::wipers::Wipers;

// Volumes, all relative to `MASTER`. The loops' maxima are chosen so that they never add up
// to more than the output can take.
const MASTER: f32 = 0.7;
/// Rain is as loud wherever the train is; in the cab it drums on the roof.
const RAIN: f32 = 0.24;
const RAIN_CAB: f32 = 0.36;
/// The wiper at its fastest, heard in the cab only.
const WIPER: f32 = 0.16;
const HUM: f32 = 0.08;
const MOTOR: f32 = 0.34;
const ROLLING: f32 = 0.45;
const BRAKE: f32 = 0.16;
const BRAKE_SQUEAL: f32 = 0.07;
const CURVE_SQUEAL: f32 = 0.14;
const SLIP: f32 = 0.14;
/// Rail joints; 0 turns them off, as on welded rail.
const JOINT: f32 = 0.30;
const RELEASE: f32 = 0.25;
const CHIME: f32 = 0.30;
const DOOR: f32 = 0.40;
const HORN: f32 = 0.50;
const BUFFER: f32 = 0.90;
const CAUTION: f32 = 0.22;
const SPEEDING: f32 = 0.16;
/// The announcements.
const VOICE: f32 = 0.50;
/// What is left of our own loops while the voice speaks.
const UNDER_VOICE: f32 = 0.5;
/// The other train's motor and rolling, relative to our own.
const OTHER: f32 = 0.9;
/// Air between two trains that meet at `RUSH_SPEED`, and how much of it as the rear passes.
const RUSH: f32 = 0.50;
const RUSH_REAR: f32 = 0.4;
/// The cab's warnings are heard outside too, this much quieter, as the driver needs them in
/// every view.
const WARNING_OUTSIDE: f32 = 0.6;
/// Time between the beeps while speeding (s).
const SPEEDING_INTERVAL: f32 = 1.0;

/// Speed at which the motor clip plays at its own pitch (m/s).
const MOTOR_SPEED: f32 = 20.0;
/// Rail length, i.e. distance between joints (m).
const RAIL_LENGTH: f32 = 25.0;
/// Volume and pitch follow their targets at this rate (1/s), so steps are not heard.
const EASE_RATE: f32 = 12.0;
/// Closer than this the train is at full volume (m).
const FULL_VOLUME_DISTANCE: f32 = 15.0;
/// Outside sounds reach the cab this much quieter, and without their treble.
const CAB_VOLUME: f32 = 0.7;
const CAB_CUTOFF: f32 = 900.0;

/// Speed of sound (m/s).
const SOUND_SPEED: f32 = 343.0;
/// Traction of the other train once it is moving; only its speed is known.
const OTHER_TRACTION: f32 = 0.25;
/// Its motor is tuned a little lower, so that the two do not merge at equal speed.
const OTHER_TUNING: f32 = 0.96;
/// Closing speed of the loudest rush, and the lowest that makes one (m/s).
const RUSH_SPEED: f32 = 200.0 / 3.6;
const RUSH_MIN_SPEED: f32 = 8.0;
/// Another meeting can only follow once the trains are this far apart (m). More than a train
/// length, as the leading end moves that far when a train changes direction.
const MEETING_REARM: f32 = 150.0;

const OPEN_CUTOFF: f32 = 20_000.0;

/// A number the game changes while the audio thread reads it, as the bits of an `f32`.
#[derive(Clone)]
struct Shared(Arc<AtomicU32>);

impl Shared {
    fn new(value: f32) -> Self {
        Self(Arc::new(AtomicU32::new(value.to_bits())))
    }

    fn set(&self, value: f32) {
        self.0.store(value.to_bits(), Ordering::Relaxed);
    }

    fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
}

/// A generated sound as a Bevy audio source.
#[derive(Asset, TypePath, Clone)]
pub struct Clip {
    samples: Arc<[f32]>,
    looped: bool,
    /// Low-pass filter (Hz).
    cutoff: Shared,
    pitch: Shared,
}

/// Reads a [`Clip`] on the audio thread, so it must neither allocate nor lock.
///
/// It repeats loops itself because `PlaybackMode::Loop` buffers the source, which allocates,
/// and changes the pitch itself because `AudioSink::set_speed` has no effect on a playing
/// source without spans: rodio reads its sample rate only once.
pub struct ClipReader {
    clip: Clip,
    /// Position in samples, between two of them when the pitch is not 1.
    at: f64,
    /// Samples until the shared settings are read again.
    refresh: u32,
    pitch: f64,
    /// Share of each new sample that the one-pole filter lets through.
    alpha: f32,
    filtered: f32,
}

impl Iterator for ClipReader {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.refresh == 0 {
            self.refresh = 64;
            self.pitch = self.clip.pitch.get() as f64;
            let turn = std::f32::consts::TAU * self.clip.cutoff.get() / SAMPLE_RATE as f32;
            self.alpha = 1.0 - (-turn).exp();
        }
        self.refresh -= 1;

        let samples = &self.clip.samples;
        let n = samples.len();
        if self.at >= n as f64 {
            if !self.clip.looped {
                return None;
            }
            self.at %= n as f64;
        }
        let i = self.at as usize;
        let after = if i + 1 < n {
            samples[i + 1]
        } else if self.clip.looped {
            samples[0]
        } else {
            0.0
        };
        let sample = samples[i] + (after - samples[i]) * self.at.fract() as f32;
        self.at += self.pitch;
        self.filtered += self.alpha * (sample - self.filtered);
        Some(self.filtered)
    }
}

impl Source for ClipReader {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> ChannelCount {
        NonZero::<u16>::MIN
    }

    fn sample_rate(&self) -> SampleRate {
        const { NonZero::new(SAMPLE_RATE).unwrap() }
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

impl Decodable for Clip {
    type Decoder = ClipReader;

    fn decoder(&self) -> ClipReader {
        ClipReader {
            clip: self.clone(),
            at: 0.0,
            refresh: 0,
            pitch: 1.0,
            alpha: 1.0,
            filtered: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopKind {
    Hum,
    Motor,
    Rolling,
    Brake,
    BrakeSqueal,
    CurveSqueal,
    Slip,
    /// Not made by the train: see [`rain_volume`].
    Rain,
    /// See [`wiper_volume`].
    Wiper,
}

const LOOPS: [LoopKind; 7] = [
    LoopKind::Hum,
    LoopKind::Motor,
    LoopKind::Rolling,
    LoopKind::Brake,
    LoopKind::BrakeSqueal,
    LoopKind::CurveSqueal,
    LoopKind::Slip,
];

/// Loops of the other train.
const OTHER_LOOPS: [LoopKind; 2] = [LoopKind::Motor, LoopKind::Rolling];

/// Volume and pitch (playback speed) of a loop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mix {
    pub volume: f32,
    pub pitch: f32,
}

#[derive(Component)]
pub struct SoundLoop {
    kind: LoopKind,
    /// Belongs to the other train.
    other: bool,
    now: Mix,
    pitch: Shared,
}

/// What the train is doing, as far as it can be heard.
#[derive(Clone, Copy, Debug, Default)]
pub struct Heard {
    /// Speed regardless of direction (m/s).
    pub speed: f32,
    /// Traction actually applied, 0..=1.
    pub traction: f32,
    /// Brake actually applied, 0..=1.
    pub brake: f32,
    /// Speed as a share of the limit of the curve under the leading end.
    pub curve_load: f32,
    /// The wheels spin or slide.
    pub slips: bool,
}

/// Traction and brake as the train gets them, after the interlocks.
pub fn applied(input: &DriveInput) -> (f32, f32) {
    let brake = if input.emergency { 1.0 } else { input.brake };
    let cut = input.reverser == Reverser::Neutral || brake > BRAKE_INTERLOCK;
    (if cut { 0.0 } else { input.throttle }, brake)
}

/// How a loop should sound right now, before distance and master volume.
pub fn loop_mix(kind: LoopKind, h: &Heard) -> Mix {
    let v = h.speed;
    let fast = v / V_MAX;
    let (volume, pitch) = match kind {
        LoopKind::Hum => (HUM, 1.0),
        LoopKind::Motor => (
            // Under load it growls, coasting it only sings along.
            MOTOR * (0.8 * h.traction + 0.2 * (v / 10.0).min(1.0)),
            (v / MOTOR_SPEED).clamp(0.2, 2.0),
        ),
        LoopKind::Rolling => (ROLLING * fast.powf(1.2), 0.6 + 0.6 * fast),
        LoopKind::Brake => (BRAKE * h.brake * (v / 8.0).min(1.0), 0.8 + 0.4 * fast),
        LoopKind::BrakeSqueal => {
            // Between a crawl and 25 km/h, strongest at about 10 km/h.
            let band = ((7.0 - v) / 4.0).clamp(0.0, 1.0) * (v / 1.5).min(1.0);
            (BRAKE_SQUEAL * h.brake * band, 0.94 + 0.02 * v.min(7.0))
        }
        LoopKind::Rain | LoopKind::Wiper => (0.0, 1.0),
        LoopKind::CurveSqueal => {
            let excess = ((h.curve_load - 1.0) / 0.2).clamp(0.0, 1.0);
            (CURVE_SQUEAL * excess, 0.95 + 0.1 * excess)
        }
        LoopKind::Slip => (if h.slips { SLIP } else { 0.0 }, 0.9 + 0.3 * fast),
    };
    Mix { volume, pitch }
}

/// Loudness of the train at a distance (m).
pub fn distance_gain(distance: f32) -> f32 {
    (FULL_VOLUME_DISTANCE / distance.max(FULL_VOLUME_DISTANCE)).powf(1.2)
}

/// Who hears the other train: where they are, and how they move.
#[derive(Clone, Copy, Debug)]
pub struct Listener {
    pub at: Vec3,
    pub velocity: Vec3,
}

/// Pitch of a source at `at`, relative to its pitch when nothing moves.
pub fn doppler(ear: &Listener, at: Vec3, velocity: Vec3) -> f32 {
    let line = (at - ear.at).normalize_or_zero();
    let parting = (velocity - ear.velocity).dot(line);
    SOUND_SPEED / (SOUND_SPEED + parting)
}

/// The other train as it is heard from one place.
#[derive(Clone, Copy, Debug)]
pub struct OtherHeard {
    /// Speed regardless of direction (m/s).
    pub speed: f32,
    /// Loudness at this distance.
    pub gain: f32,
    pub doppler: f32,
}

/// The other train is heard from the place on it nearest to the listener. That place stays
/// beside the listener while the train passes, so the pitch falls as the front goes by, holds,
/// and falls again after the rear.
pub fn other_heard(other: &Oncoming, track: &Track, ear: &Listener) -> OtherHeard {
    let s = other.nearest_s(track, ear.at);
    let at = track.position(s);
    OtherHeard {
        speed: other.speed.abs(),
        gain: distance_gain(at.distance(ear.at)),
        doppler: doppler(ear, at, other.velocity(track, s)),
    }
}

/// How a loop of the other train should sound at the listener, before master volume.
pub fn other_mix(kind: LoopKind, h: &OtherHeard) -> Mix {
    let mix = loop_mix(
        kind,
        &Heard {
            speed: h.speed,
            traction: OTHER_TRACTION * (h.speed / 10.0).min(1.0),
            ..default()
        },
    );
    Mix {
        volume: OTHER * h.gain * mix.volume,
        pitch: OTHER_TUNING * h.doppler * mix.pitch,
    }
}

/// Share of the other train's volume there is room for next to our own loops and the horn.
/// Our own sounds are never turned down.
pub fn room_for_other(own: f32, other: f32) -> f32 {
    let room = 1.0 / (synth::PEAK * MASTER) - HORN - own;
    (room / other.max(1e-6)).clamp(0.0, 1.0)
}

/// Volume of the rain next to our own loops and the horn, which drown it at speed.
pub fn rain_volume(own: f32, in_cab: bool) -> f32 {
    let full = if in_cab { RAIN_CAB } else { RAIN };
    full * room_for_other(own, full)
}

/// Volume of the wiper, which moves at `pace` (0..=1), next to our own loops and the horn. The
/// rain gives way to it.
pub fn wiper_volume(own: f32, pace: f32) -> f32 {
    WIPER * pace * room_for_other(own, WIPER)
}

/// Volume of the rush of air when trains meet at this speed (m/s).
pub fn rush_volume(closing: f32) -> f32 {
    if closing < RUSH_MIN_SPEED {
        return 0.0;
    }
    RUSH * (closing / RUSH_SPEED).min(1.0).powf(1.5)
}

/// How far the other train has come past the meeting point.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Passing {
    #[default]
    Ahead,
    Beside,
    Gone,
}

/// Follows the other train past our leading end, or past a camera beside the track.
#[derive(Debug, Default)]
pub struct Meeting {
    /// Distance its front had left to the meeting point in the last frame (m).
    gap: Option<f32>,
    passing: Passing,
}

impl Meeting {
    /// Volume of the rush to start now, if any: one for the front, a softer one for the rear.
    /// `s` is the meeting point along the other track, `velocity` how fast it moves along it.
    pub fn update(&mut self, other: &Oncoming, s: f32, velocity: f32) -> Option<f32> {
        if other.speed == 0.0 {
            self.gap = None;
            return None;
        }
        let dir = other.speed.signum();
        let front = if dir < 0.0 {
            other.front_s
        } else {
            other.tail_s()
        };
        let gap = (s - front) * dir;
        if gap > MEETING_REARM {
            self.passing = Passing::Ahead;
        }
        let before = self.gap.replace(gap)?;
        // Further than two trains can drive in one step: one of them was moved, or the view
        // has changed.
        if (gap - before).abs() > 2.0 * V_MAX * MAX_DT * 1.1 {
            return None;
        }
        let passed = |length: f32| before + length > 0.0 && gap + length <= 0.0;
        let share = match self.passing {
            Passing::Ahead if passed(0.0) => {
                self.passing = Passing::Beside;
                1.0
            }
            Passing::Beside if passed(train_length()) => {
                self.passing = Passing::Gone;
                RUSH_REAR
            }
            _ => return None,
        };
        let volume = share * rush_volume((other.speed - velocity) * dir);
        (volume > 0.0).then_some(volume)
    }
}

/// The other train follows the service clock, so it stands still whenever that does.
fn clock_stands(phase: Phase) -> bool {
    matches!(phase, Phase::Briefing | Phase::Finished | Phase::Failed)
}

/// Rail joints between two positions along the track, whichever way it moved.
/// A jump further than the train can drive in one step is not driving and passes none.
pub fn joints_passed(from_s: f32, to_s: f32) -> u32 {
    if (to_s - from_s).abs() > V_MAX * MAX_DT * 1.1 {
        return 0;
    }
    let rail = |s: f32| (s / RAIL_LENGTH).floor() as i32;
    rail(from_s).abs_diff(rail(to_s))
}

/// The two bogies of the vehicle that leads when driving in direction `dir`.
fn leading_bogies(head_s: f32, train: &Train, dir: f32) -> [f32; 2] {
    let (centre, half) = if dir >= 0.0 {
        (head_s - LOCO_LENGTH / 2.0, LOCO_BOGIE_HALF)
    } else {
        let tail = train.leading_s(-1.0) - train.head_s + head_s;
        (tail + CARRIAGE_LENGTH / 2.0, CARRIAGE_BOGIE_HALF)
    };
    [centre - half, centre + half]
}

/// A sound that is played once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shot {
    /// Index into `synth::JOINT_GAPS`, and volume.
    Joint(usize, f32),
    Release,
    Chime,
    Door,
    Buffer(f32),
    /// Passed a distant signal that calls for braking.
    Caution,
    Speeding,
}

/// The part of the last frame that events are detected from.
#[derive(Clone, Copy, Debug)]
pub struct Before {
    head_s: f32,
    brake: f32,
    phase: Option<Phase>,
    /// The next main signal is known to show stop or reduced speed.
    caution: bool,
    /// How long the train has been speeding so far (s).
    speeding: Option<f32>,
}

/// Joint clip whose axle distance suits the speed best.
fn joint_clip(speed: f32) -> usize {
    let gap = WHEELBASE / speed.max(0.1);
    let off = |i: &usize| (synth::JOINT_GAPS[*i] / gap).ln().abs();
    (0..synth::JOINT_GAPS.len())
        .min_by(|a, b| off(a).total_cmp(&off(b)))
        .unwrap_or(0)
}

/// Sounds set off by the changes since the last frame.
pub fn events(before: &Before, now: &Before, train: &Train, step: &Step) -> Vec<Shot> {
    let mut out = Vec::new();
    let speed = train.speed.abs();
    let was = leading_bogies(before.head_s, train, train.speed);
    let is = leading_bogies(now.head_s, train, train.speed);
    for (from, to) in was.into_iter().zip(is) {
        for _ in 0..joints_passed(from, to) {
            let volume = JOINT * (0.35 + 0.65 * speed / V_MAX);
            out.push(Shot::Joint(joint_clip(speed), volume));
        }
    }
    if speed < 0.1 && before.brake >= 0.5 && now.brake < 0.5 {
        out.push(Shot::Release);
    }
    if before.phase != now.phase {
        match (before.phase, now.phase) {
            (_, Some(Phase::Opening | Phase::Closing)) => out.push(Shot::Chime),
            (Some(Phase::Opening), Some(Phase::Boarding))
            | (Some(Phase::Closing), Some(Phase::Running)) => out.push(Shot::Door),
            _ => {}
        }
    }
    if now.caution && !before.caution {
        out.push(Shot::Caution);
    }
    if let Some(time) = now.speeding {
        let beeps = |t: f32| (t / SPEEDING_INTERVAL).floor();
        if before.speeding.is_none_or(|t| beeps(t) != beeps(time)) {
            out.push(Shot::Speeding);
        }
    }
    if let Some(v) = step.buffer_speed {
        out.push(Shot::Buffer(BUFFER * (v / 6.0).clamp(0.15, 1.0)));
    }
    out
}

/// Handles of the one-shot clips.
#[derive(Resource)]
struct Shots {
    joints: Vec<Handle<Clip>>,
    release: Handle<Clip>,
    chime: Handle<Clip>,
    door: Handle<Clip>,
    buffer: Handle<Clip>,
    horn: Handle<Clip>,
    rush: Handle<Clip>,
    caution: Handle<Clip>,
    speeding: Handle<Clip>,
}

#[derive(Resource)]
struct SoundSettings {
    on: bool,
    cutoff: Shared,
}

/// The clips of the announcements, with their lengths (s).
#[derive(Resource, Default)]
struct Voices(HashMap<Message, (Handle<Clip>, f32)>);

/// Marks the announcement that is being spoken.
#[derive(Component)]
struct Speech;

/// Marks the horn while it sounds, so that it is not started twice.
#[derive(Component)]
struct Horn;

/// Adds the sound, except when only a screenshot is taken.
pub fn plugin(app: &mut App) {
    if crate::devshot::requested() {
        return;
    }
    app.add_audio_source::<Clip>()
        .init_resource::<Voices>()
        .add_systems(Startup, setup_sound)
        // The route is there after the start.
        .add_systems(PostStartup, load_voices.run_if(resource_exists::<Route>))
        .add_systems(
            Update,
            update_sound.after(update_camera).run_if(pause::is_running),
        );
}

fn setup_sound(mut commands: Commands, mut clips: ResMut<Assets<Clip>>) {
    let cutoff = Shared::new(OPEN_CUTOFF);
    let mut add_with = |samples: Vec<f32>, looped: bool, pitch: &Shared, cutoff: &Shared| {
        clips.add(Clip {
            samples: samples.into(),
            looped,
            cutoff: cutoff.clone(),
            pitch: pitch.clone(),
        })
    };
    let own = LOOPS.map(|kind| (kind, false));
    let others = OTHER_LOOPS.map(|kind| (kind, true));
    let rain = [(LoopKind::Rain, false), (LoopKind::Wiper, false)];
    for (kind, other) in own.into_iter().chain(others).chain(rain) {
        let mut samples = match kind {
            LoopKind::Hum => synth::hum(),
            LoopKind::Motor => synth::motor(),
            LoopKind::Rolling => synth::rolling(),
            LoopKind::Brake => synth::brake(),
            LoopKind::BrakeSqueal => synth::brake_squeal(),
            LoopKind::CurveSqueal => synth::curve_squeal(),
            LoopKind::Slip => synth::slip(),
            LoopKind::Rain => synth::rain(),
            LoopKind::Wiper => synth::wiper(),
        };
        if other {
            // Out of step with the same clip of our own train, which would sound hollow.
            let half = samples.len() / 2;
            samples.rotate_left(half);
        }
        let pitch = Shared::new(1.0);
        commands.spawn((
            AudioPlayer(add_with(samples, true, &pitch, &cutoff)),
            SoundLoop {
                kind,
                other,
                now: Mix {
                    volume: 0.0,
                    pitch: 1.0,
                },
                pitch,
            },
            PlaybackSettings::ONCE.with_volume(Volume::Linear(0.0)),
        ));
    }
    // The warnings sound inside the cab, so they keep their treble there.
    let open = Shared::new(OPEN_CUTOFF);
    let mut warning = |samples| add_with(samples, false, &Shared::new(1.0), &open);
    let (caution, speeding) = (warning(synth::caution()), warning(synth::speeding()));
    let mut add = |samples| add_with(samples, false, &Shared::new(1.0), &cutoff);
    commands.insert_resource(Shots {
        joints: synth::JOINT_GAPS
            .iter()
            .map(|&gap| add(synth::joint(gap)))
            .collect(),
        release: add(synth::release()),
        chime: add(synth::chime()),
        door: add(synth::door()),
        buffer: add(synth::buffer()),
        horn: add(synth::horn()),
        rush: add(synth::rush()),
        caution,
        speeding,
    });
    commands.insert_resource(SoundSettings { on: true, cutoff });
}

fn load_voices(route: Res<Route>, mut clips: ResMut<Assets<Clip>>, mut voices: ResMut<Voices>) {
    let stations: Vec<String> = stop_points(&route).into_iter().map(|s| s.name).collect();
    let (found, trouble) = announcements::load(Path::new(announcements::DIR), &stations);
    if !trouble.is_empty() {
        warn!("some announcements are missing: {}", trouble.join(", "));
    }
    for (message, samples) in found {
        let length = samples.len() as f32 / SAMPLE_RATE as f32;
        // Loudspeakers inside the train keep their treble there.
        let clip = clips.add(Clip {
            samples: samples.into(),
            looped: false,
            cutoff: Shared::new(OPEN_CUTOFF),
            pitch: Shared::new(1.0),
        });
        voices.0.insert(message, (clip, length));
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn update_sound(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    (track, train, step): (Res<Track>, Res<Train>, Res<Step>),
    controls: Res<Controls>,
    (service, route, choices): (Option<Res<Service>>, Option<Res<Route>>, Res<Settings>),
    (signals, conditions, wipers): (Res<Signals>, Res<Conditions>, Res<Wipers>),
    (rig, other, menu): (Res<CameraRig>, Option<Res<Oncoming>>, Res<Menu>),
    (shots, voices): (Res<Shots>, Res<Voices>),
    mut settings: ResMut<SoundSettings>,
    camera: Single<&Transform, With<Camera3d>>,
    vehicles: Query<&Transform, With<Vehicle>>,
    mut loops: Query<(&mut SoundLoop, Option<&mut AudioSink>)>,
    horns: Query<(), With<Horn>>,
    mut speech: Query<(Entity, Option<&mut AudioSink>), (With<Speech>, Without<SoundLoop>)>,
    (mut before, mut meeting, mut speaker): (Local<Option<Before>>, Local<Meeting>, Local<Speaker>),
) {
    // The settings are heard at once, but have the keys to themselves.
    let pressed = |key| !menu.took_keys && keys.just_pressed(key);
    if pressed(KeyCode::KeyM) {
        settings.on = !settings.on;
    }
    let master = if settings.on {
        MASTER * choices.loudness()
    } else {
        0.0
    };

    let input = controls.drive_input();
    let input = service.as_ref().map_or(input, |s| s.interlock(input));
    let (traction, brake) = applied(&input);
    let speed = train.speed.abs();
    let radius = track.curve_radius(train.leading_s(train.speed));
    let heard = Heard {
        speed,
        traction,
        brake,
        curve_load: speed / curve_speed_limit(radius),
        slips: step.slips,
    };

    let in_cab = rig.view == CameraView::Cab;
    let place = if in_cab {
        CAB_VOLUME
    } else {
        let nearest = vehicles
            .iter()
            .map(|t| t.translation.distance(camera.translation))
            .fold(f32::INFINITY, f32::min);
        distance_gain(nearest)
    };
    settings
        .cutoff
        .set(if in_cab { CAB_CUTOFF } else { OPEN_CUTOFF });
    let gain = master * place;

    let second = route.as_ref().and_then(|r| oncoming::track(r));
    let mut passing = None;
    let mut rush = None;
    if let (Some(mut other), Some(second)) = (other.map(|o| *o), second) {
        if service.as_ref().is_some_and(|s| clock_stands(s.phase)) {
            other.speed = 0.0;
        }
        let trackside = rig.view == CameraView::Trackside;
        let leading = train.leading_s(train.speed);
        let ear = Listener {
            at: camera.translation,
            // From the train, not the camera, which jumps when the view changes.
            velocity: if trackside {
                Vec3::ZERO
            } else {
                track.tangent(leading) * train.speed
            },
        };
        let mut heard = other_heard(&other, second, &ear);
        // The rush belongs to our train, except beside the track.
        let mut rush_place = place;
        if in_cab {
            heard.gain *= CAB_VOLUME;
        } else if trackside {
            rush_place = heard.gain;
        }
        let point = if in_cab || trackside {
            ear.at
        } else {
            track.position(leading)
        };
        let s = second.nearest(point).0;
        rush = meeting
            .update(&other, s, ear.velocity.dot(second.tangent(s)))
            .map(|volume| volume * rush_place);
        passing = Some(heard);
    } else {
        *meeting = Meeting::default();
    }
    let order = service
        .as_ref()
        .and_then(|s| speaker.update(s, time.delta_secs(), |m| voices.0.get(&m).map(|v| v.1)));
    let voice = VOICE * if in_cab { 1.0 } else { WARNING_OUTSIDE };
    let (under, room) = if speaker.needs_room() {
        (UNDER_VOICE, voice)
    } else {
        (1.0, 0.0)
    };
    let own: f32 = LOOPS.iter().map(|&k| loop_mix(k, &heard).volume).sum();
    // What is taken already, for the sounds that only fill what is left.
    let taken = own * place * under + room;
    let others = passing.map_or(0.0, |h| {
        OTHER_LOOPS.iter().map(|&k| other_mix(k, &h).volume).sum()
    });
    let wiper = if in_cab {
        wiper_volume(taken, wipers.pace())
    } else {
        0.0
    };
    let rain = match conditions.weather {
        Weather::Rain => rain_volume(taken + wiper, in_cab),
        _ => 0.0,
    };
    let other_gain = master * room_for_other(taken + wiper + rain, others);

    let ease = damp_factor(EASE_RATE, time.delta_secs());
    let mut has_output = false;
    for (mut sound, sink) in &mut loops {
        let (want, gain) = if matches!(sound.kind, LoopKind::Rain | LoopKind::Wiper) {
            let mix = Mix {
                volume: if sound.kind == LoopKind::Rain {
                    rain
                } else {
                    wiper
                },
                pitch: 1.0,
            };
            (mix, master)
        } else if !sound.other {
            (loop_mix(sound.kind, &heard), gain * under)
        } else if let Some(passing) = &passing {
            (other_mix(sound.kind, passing), other_gain)
        } else {
            (sound.now, 0.0)
        };
        sound.now.volume += (want.volume * gain - sound.now.volume) * ease;
        sound.now.pitch += (want.pitch - sound.now.pitch) * ease;
        sound.pitch.set(sound.now.pitch);
        if let Some(mut sink) = sink {
            has_output = true;
            sink.set_volume(Volume::Linear(sound.now.volume));
        }
    }

    let expected = service.as_ref().and_then(|s| signals.ahead(s.leg, &train));
    let over = route
        .as_ref()
        .and_then(|r| r.limit_at(&train))
        .is_some_and(|limit| is_speeding(train.speed, limit));
    let sped = before.as_ref().and_then(|b| b.speeding);
    let now = Before {
        head_s: train.head_s,
        brake,
        phase: service.as_ref().map(|s| s.phase),
        caution: matches!(
            expected,
            Some((DistantAspect::ExpectStop | DistantAspect::ExpectReduced, _))
        ),
        speeding: over.then(|| sped.map_or(0.0, |t| t + time.delta_secs())),
    };
    let last = before.replace(now).unwrap_or(now);
    // Unlike the short sounds, the voice follows the volume while it speaks.
    for (entity, sink) in &mut speech {
        if order.is_some() {
            commands.entity(entity).despawn();
        } else if let Some(mut sink) = sink {
            sink.set_volume(Volume::Linear(voice * master));
        }
    }
    if let Some(Order::Start(message)) = order
        && has_output
        && let Some((clip, _)) = voices.0.get(&message)
    {
        commands.spawn((
            Speech,
            AudioPlayer(clip.clone()),
            PlaybackSettings::DESPAWN.with_volume(Volume::Linear(voice * master)),
        ));
    }
    // Without a sound device one-shots would never finish, and pile up.
    if !has_output || master == 0.0 {
        return;
    }
    // Relative to `gain`: the warnings do not depend on how far away the camera is.
    let warning = if in_cab { 1.0 } else { WARNING_OUTSIDE } / place.max(0.01);
    let play = |clip: &Handle<Clip>, volume: f32| {
        (
            AudioPlayer(clip.clone()),
            PlaybackSettings::DESPAWN.with_volume(Volume::Linear(volume * gain)),
        )
    };
    for shot in events(&last, &now, &train, &step) {
        commands.spawn(match shot {
            Shot::Joint(i, volume) => play(&shots.joints[i], volume),
            Shot::Release => play(&shots.release, RELEASE),
            Shot::Chime => play(&shots.chime, CHIME),
            Shot::Door => play(&shots.door, DOOR),
            Shot::Buffer(volume) => play(&shots.buffer, volume),
            Shot::Caution => play(&shots.caution, CAUTION * warning),
            Shot::Speeding => play(&shots.speeding, SPEEDING * warning),
        });
    }
    if let Some(volume) = rush {
        commands.spawn(play(&shots.rush, volume / place.max(0.01)));
    }
    if pressed(KeyCode::KeyH) && horns.is_empty() {
        commands.spawn((Horn, play(&shots.horn, HORN)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::Grip;
    use crate::train::{start_head, step_train};

    fn volume(kind: LoopKind, h: &Heard) -> f32 {
        loop_mix(kind, h).volume
    }

    fn train_at(head_s: f32, speed: f32) -> Train {
        Train { head_s, speed }
    }

    fn at(head_s: f32) -> Before {
        Before {
            head_s,
            brake: 0.0,
            phase: Some(Phase::Running),
            caution: false,
            speeding: None,
        }
    }

    fn full_throttle() -> DriveInput {
        DriveInput {
            throttle: 1.0,
            brake: 0.0,
            emergency: false,
            reverser: Reverser::Forward,
        }
    }

    #[test]
    fn only_the_hum_is_heard_at_a_stand() {
        // As with open doors: the interlock applies the brake and cuts traction.
        let held = Heard {
            brake: 1.0,
            ..default()
        };
        for kind in LOOPS {
            assert_eq!(volume(kind, &held) > 0.0, kind == LoopKind::Hum, "{kind:?}");
        }
    }

    #[test]
    fn traction_and_brake_are_those_the_train_gets() {
        assert_eq!(applied(&full_throttle()), (1.0, 0.0));
        let braking = DriveInput {
            brake: 0.5,
            ..full_throttle()
        };
        assert_eq!(applied(&braking), (0.0, 0.5));
        let neutral = DriveInput {
            reverser: Reverser::Neutral,
            ..full_throttle()
        };
        assert_eq!(applied(&neutral), (0.0, 0.0));
        let emergency = DriveInput {
            emergency: true,
            ..full_throttle()
        };
        assert_eq!(applied(&emergency), (0.0, 1.0));
    }

    #[test]
    fn motor_and_rolling_rise_with_speed_and_load() {
        let coast = |speed: f32| Heard { speed, ..default() };
        for kind in [LoopKind::Motor, LoopKind::Rolling] {
            let (slow, fast) = (loop_mix(kind, &coast(8.0)), loop_mix(kind, &coast(30.0)));
            assert!(
                fast.volume > slow.volume && fast.pitch > slow.pitch,
                "{kind:?}"
            );
        }
        let pulling = Heard {
            traction: 1.0,
            ..coast(8.0)
        };
        assert!(volume(LoopKind::Motor, &pulling) > 2.0 * volume(LoopKind::Motor, &coast(8.0)));
    }

    #[test]
    fn squeals_need_their_cause() {
        let h = |speed: f32, brake: f32, curve_load: f32| Heard {
            speed,
            brake,
            curve_load,
            ..default()
        };
        assert!(volume(LoopKind::BrakeSqueal, &h(3.0, 1.0, 0.0)) > 0.0);
        assert_eq!(volume(LoopKind::BrakeSqueal, &h(3.0, 0.0, 0.0)), 0.0);
        assert_eq!(volume(LoopKind::BrakeSqueal, &h(20.0, 1.0, 0.0)), 0.0);
        assert_eq!(volume(LoopKind::CurveSqueal, &h(20.0, 0.0, 0.99)), 0.0);
        assert!(volume(LoopKind::CurveSqueal, &h(25.0, 0.0, 1.1)) > 0.0);
        let slipping = Heard {
            slips: true,
            ..h(20.0, 1.0, 0.0)
        };
        assert!(volume(LoopKind::Slip, &slipping) > 0.0);
        assert_eq!(volume(LoopKind::Slip, &h(20.0, 1.0, 0.0)), 0.0);
    }

    #[test]
    fn everything_at_once_does_not_overload_the_output() {
        let mut worst = 0.0_f32;
        for i in 0..=100 {
            for (traction, brake) in [(1.0, 0.0), (0.0, 1.0)] {
                let h = Heard {
                    speed: V_MAX * i as f32 / 100.0,
                    traction,
                    brake,
                    curve_load: 2.0,
                    // At speed the motors are too weak to spin the wheels.
                    slips: brake > 0.0 || i < 50,
                };
                worst = worst.max(LOOPS.iter().map(|&k| volume(k, &h)).sum());
            }
        }
        // The horn may come on top, or both warnings.
        let peak = synth::PEAK * MASTER * (worst + HORN.max(CAUTION + SPEEDING));
        assert!(peak <= 1.0, "{peak}");
        // The other train only fills what is left, and the rush is no louder than the horn.
        let heard = OtherHeard {
            speed: V_MAX,
            gain: 1.0,
            doppler: 1.0,
        };
        let other: f32 = OTHER_LOOPS
            .iter()
            .map(|&k| other_mix(k, &heard).volume)
            .sum();
        for i in 0..=100 {
            let own = worst * i as f32 / 100.0;
            let wiper = wiper_volume(own, 1.0);
            for rain in [
                0.0,
                rain_volume(own, false),
                rain_volume(own, true),
                wiper,
                wiper + rain_volume(own + wiper, true),
            ] {
                let both = own + rain + other * room_for_other(own + rain, other);
                let peak = synth::PEAK * MASTER * (both + HORN.max(RUSH));
                assert!(peak <= 1.0001, "{peak} with our own at {own}, rain {rain}");
            }
        }
        assert!(room_for_other(worst, other) > 0.0);
        // The voice turns the train down, and the rest fills what is left, also with the horn.
        let taken = worst * UNDER_VOICE + VOICE;
        let wiper = wiper_volume(taken, 1.0);
        let rain = rain_volume(taken + wiper, true);
        let all = taken + wiper + rain;
        let peak = synth::PEAK * MASTER * (all + other * room_for_other(all, other) + HORN);
        assert!(peak <= 1.0001, "{peak} with the voice");
    }

    const OURS: f32 = 90.0 / 3.6;
    const THEIRS: f32 = 100.0 / 3.6;

    /// The other track, straight and 4.5 m to the right of ours.
    fn beside() -> Track {
        Track::open_line(&[Vec3::X * 4.5, Vec3::new(4.5, 0.0, -4000.0)])
    }

    /// One pass at `dt` per frame as (seconds, heard, eased pitch factor, eased gain). The
    /// listener drives at `speed` in the cab; the other train meets it after 10 s.
    fn pass(speed: f32, theirs: f32, dt: f32) -> Vec<(f32, OtherHeard, f32, f32)> {
        let track = beside();
        let ease = damp_factor(EASE_RATE, dt);
        let (mut pitch, mut gain) = (None, 0.0);
        (0..(23.0 / dt) as usize)
            .map(|i| {
                let t = i as f32 * dt - 10.0;
                let ear = Listener {
                    at: Vec3::new(0.0, 3.0, -2000.0 - speed * t),
                    velocity: Vec3::NEG_Z * speed,
                };
                let front = 2000.0 + theirs * t;
                let other = Oncoming {
                    front_s: if theirs < 0.0 {
                        front
                    } else {
                        front - train_length()
                    },
                    speed: theirs,
                };
                let heard = other_heard(&other, &track, &ear);
                let eased = pitch.get_or_insert(heard.doppler);
                *eased += (heard.doppler - *eased) * ease;
                gain += (heard.gain - gain) * ease;
                (t, heard, *eased, gain)
            })
            .collect()
    }

    #[test]
    fn the_pitch_falls_and_the_volume_peaks_as_the_other_train_passes() {
        for (speed, theirs) in [(OURS, -THEIRS), (-OURS, THEIRS), (0.0, -THEIRS)] {
            for fps in [30.0, 60.0, 144.0] {
                let run = pass(speed, theirs, 1.0 / fps);
                let beside = train_length() / (speed - theirs).abs();
                let mut largest = 0.0_f32;
                for w in run.windows(2) {
                    let ((_, a, pa, _), (t, b, pb, _)) = (w[0], w[1]);
                    assert!(b.doppler <= a.doppler + 1e-3, "pitch rises at {t}");
                    if t < 0.0 {
                        assert!(b.gain >= a.gain - 1e-4, "quieter at {t}");
                    } else if t > beside + 1.0 / fps {
                        assert!(b.gain <= a.gain + 1e-4, "louder at {t}");
                    } else {
                        assert_eq!(b.gain, 1.0, "at {t}");
                    }
                    largest = largest.max(pa - pb);
                }
                // Under a semitone per frame even at 30 fps.
                assert!(largest < 1.7 / fps, "step of {largest} at {fps} fps");
                let middle = run.iter().find(|r| r.0 > beside / 2.0).unwrap();
                assert!((middle.1.doppler - 1.0).abs() < 0.002);
                assert!((middle.2 - 1.0).abs() < 0.01, "{}", middle.2);
            }
        }
    }

    #[test]
    fn the_pitch_follows_the_speed_of_sound() {
        let run = pass(OURS, -THEIRS, 1.0 / 60.0);
        let together = OURS + THEIRS;
        for (got, parting) in [(run[300].1, -together), (run[run.len() - 1].1, together)] {
            let want = SOUND_SPEED / (SOUND_SPEED + parting);
            assert!((got.doppler / want - 1.0).abs() < 0.01, "{got:?} vs {want}");
        }
        assert!((run[300].1.doppler - 1.18).abs() < 0.01);
        assert!((run[run.len() - 1].1.doppler - 0.87).abs() < 0.01);
        // The same speed the same way changes nothing.
        let ear = Listener {
            at: Vec3::ZERO,
            velocity: Vec3::X * 20.0,
        };
        assert_eq!(doppler(&ear, Vec3::X * 100.0, Vec3::X * 20.0), 1.0);
    }

    #[test]
    fn the_real_curves_do_not_make_the_pitch_waver() {
        let dir = std::path::Path::new(crate::route::ASSET_DIR);
        let (track, route) = crate::route::load_route(dir).unwrap();
        let second = oncoming::track(&route).unwrap();
        // The train is beside the driver at every place along the line.
        let mut s = 200.0;
        while s < track.length() - 200.0 {
            let ear = Listener {
                at: track.position(s) + Vec3::Y * 3.0,
                velocity: track.tangent(s) * OURS,
            };
            let other = Oncoming {
                front_s: second.nearest(ear.at).0 - train_length() / 2.0,
                speed: -THEIRS,
            };
            let heard = other_heard(&other, second, &ear);
            assert!((heard.doppler - 1.0).abs() < 0.01, "{heard:?} at {s}");
            s += 0.7;
        }
    }

    #[test]
    fn the_other_train_is_silent_at_a_stand() {
        let heard = OtherHeard {
            speed: 0.0,
            gain: 1.0,
            doppler: 1.0,
        };
        for kind in OTHER_LOOPS {
            assert_eq!(other_mix(kind, &heard).volume, 0.0);
        }
    }

    /// Rushes heard as the front of the other train comes towards us from 200 m away.
    fn rushes(ours: f32, theirs: f32, dt: f32, seconds: f32) -> Vec<f32> {
        let mut meeting = Meeting::default();
        let dir = if theirs == 0.0 { -1.0 } else { theirs.signum() };
        let start = 2000.0 - dir * 200.0;
        (0..(seconds / dt) as usize)
            .filter_map(|i| {
                let t = i as f32 * dt;
                let front = start + theirs * t;
                let other = Oncoming {
                    front_s: if dir < 0.0 {
                        front
                    } else {
                        front - train_length()
                    },
                    speed: theirs,
                };
                meeting.update(&other, 2000.0 + ours * t, ours)
            })
            .collect()
    }

    #[test]
    fn air_rushes_once_for_the_front_and_softer_for_the_rear() {
        for dt in [1.0 / 30.0, 1.0 / 60.0, 1.0 / 144.0] {
            // Both ways, and past a train or a camera that stands still.
            for (ours, theirs) in [(OURS, -THEIRS), (-20.0, THEIRS), (0.0, -THEIRS)] {
                let heard = rushes(ours, theirs, dt, 30.0);
                let front = rush_volume(ours.abs() + theirs.abs());
                assert_eq!(heard.len(), 2, "{heard:?} for {ours} and {theirs}");
                assert!((heard[0] - front).abs() < 1e-4 && heard[1] < 0.5 * front);
            }
            assert!(rushes(OURS, 0.0, dt, 30.0).is_empty(), "it stands");
            assert!(rushes(1.0, -2.0, dt, 200.0).is_empty(), "too slow");
        }
        assert!(rush_volume(50.0) > 1.5 * rush_volume(30.0));
    }

    #[test]
    fn no_rush_when_a_train_is_moved_or_turns_round() {
        let other = |front_s: f32| Oncoming {
            front_s,
            speed: -THEIRS,
        };
        let mut meeting = Meeting::default();
        assert_eq!(meeting.update(&other(3000.0), 2000.0, OURS), None);
        // Put on the far side of us, and back again.
        assert_eq!(meeting.update(&other(1900.0), 2000.0, OURS), None);
        assert_eq!(meeting.update(&other(2001.0), 2000.0, OURS), None);
        assert!(meeting.update(&other(1999.0), 2000.0, OURS).is_some());
        // We reverse, so that our leading end is now the other one, further along its way.
        let tail = 2000.0 - train_length();
        assert_eq!(meeting.update(&other(1998.0), tail, -1.0), None);
        assert_eq!(meeting.update(&other(tail + 1.0), tail, -1.0), None);
        assert_eq!(meeting.update(&other(tail - 1.0), tail, -1.0), None);
        // A new leg: it meets us again.
        assert_eq!(meeting.update(&other(3000.0), 2000.0, OURS), None);
        assert_eq!(meeting.update(&other(2001.0), 2000.0, OURS), None);
        assert!(meeting.update(&other(1999.0), 2000.0, OURS).is_some());
    }

    /// The real system without a sound device.
    fn quiet_app() -> App {
        let dir = std::path::Path::new(crate::route::ASSET_DIR);
        let (track, route) = crate::route::load_route(dir).unwrap();
        let eye = track.position(2000.0) + Vec3::Y * 3.0;
        let mut rig = CameraRig::default();
        rig.view = CameraView::Cab;
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
                Duration::from_millis(16),
            ))
            .init_asset::<Clip>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<Conditions>()
            .init_resource::<Controls>()
            .init_resource::<Signals>()
            .init_resource::<Step>()
            .init_resource::<Wipers>()
            .init_resource::<Settings>()
            .init_resource::<Menu>()
            .insert_resource(rig)
            .insert_resource(track)
            .insert_resource(route)
            .insert_resource(train_at(2000.0, OURS))
            .init_resource::<Voices>()
            .add_systems(Startup, setup_sound)
            .add_systems(Update, update_sound);
        app.world_mut()
            .spawn((Camera3d::default(), Transform::from_translation(eye)));
        app
    }

    /// Volumes of all loops of one train after they have settled.
    fn settled(app: &mut App, other: bool) -> Vec<f32> {
        for _ in 0..120 {
            app.update();
        }
        let world = app.world_mut();
        let mut loops = world.query::<&SoundLoop>();
        loops
            .iter(world)
            .filter(|l| l.other == other)
            .map(|l| l.now.volume)
            .collect()
    }

    #[test]
    fn the_other_train_is_heard_when_it_exists_and_never_changes_our_own() {
        let mut app = quiet_app();
        let own = settled(&mut app, false);
        assert_eq!(settled(&mut app, true), [0.0; 2], "no other train yet");

        let front_s = {
            let route = app.world().resource::<Route>();
            let place = app.world().resource::<Track>().position(2000.0);
            oncoming::track(route).unwrap().nearest(place).0 - 50.0
        };
        let other = |speed: f32| Oncoming { front_s, speed };
        app.insert_resource(other(-THEIRS));
        assert!(settled(&mut app, true).iter().all(|&v| v > 0.05));
        assert_eq!(settled(&mut app, false), own);

        app.insert_resource(other(0.0));
        assert!(settled(&mut app, true).iter().all(|&v| v < 1e-4), "stands");

        app.insert_resource(other(-THEIRS));
        let service = Service::new(
            app.world().resource::<Route>(),
            crate::service::Section::North,
            crate::service::Leg::Outbound,
        );
        app.insert_resource(service.unwrap());
        assert!(
            settled(&mut app, true).iter().all(|&v| v < 1e-4),
            "briefing"
        );
        app.world_mut().remove_resource::<Service>();
        assert!(settled(&mut app, true).iter().all(|&v| v > 0.05));

        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyM);
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .clear();
        assert!(settled(&mut app, true).iter().all(|&v| v < 1e-4), "muted");

        app.world_mut().remove_resource::<Oncoming>();
        assert!(settled(&mut app, true).iter().all(|&v| v < 1e-4), "gone");
    }

    #[test]
    fn rain_is_heard_only_when_it_rains_and_m_mutes_it() {
        let mut app = quiet_app();
        app.world_mut().resource_mut::<Train>().speed = 0.0;
        let volume = |app: &mut App| {
            settled(app, false);
            let world = app.world_mut();
            let mut loops = world.query::<&SoundLoop>();
            let mut rain = loops.iter(world).filter(|l| l.kind == LoopKind::Rain);
            rain.next().unwrap().now.volume
        };
        assert_eq!(volume(&mut app), 0.0);
        app.insert_resource(Conditions::parse(None, Some("rain")));
        assert!(volume(&mut app) > 0.1);
        // Not from within the settings.
        app.insert_resource(Menu::opened());
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyM);
        app.update();
        app.insert_resource(ButtonInput::<KeyCode>::default());
        assert!(volume(&mut app) > 0.1);
        app.insert_resource(Menu::default());
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyM);
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .clear();
        assert!(volume(&mut app) < 1e-4);
    }

    #[test]
    fn the_train_is_quieter_while_the_voice_speaks() {
        let mut app = quiet_app();
        let loud = settled(&mut app, false);
        let mut service = Service::new(
            app.world().resource::<Route>(),
            crate::service::Section::Whole,
            crate::service::Leg::Outbound,
        )
        .unwrap();
        // Under way, so that the brakes are off.
        service.phase = Phase::Running;
        app.insert_resource(service);
        let next = Message::Next {
            station: 1,
            last: false,
        };
        let voices = HashMap::from([(next, (Handle::default(), 2.0))]);
        app.insert_resource(Voices(voices));
        assert_eq!(settled(&mut app, false), loud);
        app.world_mut().resource_mut::<Service>().at = 1;
        // Announced after 3 s, for 2 s.
        settled(&mut app, false);
        for (now, before) in settled(&mut app, false).iter().zip(&loud) {
            assert!((now - before * UNDER_VOICE).abs() < 1e-3);
        }
        settled(&mut app, false);
        for (now, before) in settled(&mut app, false).iter().zip(&loud) {
            assert!((now - before).abs() < 1e-3);
        }
    }

    #[test]
    fn the_wiper_is_heard_while_it_moves_and_only_in_the_cab() {
        use crate::wipers::Setting;
        let mut app = quiet_app();
        app.world_mut().resource_mut::<Train>().speed = 0.0;
        app.add_systems(Update, crate::wipers::run.before(update_sound));
        // The loudest over two seconds.
        let volume = |app: &mut App| {
            settled(app, false);
            (0..125).fold(0.0_f32, |most, _| {
                app.update();
                let world = app.world_mut();
                let mut loops = world.query::<&SoundLoop>();
                let mut wiper = loops.iter(world).filter(|l| l.kind == LoopKind::Wiper);
                most.max(wiper.next().unwrap().now.volume)
            })
        };
        assert_eq!(volume(&mut app), 0.0);
        app.insert_resource(Wipers::switched(Setting::Fast));
        assert!(volume(&mut app) > 0.05);
        app.world_mut().resource_mut::<CameraRig>().view = CameraView::Chase;
        assert!(volume(&mut app) < 1e-3);
    }

    #[test]
    fn distance_makes_it_quieter() {
        assert_eq!((distance_gain(0.0), distance_gain(15.0)), (1.0, 1.0));
        assert!(distance_gain(30.0) < 0.5 && distance_gain(60.0) < distance_gain(30.0));
    }

    #[test]
    fn joints_are_counted_at_any_frame_rate_both_ways() {
        for dt in [1.0 / 30.0, 1.0 / 144.0] {
            for speed in [30.0_f32, -20.0] {
                let mut s = 2010.0;
                let mut count = 0;
                for _ in 0..(20.0 / dt) as usize {
                    let next = s + speed * dt;
                    let train = train_at(next, speed);
                    count += events(&at(s), &at(next), &train, &Step::default()).len();
                    s = next;
                }
                // Two bogies, one joint every 25 m.
                let expected = 2.0 * speed.abs() * 20.0 / RAIL_LENGTH;
                assert!(
                    (count as f32 - expected).abs() <= 2.0,
                    "{count} vs {expected}"
                );
            }
        }
    }

    #[test]
    fn a_restart_does_not_rattle_over_joints() {
        assert_eq!(joints_passed(3000.0, start_head()), 0);
        assert_eq!(joints_passed(24.9, 25.1), 1);
        assert_eq!(joints_passed(25.1, 24.9), 1);
    }

    #[test]
    fn joint_rhythm_follows_the_speed() {
        assert_eq!(joint_clip(V_MAX), 0);
        assert_eq!(joint_clip(1.0), synth::JOINT_GAPS.len() - 1);
        assert!(joint_clip(20.0) < joint_clip(8.0));
    }

    #[test]
    fn doors_and_brakes_make_their_sounds_once() {
        let train = train_at(1390.0, 0.0);
        let state = |phase: Phase, brake: f32| Before {
            head_s: 1390.0,
            brake,
            phase: Some(phase),
            ..at(1390.0)
        };
        let heard = |a: Before, b: Before| events(&a, &b, &train, &Step::default());
        use Phase::*;
        assert_eq!(
            heard(state(Running, 1.0), state(Opening, 1.0)),
            [Shot::Chime]
        );
        assert_eq!(
            heard(state(Opening, 1.0), state(Boarding, 1.0)),
            [Shot::Door]
        );
        assert_eq!(heard(state(Boarding, 1.0), state(Ready, 1.0)), []);
        assert_eq!(heard(state(Ready, 1.0), state(Closing, 1.0)), [Shot::Chime]);
        // The interlock lets go of the brakes as the doors shut.
        assert_eq!(
            heard(state(Closing, 1.0), state(Running, 0.0)),
            [Shot::Release, Shot::Door]
        );
        assert_eq!(heard(state(Running, 0.0), state(Running, 0.0)), []);
        // Restart while boarding.
        assert_eq!(heard(state(Boarding, 1.0), state(Briefing, 1.0)), []);
    }

    #[test]
    fn caution_sounds_once_and_speeding_repeats() {
        let train = train_at(2010.0, 0.0);
        let count = |now: Before, seconds: f32, dt: f32| {
            let mut before = at(2010.0);
            let mut out = Vec::new();
            for i in 0..(seconds / dt).round() as usize {
                let now = Before {
                    speeding: now.speeding.map(|_| i as f32 * dt),
                    ..now
                };
                out.extend(events(&before, &now, &train, &Step::default()));
                before = now;
            }
            out
        };
        for dt in [1.0 / 30.0, 1.0 / 144.0] {
            let caution = Before {
                caution: true,
                ..at(2010.0)
            };
            assert_eq!(count(caution, 5.0, dt), [Shot::Caution]);
            let speeding = Before {
                speeding: Some(0.0),
                ..at(2010.0)
            };
            assert_eq!(count(speeding, 3.5, dt), [Shot::Speeding; 4]);
            assert_eq!(count(at(2010.0), 5.0, dt), []);
        }
    }

    #[test]
    fn buffer_is_heard_once_and_louder_when_faster() {
        let track = Track::open_line(&[Vec3::ZERO, Vec3::new(0.0, 0.0, -1000.0)]);
        let hit = |speed: f32| -> Vec<f32> {
            let mut train = train_at(997.0, speed);
            let mut out = Vec::new();
            for _ in 0..200 {
                let was = at(train.head_s);
                let step = step_train(&track, &mut train, &full_throttle(), Grip::Dry, 0.02);
                for shot in events(&was, &at(train.head_s), &train, &step) {
                    if let Shot::Buffer(v) = shot {
                        out.push(v);
                    }
                }
            }
            out
        };
        let (soft, hard) = (hit(1.0), hit(5.0));
        assert_eq!((soft.len(), hard.len()), (1, 1));
        assert!(hard[0] > soft[0]);
    }

    #[test]
    fn clips_end_or_repeat() {
        let clip = |looped: bool| Clip {
            samples: vec![0.1, 0.2, 0.3].into(),
            looped,
            cutoff: Shared::new(OPEN_CUTOFF),
            pitch: Shared::new(1.0),
        };
        assert_eq!(clip(false).decoder().count(), 3);
        assert_eq!(clip(true).decoder().take(1000).count(), 1000);
    }

    #[test]
    fn pitch_changes_while_playing() {
        // 100 Hz for one second, looped.
        let samples: Vec<f32> = (0..SAMPLE_RATE)
            .map(|i| (std::f32::consts::TAU * 100.0 * i as f32 / SAMPLE_RATE as f32).sin())
            .collect();
        let clip = Clip {
            samples: samples.into(),
            looped: true,
            cutoff: Shared::new(OPEN_CUTOFF),
            pitch: Shared::new(1.0),
        };
        let mut reader = clip.decoder();
        let mut last = 0.0;
        for pitch in [1.0, 0.2, 2.0] {
            clip.pitch.set(pitch);
            let mut cycles = 0;
            for _ in 0..SAMPLE_RATE {
                let s = reader.next().unwrap();
                // A click would be a step larger than the wave itself makes.
                assert!((s - last).abs() < 0.04, "step at pitch {pitch}");
                cycles += (last < 0.0 && s >= 0.0) as i32;
                last = s;
            }
            assert!(
                (cycles as f32 - 100.0 * pitch).abs() <= 2.0,
                "{cycles} at {pitch}"
            );
        }
    }

    #[test]
    fn the_cab_loses_treble_but_keeps_bass() {
        let rms = |freq: f32, cutoff: f32| {
            let samples: Vec<f32> = (0..SAMPLE_RATE)
                .map(|i| (std::f32::consts::TAU * freq * i as f32 / SAMPLE_RATE as f32).sin())
                .collect();
            let clip = Clip {
                samples: samples.into(),
                looped: false,
                cutoff: Shared::new(OPEN_CUTOFF),
                pitch: Shared::new(1.0),
            };
            clip.cutoff.set(cutoff);
            let n = SAMPLE_RATE as f32;
            (clip.decoder().map(|s| s * s).sum::<f32>() / n).sqrt()
        };
        assert!(rms(100.0, CAB_CUTOFF) > 0.95 * rms(100.0, OPEN_CUTOFF));
        assert!(rms(4000.0, CAB_CUTOFF) < 0.35 * rms(4000.0, OPEN_CUTOFF));
    }
}
