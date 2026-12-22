# Plan: Station stops, timetable and scoring

## Context
The train drives the real 4.3 km line Stavanger S - Paradis - Mariero, but there is nothing to do on it. This milestone makes it a game: stop at the platform, open the doors, wait for passengers, leave on time, get scored, then drive back.

Planned by a master agent merging two sub-agent reports (gameplay design, technical architecture). Run times and braking figures come from a throwaway simulation using the constants in `physics.rs` and `controls.rs`; scoring weights, tolerances and dwell times are judgement calls to tune by playing.

## Decisions (approved by the user as recommended)
1. **Return speed**: raise `V_MAX_REVERSE` from 40 to **80 km/h**. At 40 the return takes 7.8 min, 5 of them on one section at constant speed; at 80 it takes 4.8 min.
2. **Doors**: **manual, with a choice of side** (the HUD names the side). Alternative: open automatically on a valid stop.
3. **Moving door leaves**: **included, as the last code step**. The game is playable without them, so they are easy to drop.

## Branching
Branch `feat/station-stops` from `main`. This plan is its first commit.

## Gameplay

### Keys
`Q` / `E` left / right doors, relative to the direction of the leg. `Enter` start or continue. `Backspace` restart the leg. All are free today. They are shown in context, not added to the already long key hint line.

### Stop marks
The train is 120 m long. Centring it on the platform gives one `head_s` target for both directions, so nothing has to move when the leg turns round at Mariero.

| Station | Platform | Side (+s) | Target `head_s` | Leading mark out / back | Margin each end |
|---|---|---|---|---|---|
| Stavanger | 0 - 248.1 (also 0 - 217.5 left) | both | 130.5 | start / 10.5 | 10.5 m at the buffer end |
| Paradis | 1230.1 - 1430.4 | right | 1390.25 | 1390.25 / 1270.25 | 40.15 m |
| Mariero | 4021.6 - 4191.7 | left | 4166.65 | 4166.65 / start | 25.05 m |

- Stavanger is not centred: its target is the current start position. One constant is shared by spawn, restart and target.
- Error = `(lead - mark) * leg`; positive means too far.
- Never target a station's own `s`: it is a map node, and Stavanger's is 0.

### Flow
| Phase | Behaviour | HUD |
|---|---|---|
| Briefing | Train held, clock stopped 20 s before departure, doors open | `STAVANGER - MARIERO   Press Enter to start` |
| Boarding | Doors open, traction locked. Lasts at least 15 s and until 3 s before departure | `BOARDING   Departs 12:02:05` |
| Ready | Either door key closes the doors | `READY - press Q or E to close doors` |
| Closing (3 s) | Traction still locked | `DOORS CLOSING` |
| Running | Distance to the mark; 1 m steps below 100 m, 0.1 m below 10 m | `Next     Paradis 850 m   Arr 12:01:40   PLATFORM RIGHT`, `STOP IN 3.4 m`, `PAST MARK 3.4 m` |
| Stopped, fully at the platform | Waits for the door key | `Press E to open doors (right)` |
| Stopped, partly at the platform | Doors refuse | `NOT FULLY AT PLATFORM - move forward 12 m` / `back up 12 m` |
| Opening (2 s) | Result is recorded when valid doors open | |
| Finished | 3 s after the doors open at the terminus | Results panel |

- **Overshoot**: stop, reverse, correct. This costs time and nothing else.
- **Missed** (Paradis only): recorded when the trailing end passes the far platform edge while moving. 0 points, next stop becomes the target.
- **A terminus cannot be missed.** The whole train can run past the Mariero platform (buffer 135 m beyond it), but the player then has to back up.
- **Buffer stop**: up to 15 km/h costs 10 points per contact; faster ends the leg (`HIT THE BUFFER STOP   Backspace: restart`).
- **Return leg**: `Enter` on the Mariero results leaves the train in place, sets the clock to 12:09:40 and starts in Boarding. The player selects reverse.

### Timetable
| | Arrive | Depart |
|---|---|---|
| Stavanger | | 12:00:00 |
| Paradis | 12:01:40 | 12:02:05 |
| Mariero | 12:04:50 | 12:10:00 |
| Paradis | 12:13:00 | 12:13:25 |
| Stavanger | 12:15:10 | |

This leaves roughly 8 - 14 s of slack per section over a competent run at 80 km/h on the return. If 40 is kept: Paradis 12:15:10 / 12:15:35, Stavanger 12:18:10.

### Scoring (100 per stop)
- **Accuracy, 40**: `40 * clamp((20 - |err|) / 18, 0, 1)`. Full within 2 m, zero at 20 m. Fixed when the doors open.
- **Smoothness, 30**: J = mean deceleration over the last 0.5 s before standstill. 30 at J <= 0.3 m/s2, falling linearly to 10 at J >= 1.0. An emergency brake since the previous stop gives 0. With several stops inside the platform the worst J counts.
- **Punctuality, 30**: `30 * clamp((60 - late) / 50, 0, 1)`, measured when valid doors open. Full up to 10 s late, zero at 60 s. Early is not penalised.
- **Penalties**: wrong door -5; buffer -10; more than 1.2x the curve limit -1 per second, at most -10. Never below 0 per stop.
- **Stars per leg**: 85 % three, 60 % two, 30 % one.

| Example | Error | J | Late | Points |
|---|---|---|---|---|
| Good | 3 m | 0.35 | 5 s | 96 |
| Average | -7 m | 1.0 | 20 s | 63 |
| Poor, wrong door | 14 m | emergency | 45 s | 17 |

Peak deceleration is not scored: `Space` ramps to full brake in 0.67 s, so everyone would get the same value. J rewards a real skill, releasing the brake at 1.5 - 3 km/h and tapping to a halt; simulated runs doing that reached a J of 0.06 - 0.08, while holding `Space` gives 1.01.

## Existing problems fixed along the way
- **The train can drive off by itself**: the throttle lever keeps its position while braking, so releasing `Space` after a stop starts the train. Zero it at standstill with the brake applied. (`brake_interlock_shows_in_drive_input` covers a moving train and stays valid.)
- **The next-station line is wrong at platforms** (`route.rs` `STATION_PASSED`, `hud.rs` `AT_STATION`): it measures to the map node, so it goes blank at a perfect Mariero stop. It is also rounded to 10 m, and flips to the previous station when reversing to correct. With a service active, show the distance to the mark for the current leg.
- **Curve warning is too late**: slowing from 120 to 82 km/h takes 296 m at full service brake, but `LOOKAHEAD` is 150 m. Raise it to 300 m, or overspeed penalties are unfair.
- **Speed shows whole km/h**: use one decimal below 10 km/h.

## Technical design

### `src/service.rs` (new): pure logic plus thin systems
```rust
pub enum Leg { Outbound, Return }                // dir() -> +1 / -1
pub enum Phase { Briefing, Running, Opening, Boarding, Ready, Closing, Finished, Failed }
pub struct StopPoint { name: String, platform: Platform, both_sides: bool, head_s: f32 }
pub struct TimetableEntry { arrive: f32, depart: f32 }        // s on the service clock
pub struct StopResult { stop: usize, missed: bool, error_m: f32, final_decel: f32,
    emergency: bool, late: f32, penalties: u32, points: u32 }
#[derive(Resource)]
pub struct Service { leg, stops: Vec<StopPoint>, timetable, next: usize, phase, doors: f32,
    clock: f32, ride: RideMeter, results: Vec<StopResult>, .. }
pub struct ServiceInput { left: bool, right: bool, confirm: bool, restart: bool }

impl Service {
    pub fn new(route: &Route, track: &Track, leg: Leg) -> Option<Self>;   // None without usable stops
    pub fn update(&mut self, input: ServiceInput, train: &Train, step: &Step);
    pub fn interlock(&self, input: DriveInput) -> DriveInput;
    pub fn distance_to_mark(&self, train: &Train) -> Option<f32>;
}
```
- **Platform choice**: platforms whose range (with 50 m tolerance) contains the station and that fit the train; the nearest to the track wins. Stavanger accepts either side.
- **Demo-loop fallback**: `Service` is only inserted when `new` returns `Some`. Its systems use `run_if(resource_exists::<Service>)`; others take `Option<Res<Service>>`, and the old next-station line stays for that case.

### Driving step (`src/train.rs`)
```rust
#[derive(Resource, Default)]
pub struct Step { pub dt: f32, pub accel: f32, pub buffer_speed: Option<f32> }
pub fn step_train(track: &Track, train: &mut Train, input: &DriveInput, dt: f32) -> Step;
```
- `accel` is taken **before** `advance`, which zeroes the speed in one frame at a buffer. The impact speed goes in `buffer_speed`, set only on the frame of contact; `at_buffer_stop` is a position test and stays true while parked.
- **Interlock**: `drive_train` passes the controls through `Service::interlock`, which cuts traction and applies the brake while the doors are not fully closed. The throttle lever is also held at zero, so it cannot be pre-loaded. Speed lands on exactly 0.0 in `step_speed`, and gradients are not simulated, so this is enough to hold the train.
- **Clock**: sums `Step.dt`, not `Time::elapsed`. Physics caps a step at 50 ms, so on a slow machine wall time would run ahead and make the train falsely late.
- **RideMeter** averages `accel` over a 0.5 s time window, so the result does not depend on frame rate.

### System order (`src/main.rs`)
`read_keyboard, drive_train, update_service, animate_doors, place_vehicles, read_camera_input, update_camera, update_hud, update_service_hud`, all in the existing chain. Restart replaces `Service`, `Controls`, `Train` and `Step` together.

### HUD (`src/hud.rs`)
A separate system with one marker enum and one text query, so it cannot conflict with the queries in `update_hud`. The results panel is a centred node toggled with `Display`. All text stays ASCII, with names through `ascii_name`.

### Visuals
- **Stop boards** (`src/scenery.rs`): a post and board at each leading mark, plus a raised stripe on the platform. Share the platform placement helper with `platform_data`.
- **Door leaves** (`src/train.rs`): one shared mesh, 16 child entities, sliding 1.2 m towards the carriage centre over the dark door panels that already exist. Local +X is the track's right in both directions, so the platform side maps directly. Split the accent stripe around the doors; it shares a plane with them.

## Commits
Each one compiles and passes `cargo test`, `cargo clippy --all-targets` and `cargo fmt --check`.
1. `step_train` / `Step`, and the throttle, lookahead and speed display fixes.
2. `service.rs` pure logic with unit and full-run tests.
3. Wiring: systems, keys, interlock, restart, return speed.
4. HUD lines and results panel. **Playable from here.**
5. Stop boards.
6. Door leaves.
7. `devshot` states (`TRAIN_SIM_STATE=doors|summary`, skipping the briefing), docs, tuning after a playtest.

Boards (5) and door leaves (6) do not depend on each other.

## Verification
**Unit tests**: targets fit every platform; same `head_s` in both directions; doors refuse while moving, partly off the platform or on the wrong side; interlock holds until closed; dwell counts simulated time; overshoot can be corrected; passing Paradis is a miss, a teleport is not; termini cannot be missed; the three scoring examples above; buffer impact reported once and kept out of `accel`; `RideMeter` gives the same result at 30 and 144 fps; no service without stations; HUD systems have no query conflicts; new meshes are valid.

**Full runs without a window**: a test driver completes both legs on the real route at 30 and 144 fps, with no misses, errors under 2 m and matching scores.

**By hand** (`cargo run --release`):
- A first-time player finishes the outbound run using only the HUD.
- 30/30 smoothness is reachable within a few tries; holding `Space` gives 10/30, `B` gives 0.
- Overshoot Paradis by 10 m (doors open), 50 m (must back up) and completely (missed).
- Wrong door on both legs; either door at Stavanger.
- Buffers below and above 15 km/h at both ends.
- `Backspace` in every phase resets train, clock, score and controls.
- HUD readable in all four cameras; frame rate at or above 60 fps.

## Not in this version
Sound, passengers, signals, saved scores, pause, difficulty levels, scoring of departures, a cab on the rear carriage, gradient physics.

## Implementation notes
- The wiring and the HUD (steps 3 and 4) went in as one commit; screenshot states came with them.
- `Backspace` restarts the current leg, so on the return it goes back to Mariero.
- After the return run `Enter` starts the outbound run again.
- A halt made by the buffer instead of the brakes gets the minimum 10 smoothness points.
- `devshot` now renders to an image without opening a window. The old version gave black pictures when the screen was locked.
