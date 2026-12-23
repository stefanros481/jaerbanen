# Plan: Pause and saved best results

## Context
A leg over the whole line takes about 16 minutes. There is no pause, Esc quits at once without asking, and all points are gone when the game closes. After this, a drive can be interrupted safely, and there is a best result to beat.

## Decisions (defaults used below)
1. **Esc pauses** during a leg. On the start screen and in the results table, where nothing can be lost, it still quits.
2. **The game pauses by itself** when its window loses focus during a leg. It does not go on by itself.
3. **Keys instead of a menu to move around in:**

   | Key while paused | Does |
   |---|---|
   | Esc or Enter | Go on |
   | Backspace | Back to the last station, as now |
   | Shift+Backspace | Restart the leg, as now |
   | Q | Quit |

4. **One best result per run, direction and weather:** 3 runs x 2 directions x 3 weathers = 18. Rain and fog are harder, so they do not compete with clear weather. The time of day is not told apart.
5. **Only legs driven in one go count.** Going back to the last station lets you repeat a stop until it is perfect, so such a leg gets its points but no best result, and the table says so. Restarting the whole leg makes it count again.
6. **Only finished legs count,** with all points as now. A missed stop gives 0 points but does not rule the leg out.

## Pause
- **New `src/pause.rs`:** a `Paused` resource, a system that reads the keys and the window's focus before everything else, and the panel with the keys above.
- **Time stands still** through Bevy's `Time<Virtual>::pause()`. All systems that use `Time` then get steps of 0 s: train, camera, rain and flashing signals. Service, passengers and the other train follow the clock of the service, so they stop too.
- **Keys must not get through,** as B, R, Q, E and H react to a press and not to time. So the chain of game systems in `src/main.rs`, and `update_sound`, do not run while paused.
- **Backspace** ends the pause first, and `update_service` then handles the key as usual in the same frame.
- **Sound:** all sinks are paused and go on where they were. Volumes cannot fade out, as fading uses the time that stands still.
- **Esc** moves from `read_keyboard` (`src/controls.rs`) to `src/pause.rs`. The key hints in `src/hud.rs` say "Esc pause".

## Best results
- **New `src/best.rs`:** a `BestResults` resource and pure functions to compare, read and write.
- **Where:** `~/Library/Application Support/train_sim/results.json` on a Mac, and `$XDG_DATA_HOME` or `~/.local/share` elsewhere. It uses `serde_json`, which the game already has, so there are no new dependencies.
- **What:** a format version, and for each combination the points and the most that was possible. An entry whose maximum no longer fits the run is ignored, so that a later change of stops does not leave an unbeatable result.
- **When:** once, when a leg becomes `Finished`. It is written to a temporary file that then replaces the old one, so a crash cannot leave half a file.
- **Errors never stop the game.** A file that cannot be read is renamed to `results.json.bad` and the game starts without results. If saving fails, the result counts until the game closes, and the table says "not saved".
- **Screenshots and measurements neither read nor write it.** `TRAIN_SIM_STATE=summary` would otherwise save made-up points.
- **`src/service.rs`:** `Service` remembers whether the leg has gone back to a station. `LastDeparture` restores the whole service, so the mark is set after that.

## What you see
- **Start screen,** for the chosen run and weather: `Best: 462 / 500 [***]   Return: 431 / 500 [**-]`, or `Best: none yet`. It changes as you choose.
- **Results table,** on the line with the total, as there is no room for another line in a small window: `NEW BEST, was 431`, `Best 480`, or `Not counted: went back to a station`.

## Commits
On a new branch `feat/pause-results` from `main`. Each one leaves the game playable, with tests and clippy passing.
1. This plan.
2. Pause.
3. Saving the best results, with the mark for having gone back.
4. Showing them on the start screen and in the table.

## Checks
- **Tests:**
  - While paused, 10 s of frames with every game key pressed change nothing: train, clock, signals, passengers, other train, controls and score.
  - A leg that is paused several times ends with the same score as one that is not.
  - Esc pauses during a leg and quits before and after it. Losing focus pauses during a leg only.
  - Backspace and Shift+Backspace while paused do the same as without the pause, and end it.
  - A better result replaces the old one; an equal or worse one does not. Run, direction and weather are kept apart, and time of day is not.
  - Going back to a station rules the leg out, and restarting it lifts that.
  - Results come back the same from a file. A missing, damaged or newer file and a folder that cannot be written to do not stop the game. Tests use temporary folders, never the real file.
  - All texts are ASCII, and the results table still lines up.
- **Pictures:** pause panel from chase and cab, start screen with and without a best result, and the results table for the whole line at 1280 x 720. `src/devshot.rs` gets `TRAIN_SIM_STATE=paused` for this.
- **By hand:** pause at speed with the motor, rain and horn sounding; switch to another window and back; finish Stavanger - Mariero, close the game, and see the result on the start screen.

## Risks
- **The first frame after a pause** could be a long step. Bevy leaves out paused time, and a step is capped at 50 ms in any case. The test with several pauses covers it.
- **Clicking another window by mistake** pauses at speed. The train stands still meanwhile, so nothing is lost.

## Not included
A menu with settings, saving in the middle of a leg, a list of earlier results, dates, names, and sharing results between computers.

## Built: what differs from the plan
- **One commit instead of three,** as pause, saving and showing share the same lines in `main.rs` and `hud.rs`.
- **After hitting the buffer stop** Esc pauses too: the leg can still go on from the last station.
- **The camera stands still** during a pause, also for the mouse.
- **The start screen says "Esc: quit",** as the line of keys below it now says "Esc pause".
- **A file that exists but cannot be opened** is left alone, and nothing is saved in that game.
- **For screenshots:** `TRAIN_SIM_BEST=431` makes up a best result, which is never saved.
- **Not checked by hand:** sound stopping and going on, switching windows, and a result coming back after a restart of the real game. The last two are covered by tests.
