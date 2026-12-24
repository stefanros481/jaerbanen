# Plan: Longer line, Sandnes to Bryne

## Context
The roadmap's first medium item is a longer line past Sandnes. Today the line is 14.9 km with 6 stations and ends at Sandnes sentrum. After this it runs to Bryne: about 29.6 km and 11 stations, leaving town for open farmland at up to 130 km/h.

Numbers marked *map* were measured in OpenStreetMap on 2026-12-24. Nothing has been built or driven yet.

## Decisions
**You chose**
- The line ends at **Bryne**.
- **Five runs:** today's three stay, so saved best results still count. New are Sandnes - Bryne and Stavanger - Bryne.
- **Real speed limits and a faster train.**
- Built with several agents.

**Defaults I picked: say so if you disagree**
1. **The train does 140 km/h in both directions.** Today it does 120 out and only 80 back, so 130 limits would mean nothing on the way back. This also makes return legs on today's line quicker. Their times are adjusted; saved results stay.
2. **Ganddal's platforms are lengthened to 130 m.** They are 87 m (*map*), and the train is about 120 m. Otherwise the game would have to skip the station.
3. **The other train turns at Skeiane,** as it has no track beyond. On Sandnes - Bryne it stands at Skeiane as you pass, instead of a meeting at speed.
4. **Sidings, yards and passing loops are not drawn** (Skeiane, Ganddal, Klepp, Bryne), as on today's line.

## The line
| Station | About (*map*) | Gap | To note |
|---|---|---|---|
| Sandnes sentrum | 14.6 km | | |
| Skeiane | 15.2 km | 0.6 km | Double track ends about 390 m after it |
| Ganddal | 18.1 km | 2.9 km | Platforms too short |
| Øksnavadporten | 22.5 km | 4.4 km | One platform, 180 m |
| Klepp | 24.7 km | 2.2 km | Platform between two tracks |
| Bryne | 29.3 km | 4.6 km | Platform is a map *relation*, which the data tool ignores today |

**Limits** (*map*): 80 to about 15.6 km, 130 to 19.6, 115 to 21.9, 130 to 24.0, 100 to 25.0, 125 to 28.5, then 85 through Bryne. Where the map has none, the one before applies.

## What stands in the way
1. **The game assumes a second track all the way.** `wires.rs` runs along it, and `connects` forbids it to end. `oncoming.rs::halts` needs a platform on it at every station, or there is no other train at all.
2. **Station numbers are fixed:** 6 rows in the timetables, `0..=5` in `Section::stations`, 18 signals, and two sides of Mariero in `Situations`.
3. **The return leg's clock** starts at 1260 s, before an outbound leg to Bryne has arrived. All return times move later by the same amount.
4. **Precision.** At 29 km an `f32` moves in steps of about 2 mm, twice today's. The cab could tremble, and a train creeping at 144 fps could stand still.
   - World coordinates: move the origin to the middle of the line, by a multiple of 256 m so that ground cells and chunks keep their places.
   - Distance: carry the rounding error along in `step_train`.
5. **Size.** The ground is one rectangle around the line, which bends west. It grows from 10 MB to about 35 MB, and features from 8 to about 16 MB.
6. **Tests.** Every combination of signal situations over 29 km would take far too long.

## Changes
- **`tools/landscape`** (`build.py`, `route.py`, `features.py`):
  - Larger map area, `LAST_STATION = "Bryne"`, origin in the middle.
  - Platforms from relations, and a minimum length.
  - `second_path` ends where the double track joins ours, instead of running to the goal.
  - More trees than today's cap of 70,000, at today's density.
  - Output moves to `assets/stavanger_bryne/`, replacing `stavanger_sandnes/`.
- **`wires.rs`, `scenery.rs`, `lineside.rs`, `camera.rs`, `passengers.rs`:** cope with a second track that ends. Wires go on over ours alone.
- **`oncoming.rs`:** stops only where it has a platform, turns at Skeiane short of the junction; new departures.
- **`physics.rs`, `cab.rs`, `speed_boards.rs`, `sound.rs`, `camera.rs`:** 140 km/h, a dial to 150, boards for 85, 115, 125 and 130. Check that sound and field of view on today's line barely change.
- **`service.rs`:** 11 stations; `Section` gets `Far` (Sandnes - Bryne) and `Full` (Stavanger - Bryne). `North`, `South` and `Whole` keep names and meaning, so `best.rs` keys and saved settings still fit.
- **`signals.rs`:** a departure signal after each new station in each direction, and varying signals in the long gaps. `Situations` gets a third part, south of Sandnes. Skeiane is so close that its distant signal shares the mast at Sandnes.
- **`hud.rs`:** five runs to choose from, 10 rows of results, and a spelling for "Øksnavadporten" that fits.
- **`terrain.rs`, `trees.rs`:** only if start or frame time needs it. First, leave out ground too far from the line to be seen.

## Working with agents
I coordinate: I write the tasks, merge, resolve conflicts and run the full checks. Each agent works in its own worktree, starting from `feat/line-to-bryne`, and touches only its own files. At most three build Rust at once, as each needs its own Bevy build.

| Stage | Agent | Task |
|---|---|---|
| 1, side by side | **Map** | Data tool and its tests; builds the new data. Python only |
| | **Single track** | A second track that ends, tested by cutting today's short |
| | **Speed** | 140 km/h, dial, boards, sound, and exact distances |
| | **Runs** | Five runs, results, names, best results. New runs stay hidden until the data is in |
| 2, one agent | **Service** | New data in the game: timetable, signals, situations, meetings. One agent, as these depend on each other |
| 3, side by side | **Places** | Pictures of every new station and signal; fixes wires, exits and posts |
| | **Load** | Start time, frame time and file size |
| 4, side by side | **Two reviewers** | One reads the whole change for bugs, one compares today's line before and after |

I check each stage before the next starts: tests, clippy, format, and reading the changes. Frame times are measured one at a time, with nothing else running.

## Commits
On `feat/line-to-bryne`, each playable and with tests passing:
1. This plan, as `docs/plan-line-to-bryne.md`.
2. A second track that may end.
3. A faster train and exact distances.
4. The data tool.
5. The line to Bryne, with timetable, signals, meetings and the new runs.
6. Fixes from pictures and measurements; roadmap, README and what became different.

Then a pull request. It is not merged until you have driven it.

## Verification
- **Automated driver:** finishes every run both ways, dry and wet, at 30 and 144 fps, with at least 90 points per stop and no red signal passed.
  - Today's three runs keep every combination of situations.
  - On Stavanger - Bryne: each situation alone, plus the ones with most held signals.
  - Each leg is its own test, so they run side by side.
- **Data:** every station has a platform that fits the train and slopes under 9 per mille; wires reach the end; the ground meets the track within 0.5 m; no road, tree or building on the track.
- **Other train:** met exactly once on every run but Sandnes - Bryne; never beyond Skeiane, and never appears or vanishes in view.
- **Precision:** no trembling in the cab at 29 km, and stops at Bryne as exact as at Paradis.
- **Today's line:** stops move by less than 0.1 m, and pictures from the same places look the same.
- **Pictures:** each new station from chase and cab, the end of the double track, each new signal from 300 and 100 m, and Bryne at night and in rain.
- **Targets:** start in at most 6 s (3.5 today). At most 15.5 ms per frame at 2880 x 1864 for 3200, 16000, 24700 and 29000 m, and no slower than today at 1300 m, which is already at the limit.
- **You:** drive Sandnes - Bryne both ways, and Stavanger - Bryne once.

## Risks
- **The map server is often busy:** two of three servers gave no answer today. Answers are cached, so the work can go on later.
- **Fresh map data may change details on today's line.** The placement tests and the second reviewer look for that. If a signal or post no longer fits, it is moved and listed.
- **The end of the double track may look rough,** as the game has no switches. The rails simply run together.
- **The repository grows** by about 35 MB of data before compression, for good. If it turns out much larger, I ask you before committing it.
- **Stavanger - Bryne takes about 27-30 minutes each way.** Going back to the last station with Backspace already works.

## Not included
Nærbø and further south, switches, sidings and passing loops, meetings on single track, freight trains, real tunnels, and loading the landscape bit by bit.

## Built: what became different
- **Our track keeps 100 km/h from Sandnes to 15.6 km.** The 80 in the table above is only on the other track.
- **Nothing beyond the haze is drawn** (`within_haze` in `src/sky.rs`). Bevy leaves out what is beside the view, but not what is too far ahead, so the longer line first made today's stretch 45-50% slower. Now it is faster than before. In turn with the old game, chase view at 1300 m: 16.5 ms before, 12.9 ms now. The slowest place found was 15.0 ms, at 14 km. The game starts in 2.0-2.5 s.
- **All return legs start 40 minutes later** on the clock than before, so that it goes on forward even if the player reaches Bryne ten minutes late.
- **The next speed limit shows from 850 m** instead of 500 m, as slowing from 130 to 80 km/h takes 810 m. Warning boards stand further ahead for the same reason.
- **On Sandnes - Bryne the other train always stands at Skeiane** while the player passes.
- **A held signal south of Sandnes moves the timetable 65 s,** not 50, as the train has to stop from a higher speed.
- **The results table is at the bottom,** and the driving panel is hidden meanwhile. Ten stops do not fit below it.
- **A gradient post goes on the right** where it would hide a signal on the left.
- **Two kinks in the map at 21.6 km are smoothed,** by up to 8 cm. They were too sharp for 115 km/h.
- **Distances now follow the map exactly** (`from_segments` in `src/track.rs`). The length was added up with rounding, and came out 4 m too long at Bryne. Stops on the old line move by at most 0.6 m, at Sandnes, more than the 0.1 m planned but to the right place.
- **New trees stop 3 km from the line.** That left out about 90,000 that nobody would notice.
- **Data:** 53 MB instead of 18.

Left as it is: bridges have no deck or beams, roads near them have ragged edges, and a road at 23.4 km meets the rails without a crossing. The distant signal for Skeiane is behind a building when seen from Sandnes, until about 110 m before it.
