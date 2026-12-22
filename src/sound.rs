//! Plays the generated sounds. Loops run all the time and only change volume and pitch with
//! the state of the train; one-shots are started by events. What is heard is decided in pure
//! functions (`loop_mix`, `events`); `docs/plan-sound.md` has the reasoning.

use std::num::NonZero;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use bevy::audio::{AddAudioSource, ChannelCount, Decodable, SampleRate, Source, Volume};
use bevy::prelude::*;

use crate::camera::{CameraRig, CameraView, damp_factor, update_camera};
use crate::controls::Controls;
use crate::physics::{BRAKE_INTERLOCK, DriveInput, MAX_DT, Reverser, V_MAX, curve_speed_limit};
use crate::route::Route;
use crate::service::{Phase, Service, is_speeding};
use crate::signals::{DistantAspect, Signals};
use crate::synth::{self, SAMPLE_RATE};
use crate::track::Track;
use crate::train::{
    CARRIAGE_BOGIE_HALF, CARRIAGE_LENGTH, LOCO_BOGIE_HALF, LOCO_LENGTH, Step, Train, Vehicle,
    WHEELBASE,
};

// Volumes, all relative to `MASTER`. The loops' maxima are chosen so that they never add up
// to more than the output can take.
const MASTER: f32 = 0.7;
const HUM: f32 = 0.08;
const MOTOR: f32 = 0.34;
const ROLLING: f32 = 0.45;
const BRAKE: f32 = 0.16;
const BRAKE_SQUEAL: f32 = 0.07;
const CURVE_SQUEAL: f32 = 0.14;
/// Rail joints; 0 turns them off, as on welded rail.
const JOINT: f32 = 0.30;
const RELEASE: f32 = 0.25;
const CHIME: f32 = 0.30;
const DOOR: f32 = 0.40;
const HORN: f32 = 0.50;
const BUFFER: f32 = 0.90;
const CAUTION: f32 = 0.22;
const SPEEDING: f32 = 0.16;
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
}

const LOOPS: [LoopKind; 6] = [
    LoopKind::Hum,
    LoopKind::Motor,
    LoopKind::Rolling,
    LoopKind::Brake,
    LoopKind::BrakeSqueal,
    LoopKind::CurveSqueal,
];

/// Volume and pitch (playback speed) of a loop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mix {
    pub volume: f32,
    pub pitch: f32,
}

#[derive(Component)]
pub struct SoundLoop {
    kind: LoopKind,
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
        LoopKind::CurveSqueal => {
            let excess = ((h.curve_load - 1.0) / 0.2).clamp(0.0, 1.0);
            (CURVE_SQUEAL * excess, 0.95 + 0.1 * excess)
        }
    };
    Mix { volume, pitch }
}

/// Loudness of the train at a distance (m).
pub fn distance_gain(distance: f32) -> f32 {
    (FULL_VOLUME_DISTANCE / distance.max(FULL_VOLUME_DISTANCE)).powf(1.2)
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
    caution: Handle<Clip>,
    speeding: Handle<Clip>,
}

#[derive(Resource)]
struct SoundSettings {
    on: bool,
    cutoff: Shared,
}

/// Marks the horn while it sounds, so that it is not started twice.
#[derive(Component)]
struct Horn;

/// Adds the sound, except when only a screenshot is taken.
pub fn plugin(app: &mut App) {
    if crate::devshot::requested() {
        return;
    }
    app.add_audio_source::<Clip>()
        .add_systems(Startup, setup_sound)
        .add_systems(Update, update_sound.after(update_camera));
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
    for kind in LOOPS {
        let samples = match kind {
            LoopKind::Hum => synth::hum(),
            LoopKind::Motor => synth::motor(),
            LoopKind::Rolling => synth::rolling(),
            LoopKind::Brake => synth::brake(),
            LoopKind::BrakeSqueal => synth::brake_squeal(),
            LoopKind::CurveSqueal => synth::curve_squeal(),
        };
        let pitch = Shared::new(1.0);
        commands.spawn((
            AudioPlayer(add_with(samples, true, &pitch, &cutoff)),
            SoundLoop {
                kind,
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
        caution,
        speeding,
    });
    commands.insert_resource(SoundSettings { on: true, cutoff });
}

#[allow(clippy::too_many_arguments)]
fn update_sound(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    (track, train, step): (Res<Track>, Res<Train>, Res<Step>),
    controls: Res<Controls>,
    (service, route): (Option<Res<Service>>, Option<Res<Route>>),
    signals: Res<Signals>,
    rig: Res<CameraRig>,
    shots: Res<Shots>,
    mut settings: ResMut<SoundSettings>,
    camera: Single<&Transform, With<Camera3d>>,
    vehicles: Query<&Transform, With<Vehicle>>,
    mut loops: Query<(&mut SoundLoop, &mut AudioSink)>,
    horns: Query<(), With<Horn>>,
    mut before: Local<Option<Before>>,
) {
    if keys.just_pressed(KeyCode::KeyM) {
        settings.on = !settings.on;
    }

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
    let gain = if settings.on { MASTER * place } else { 0.0 };

    let ease = damp_factor(EASE_RATE, time.delta_secs());
    let mut has_output = false;
    for (mut sound, mut sink) in &mut loops {
        has_output = true;
        let want = loop_mix(sound.kind, &heard);
        sound.now.volume += (want.volume * gain - sound.now.volume) * ease;
        sound.now.pitch += (want.pitch - sound.now.pitch) * ease;
        sink.set_volume(Volume::Linear(sound.now.volume));
        sound.pitch.set(sound.now.pitch);
    }

    let expected = service.as_ref().and_then(|s| signals.ahead(s.leg, &train));
    let over = route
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
    // Without a sound device one-shots would never finish, and pile up.
    if !has_output || !settings.on {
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
    if keys.just_pressed(KeyCode::KeyH) && horns.is_empty() {
        commands.spawn((Horn, play(&shots.horn, HORN)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
                };
                worst = worst.max(LOOPS.iter().map(|&k| volume(k, &h)).sum());
            }
        }
        // Clips peak at 0.9; the horn may come on top, or both warnings.
        let peak = 0.9 * MASTER * (worst + HORN.max(CAUTION + SPEEDING));
        assert!(peak <= 1.0, "{peak}");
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
                let step = step_train(&track, &mut train, &full_throttle(), 0.02);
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
