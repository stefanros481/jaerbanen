# Plan: Sound

## Context
The train runs a full service between Stavanger and Mariero, but the game is silent. Sound should do two jobs: make the train feel heavy and fast, and tell the player things the HUD now has to say (doors closing, brakes on, too fast into a curve).

Bevy's audio is already compiled in (the default `audio` feature), so no new dependency is needed. The API points below were checked in the source of `bevy_audio` 0.20.1.

## Open decisions (defaults used below)
1. **Where the sounds come from: generated in code**, like the 3D models. No files, no licences to track, every sound can be tuned with a number and tested. The price is realism: an electric motor, hum, hiss and chimes suit this well, while horn and brake squeal will sound more stylised than a recording. Because each sound is a plain clip behind one function, any of them can be replaced by a recording later. (Alternative: free recordings, which need licence credits and careful looping.)
2. **Rail joints: included, quietly.** A main line like this one probably has welded rail, which makes no clickety-clack (not checked). The rhythm gives a strong sense of speed, so it is included, with one constant to turn it off.

## Branching
Branch `feat/sound` from `main`. This plan is its first own commit, after the fix that clears buildings from the platforms.

## The sounds
| Sound | Type | Driven by |
|---|---|---|
| Electrical hum | loop | always on, faint. Built on 16.7 Hz harmonics (33, 100, 167 Hz), the Norwegian railway supply frequency |
| Traction motor | loop | pitch from speed, volume from traction actually applied |
| Rolling and wind | loop (filtered noise) | volume and pitch from speed |
| Brake | loop (hiss plus squeal) | brake level times speed; the squeal only below about 25 km/h |
| Curve squeal | loop | speed above the curve limit at the leading end |
| Rail joint | one-shot, "da-dum" | each joint (every 25 m) passed by a bogie of the leading vehicle |
| Brake release | one-shot hiss | brake let go at standstill |
| Door chime | one-shot, two tones | doors start to open or close |
| Doors | one-shot | doors reach fully open or closed |
| Horn | one-shot, two-tone | `H` |
| Buffer | one-shot thump | `Step::buffer_speed`, louder with speed |

At top speed two bogies pass 1.3 joints per second each, so at most about 3 joint sounds per second.

Motor and brake follow what the train really does, not the levers: while the doors hold the train, the interlock applies the brake and cuts traction, and the sound must match.

## Keys
`H` horn, `M` sound on/off. Both are free. They are added to the key hint line, which still fits the default 1280-pixel window.

## Technical design

### `src/synth.rs` (new): pure sample generation
```rust
pub const SAMPLE_RATE: u32 = 44_100;
pub fn motor() -> Vec<f32>;      // one function per sound, mono
pub fn rolling() -> Vec<f32>;
```
- No Bevy types. Noise comes from a small seeded generator, so results are the same on every run.
- Loops hold a whole number of cycles; noise loops are cross-faded at the seam. Otherwise they click.

### `src/sound.rs` (new): playback
```rust
#[derive(Asset, TypePath, Clone)]
pub struct Clip { samples: Arc<[f32]>, looped: bool }     // implements bevy::audio::Decodable
#[derive(Component)] pub enum Loop { Hum, Motor, Rolling, Brake, CurveSqueal }
pub struct Mix { pub volume: f32, pub speed: f32 }

pub fn loop_mix(kind: &Loop, state: &SoundState) -> Mix;  // pure
pub fn joints_passed(from_s: f32, to_s: f32) -> u32;      // pure
```
- **Clips are made once at startup.** The game thread changes only volume and playback speed (`AudioSink::set_volume` and `set_speed`), eased over about 0.1 s so changes are not heard as steps.
- **`Clip` loops by itself** through an endless iterator instead of `PlaybackMode::Loop`. The latter wraps the source in rodio's repeat buffer, which allocates on the audio thread; Bevy's audio guidelines warn against that because it can cause dropouts.
- **One-shots** are entities with `PlaybackSettings::DESPAWN`. They are found by comparing with the previous frame (service phase, brake, position). A restart or a jump along the line must not trigger a burst of joints, so moves longer than physics allows in one step are ignored.
- **Camera**: the cab hears the motor and rolling muffled and close; outside views get quieter with distance from the train.
- **Without a sound device** Bevy never creates the sinks. Queries simply find nothing, and the game runs on silently.
- **Screenshots** (`devshot`) add no sound.

### Order in `src/main.rs`
`update_sound` runs last in the existing chain, after the train, service and camera are up to date.

## Commits
Each one compiles and passes `cargo test`, `cargo clippy --all-targets` and `cargo fmt --check`.
1. `synth.rs` with all clips and their tests, plus `TRAIN_SIM_SOUNDS=<dir>`, which writes them as WAV files to listen to one by one.
2. `sound.rs`: hum, motor and rolling, and `M`. **Already a big change in feel; a good point for a first listen.**
3. Brake, curve squeal and rail joints.
4. Doors, horn, buffer and brake release.
5. Distance and cab filtering.
6. Tuning after listening. Try left/right panning for the trackside view, and keep it only if it sounds good: Bevy's spatial audio is simple stereo panning.

## Verification
**Unit tests**
- Every clip: no sample beyond +/-1, not silent, no constant offset.
- Every loop: the jump across the seam is no larger than the steps inside the clip.
- The motor's strongest frequency is where it should be, and rises with speed.
- At standstill only the hum is heard; with the doors open there is no motor sound.
- Brake squeal needs both speed and brake; louder closer, quieter further away.
- Joints: the count is right over a long run at 30 and 144 fps and in reverse, with none after a restart.
- `Clip` ends when it should, or never if looped.

**By ear** (I cannot hear the result, so this part is yours)
- Listen to the WAV files first, then drive one leg in each camera view.
- Listen for clicks in loops, steps when the speed changes, and anything tiring after five minutes.
- Is each sound recognisable, and is the balance right? Every volume is a constant at the top of `src/sound.rs`.

## Not in this version
Announcements, passengers, other traffic, birds and city, music, echo in cuttings, a settings menu.

## Implementation notes
Built as planned, with these differences:
- **Pitch is changed in `ClipReader`, not with `AudioSink::set_speed`.** rodio 0.22 reads the sample rate of a source without spans only once, so `set_speed` had no effect on the running loops. The reader steps through the samples at the wanted pitch itself.
- **The cab is muffled by a low-pass filter** in the same reader (`CAB_CUTOFF`), applied to every sound.
- **Rail joints have five clips**, with the two axles of a bogie closer together the faster the train goes.
- Playback was committed in one piece rather than in four.
- Left/right panning for the trackside view was not tried.

Checked in the running game with a scripted drive (departure, acceleration to 31 km/h, cab view, stop): 60 fps, loops follow the train, and one-shots play once and are cleaned up. The sound itself has not been judged by ear.
