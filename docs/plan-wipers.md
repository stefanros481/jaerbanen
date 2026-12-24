# Plan: Rain on the windscreen, and wipers

## Context
In the cab view the rain stays at least 3.6 m from the driver's eye, and the windscreen is an empty opening that is always clean. `docs/plan-cab-interior.md` and `docs/plan-weather.md` both left out drops and wipers. After this, drops gather on the glass in rain, and the driver keeps it clear with a wiper.

## Decisions
**You chose**
- **V** switches the wipers: off, slow, fast, off.
- With the wipers off, signals and boards get clearly harder to read, but the line can still be followed. The text panel is unchanged.

**Defaults I picked**
- **One large wiper,** with its pivot at the middle of the lower edge. It is 1.25 m long and swings 80 degrees to each side, so the area straight ahead of the driver is wiped. The corners stay wet.
- **Slow** is one stroke with a pause at the side, about every 3 s. **Fast** goes back and forth without a pause, about 1 s per stroke.
- **Switching off** lets the wiper finish its stroke and park along the lower edge.
- **V works in the cab view only,** in any weather. The wiper starts off, and a restart does not change its setting.
- **Only the windscreen of the cab view** gets drops. Side windows and the outside of the train stay as they are.
- **No effect** on driving, points or best results.

## How it works
### Wiper (new `src/wipers.rs`)
- A `Wipers` resource with setting, position in the stroke, and time since the last wipe for each of 64 directions around the pivot.
- `Wipers::update(dt)` is pure. It resets every direction the blade crossed in that step, so nothing is skipped at a low frame rate.
- This one table covers slow, fast, switching off in mid-stroke and pauses. The shader needs no knowledge of the settings.
- The arm and blade are a mesh built with `MeshData` (`src/mesh_data.rs`), as a child of `cab::Interior` just outside the glass.

### Drops (new `src/windscreen.wesl`, material in `src/wipers.rs`)
- **Glass:** one flat sheet in the windscreen opening, from `cab::nose`, `WINDSCREEN_HALF` and `WINDSCREEN_PART`. It is shown only in rain and in the cab view, and serves both ends of the train.
- **Drops:** a grid of cells in the shader, in two sizes. Each drop lands at its own time, grows, and starts again. It is drawn only if it landed after the last wipe at its place.
- **Look:** each drop shows the scene behind it bent and upside down. Between drops the shader discards the pixel, so the view there stays sharp.
- **At speed** the drops stretch and creep up the glass. That movement is summed up on the CPU, as `fallen` is in `src/rain.rs`, so the pattern does not jump when the speed changes.
- **Bevy support (checked in the 0.20.1 source):** a material can read the scene through `reads_view_transmission_texture`, if the camera has `ScreenSpaceTransmission`. That component is added only in rain and in the cab view, so other views do not pay for it.
- Drops are not lit by themselves. At night they show only the light of what is behind them.

### Changes in existing files
| File | Change |
|---|---|
| `src/main.rs` | Plugin; wiper system in the chain in `play`, so that a pause stops it |
| `src/cab.rs` | Glass and arm under `Interior`; share the slope of the nose |
| `src/hud.rs` | `V wipers` in `CAB_KEY_HINT` |
| `src/synth.rs`, `src/sound.rs` | A soft rubbing sound per stroke, heard in the cab only |
| `src/devshot.rs` | `TRAIN_SIM_WIPERS=off`, `slow` or `fast` |

**Sound level:** the output has little room left. The wiper takes its volume from the rain's share (`rain_volume`), so the total does not rise.

## Commits
On a new branch `feat/wipers` from `main`. Each one leaves the game playable, with tests, clippy and `cargo fmt --check` passing.
1. This plan, as `docs/plan-wipers.md`.
2. Drops on the glass. First a quick trial of reading the scene in the shader, as that is the least certain part.
3. The wiper with its key, wiping the drops away.
4. Sound.
5. A note on what was built and what differs.

## Verification
- **Tests:**
  - V goes through the three steps, in the cab view only, and does nothing during a pause (extend `nothing_happens_during_a_pause` in `src/main.rs`).
  - The same directions are wiped at 20, 60 and 144 fps, with none left out.
  - Switched off anywhere in a stroke, the wiper ends up parked and stays there.
  - The arm stays within the glass, and clear of the frame, at every angle.
  - When parked, it does not cross the driver's view of the track from 10 m ahead (`MeshData::crosses`, as in `the_view_ahead_is_clear`).
  - Glass and drops are hidden in clear weather, in fog and in the other views.
  - `everything_at_once_does_not_overload_the_output` includes the wiper.
- **Pictures** with `TRAIN_SIM_SHOT` and `TRAIN_SIM_WEATHER=rain`, from the cab: day, dusk and night, wipers off and fast, standing and at 100 km/h, both ends, and a signal ahead with the wipers off.
- **Frame time** with `TRAIN_SIM_BENCH=1` at 2880 x 1864, cab view in rain, before and after. The target is at most 16 ms, as before.
- **By hand** (`cargo run --release`): drive in rain with each setting, change view and ends, and pause in mid-stroke. How it moves and sounds can only be judged this way.

## Risks
- **Reading the scene costs a copy of the picture each frame.** If the target is missed, or the trial fails, the drops are drawn as light and dark spots without bending the view.
- **Falling rain is drawn after the glass,** so streaks are missing inside drops. Signal lamps must still be visible in them; the pictures will show it.
- **How much the drops hide is a matter of taste.** Number and size are constants at the top of the file, to be tuned after your test drive.

## Not included
Drops on the side windows, wipers seen from outside or on the other train, washer fluid, mist on the inside, snow, and wipers that start by themselves.

## Built: results and what differs from the plan
- **Two commits instead of three** for the drops and the wiper, then the sound, as both live in `src/wipers.rs`.
- **`ScreenSpaceTransmission` is always on the camera,** not only in rain in the cab. Adding it later would make Bevy build every pipeline anew. The picture is only copied while the glass is drawn.
- **Drops are blended in** at their edges instead of discarding pixels, so they are smooth and do not hide the falling rain.
- **The sound is a loop** that follows the speed of the blade, instead of one sound per stroke. The rain gives way to it.
- **The parked wiper** lies 10 degrees above the lower edge, across the lowest part of the view.
- **Drops do not run together or leave trails.**
- **Frame time** at 2880 x 1864, cab 1300 m, rain by day, wipers fast, three runs each: 9.7 ms before and 11.2 ms after. Chase view in clear weather, one run each: 13.1 ms and 13.2 ms.
- **Not checked:** how drops and wiper look in motion, how the wiper sounds, and changing view or pausing in the running game. The pause and the key are covered by tests.
