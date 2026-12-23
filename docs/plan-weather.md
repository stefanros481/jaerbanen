# Plan: Weather and time of day

## Context
Every run takes place on the same clear afternoon. This adds dusk and night, and rain and fog, so that the same line looks, sounds and drives differently. The sky is already painted in code (`src/sky.rs`), so new skies need no files or dependencies.

The `image-quality` branch, which this builds on, runs at about 55 fps in its slowest full-screen view. That is fixed first.

## Decisions
**You chose**
- The conditions are picked before the start, and stay the same for the whole run and its return.
- Rain, fog, dusk and night are all in the first version.
- Wet rails limit grip, and braking or accelerating too hard makes the wheels slip.
- The frame rate comes first.

**Defaults I picked**
- Time (day, dusk, night) and weather (clear, rain, fog) are two separate choices, so there are 9 combinations. Day and clear is the default and looks as it does now.
- On the start screen **Up** changes the time and **Down** the weather. Left and Right still choose the run.
- The clock starts at 12:00 by day, 18:00 at dusk and 22:00 at night. The timetable is otherwise the same.
- Scoring does not change, and rain gives no bonus.
- Night is a bright moonlit one, so that the line can still be read outside the headlights.

## Steps
Step 1 goes on `image-quality`. The rest go on a new branch `feat/weather` from there, one commit each, starting with this plan as `docs/plan-weather.md`. Merging to `main` is left to you.

### 1. Back to 60 fps
- Add `TRAIN_SIM_SIZE=2880x1864` to `src/devshot.rs`, so that full screen can be measured without editing code.
- Time chase 1300 m with the sky's light off, with the plain terrain material, and with both, to find the cause.
- Likely fixes, in this order:
  - Ground shader (`src/ground.wesl`): fewer texture reads far away.
  - Less anisotropic filtering in `src/textures.rs`.
  - Trees drawn less far.
- **Target:** at most 16 ms at 2880 x 1864 in chase 1300 m. If it can't be met without visibly worse pictures, stop and show you the numbers.

### 2. Conditions, sky and light
- **New `src/conditions.rs`:** a `Conditions { time, weather }` resource. It has a table with one `Look` per combination: sun or moon direction, colour and strength, sky colours, cloud cover, stars, haze colour and reach, and grip.
- **`src/sky.rs`:** the constants become fields of `Look`, passed to `sky_colour`, `haze_colour`, `haze` and `reflections`. The rule that the sky meets the haze at the horizon stays, for every look.
- **Changing it:** the new sky is painted on a background thread, and sun, haze, `Skybox` and `EnvironmentMapLight` are swapped together when it is ready. The game does not freeze meanwhile.
- **View distance:** about 4500 m clear, 2000 m in rain and 400 m in fog. The camera's far plane follows, so fog draws much less.
- **Shadows** are off in rain, in fog and at night, which also saves time.
- **Start screen and clock:** keys in `update_service` (`src/service.rs`), text in `prompt_text` (`src/hud.rs`). `clock_text` gets the start hour.
- **Screenshots:** `TRAIN_SIM_TIME` and `TRAIN_SIM_WEATHER` in `src/devshot.rs`.

### 3. Lights for dusk and night
- **Headlights:** a `SpotLight` without shadows at the leading end of our train, also in the cab view, and one on the other train. Our train gets visible lamps by reusing `headlights_data` and `rear_lights_data` from `src/oncoming.rs`.
- **Building windows** (`src/buildings.rs`): about a third are lit. The texture grows from 1 to 8 x 8 windows with a matching emissive one, and each wall starts at a different window so that no pattern shows.
- **Train windows** (`src/train.rs`): passenger windows move out of the shared dark mesh into one of their own that can glow.
- **Platform lamps** (`src/scenery.rs`): posts with a glowing head and a `PointLight` of short range. They are added to `platform_posts`, so passengers already walk around them.
- **Signs:** the unlit boards and mast edges are dimmed at night, or they would shine like lamps.
- **Signal lamps** keep their brightness. In fog they get haze too, but shine through further than anything else.

### 4. Rain
- **New `src/rain.rs` and `rain.wesl`:** one mesh of a few thousand streaks in a box around the camera, moved in the shader. They slant with the speed of the train, and none are drawn inside the cab.
- **Wet surfaces:** platforms, roads, ballast and ground get darker and shinier by changing their existing materials.
- **Sound:** a rain loop in `src/synth.rs`, muffled in the cab by the existing cutoff in `src/sound.rs`.

### 5. Slippery rails
`step_speed` (`src/physics.rs`) and `step_train` (`src/train.rs`) take the grip as an argument. Dry behaves exactly as now. Starting values in rain:

| | Dry | Wet, just below slipping | Wet, full lever |
|---|---|---|---|
| Accelerating from a stand | 0.9 m/s² | 0.7 | 0.6 |
| Service brake | 1.0 m/s² | 0.7 | 0.55 |
| Emergency brake | 1.5 m/s² | | 0.9 (with sand on the rails) |

- **The rule:** above 0.7 m/s² the wheels slip, and each bit asked for beyond that costs half as much again. Easing off restores grip at once.
- **From 100 km/h** that means about 550 m to stop at best, 700 m with the brake fully on and 430 m in an emergency.
- **Warning:** "WHEELS SLIP" in the driving panel, a lamp on the desk in the cab (`src/cab.rs`) and a sound.
- The other train is not affected, as it follows the clock.

## Who does what
Run in auto mode, with several agents.

1. **Steps 1 and 2 one after the other, by me.** Everything else depends on the frame rate and on `Conditions`. Step 2 also adds the grip to `Look`, and empty `rain.rs` and `lamps.rs` plugins registered in `main.rs`, so that the agents rarely touch the same lines.
2. **Steps 3, 4 and 5 at the same time,** one agent each, in its own worktree and branch from the end of step 2:

| Agent | Owns | Small changes only |
|---|---|---|
| Lights | `lamps.rs`, `buildings.rs`, `train.rs` (meshes), `oncoming.rs`, `scenery.rs`, `signal_masts.rs` | |
| Rain | `rain.rs`, `rain.wesl`, `ground_textures.rs`, `ground.wesl`, `synth.rs` | `sound.rs`, `scenery.rs` and `track_mesh.rs` (materials) |
| Grip | `physics.rs`, `service.rs` (tests), `cab.rs`, `hud.rs` | `train.rs` (`step_train`, `drive_train`), `sound.rs`, `synth.rs` (slip sound) |

3. **I merge them** in the order grip, lights, rain, and run all tests after each merge.
4. **I alone measure frame times and take the final pictures,** as agents working at once would disturb the numbers.

Agents commit only to their own branches. Nothing is pushed or merged to `main`.

## Checks
- **Tests** (`cargo test`, clippy and `cargo fmt --check` after each step):
  - For all 9 looks: the sky meets the haze, and light from above is stronger than from below.
  - Day and clear gives the same colours as before.
  - The conditions survive Backspace, Shift+Backspace and the return leg.
  - Dry physics is unchanged. On wet rails more lever than the grip allows never helps, and frame rate makes no difference.
  - The automated driver in `src/service.rs` finishes both legs in rain, in every signal situation, with at least 90 points per stop when it drives gently.
  - Platform lamps keep clear of tracks, passengers' ways and sight lines to signals.
  - Rain on top of all other sounds does not overload the output.
- **Pictures:** all 9 combinations from chase 1300 m and cab 3000 m. Also a station at night, a meeting with the other train at night, and a signal in fog from 300 m and 100 m.
- **Frame time:** at most 16 ms at 2880 x 1864 in every combination, measured one at a time.
- **By hand** (`cargo run --release`): change conditions quickly on the start screen, then drive one leg in rain and one at night.

## Risks
- **Holding 70% brake is fiddly with a key,** because Space always moves towards full and releasing it lets go. If tapping feels bad in the test drive, the grip limit is raised first.
- **A full brake in rain needs about 700 m, or up to about 1 km on the steepest descent.** Distant signals stand about 800 m before their main signal, so braking late and hard can pass a red one. The emergency brake still stops in time.
- **Many lamps at a station may cost frame time.** Then every second lamp only glows, without lighting the ground.
- **Wide, dark areas may show bands of colour at night.** Dithering is tried if so.

## Not included
Snow, thunder, wind, changes during a run, drops and wipers on the windscreen, umbrellas, street lamps, car traffic, and saved scores or pause.

## Built: results and what differs from the plan
Frame times at 2880 x 1864 on an M4, chase 1300 m with the lamps of Paradis in view, one run each. The target was 16 ms.

| | Clear | Rain | Fog |
|---|---|---|---|
| Day | 13.2 ms | 10.4 ms | 9.6 ms |
| Dusk | 13.7 ms | 11.1 ms | 10.2 ms |
| Night | 10.0 ms | 11.0 ms | 10.3 ms |

- **The frame rate needed no fix:** see `plan-image-quality.md`.
- **Choosing is a system of its own** (`conditions::choose`), so restarts and the return leg never touch the conditions.
- **Slipping** is not reported for the emergency brake, as there is nothing to ease off. The cab got a fourth lamp for it.
- **The timetable holds in rain:** the automated driver, which stays below the grip, is less than 10 s late everywhere.
- **84 platform lamps on 11 platforms.** They stand 3.4 m high, as taller ones hid a signal at Mariero. Those over 350 m away only glow.
- **The beam of the headlights** is on at dusk and night only. The lamps themselves are always lit.
- **Rain keeps 3.6 m from the driver's eye,** instead of following the shape of the cab. It also falls under shelters.
- **The sound of rain gives way** when the train is loud, as the output would overload otherwise.
- **Not checked:** how rain and slipping sound, how rain looks in motion, and how holding the brake near 70% feels.
