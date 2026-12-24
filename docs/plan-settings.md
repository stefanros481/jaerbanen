# Plan: Settings menu, and a roadmap

## Context
Sound can only be switched on or off with M, the window always starts small, and nothing is remembered except best results. After this there is a settings menu whose choices are saved, and the start screen opens as you left it. A short roadmap also writes down what comes next, which has been missing so far.

## Decisions
**You chose**
- Settings: volume, full screen, mouse and picture quality.
- The last run, time of day and weather are remembered.
- A roadmap in `docs/roadmap.md`.

**Defaults I picked**
- **O opens the menu,** on the start screen and during a pause. Up and Down pick a line, Left and Right change it, and Esc, Enter or O go back to where you were.
- **Changes work at once,** without a separate "apply".

  | Line | Choices | At first |
  |---|---|---|
  | Volume | 0-100%, steps of 10 | 100%, as loud as now |
  | Full screen | off, on | off |
  | Mouse speed | 50-200%, steps of 25 | 100%, as now |
  | Mouse up and down | normal, swapped | normal |
  | Picture | high, fast | high, as now |

- **M still mutes,** and is not saved, so the game never starts silent because of it.
- **The last run is saved when you start it** with Enter. The game always begins with the outbound leg, as now.
- **During a pause everything is silent,** so a new volume is first heard when you go on. On the start screen it is heard at once.

## Picture quality: measure first
Earlier measurements found that shorter and smaller shadows saved nothing. So "fast" is decided by numbers:
- Time each candidate alone at 2880 x 1864 (chase and cab, 1300 m): 2x and no MSAA, no sun shadows, and less texture filtering.
- "Fast" gets only what saves more than 1 ms, which is about how much runs differ.
- **If all of it together saves less than 3 ms, I leave the line out** and show you the numbers, rather than add a setting that does nothing.

## How it works
- **New `src/saved.rs`:** the careful reading and writing now in `src/best.rs` (`load`, `save`, `results_path`), made general. A whole file is written first and then swapped in, and a damaged one is put aside. `best.rs` uses it too, with no change in behaviour or file format.
- **New `src/settings.rs`:** a `Settings` resource with a format version, stored as `settings.json` beside `results.json`. Numbers outside their range are brought back into it. The menu's state, its text and its panel are here too, in the style of the pause panel.
- **Keys must not get through.** Up, Down, Left and Right already choose weather and run on the start screen, and Esc quits there. The menu reads keys before `pause::read_pause`. In every frame that it is open or closes, neither the pause nor the chain in `play` (`src/main.rs`) sees them.

| File | Change |
|---|---|
| `src/main.rs` | Settings loaded before the window is made; first run, train position and conditions taken from them |
| `src/pause.rs` | `O: settings` in the panel; the panel hides behind the menu |
| `src/hud.rs` | `O: settings` on the start screen |
| `src/sound.rs` | Volume multiplies `MASTER`, so it can only get quieter and never overload |
| `src/camera.rs` | Mouse speed and direction applied to the motion in `read_camera_input` |
| `src/sky.rs`, `src/shadows.rs`, camera in `src/main.rs` | Picture quality, as far as the measurements justify it |
| `src/devshot.rs` | `TRAIN_SIM_STATE=settings` and `TRAIN_SIM_QUALITY=fast`; the settings file is neither read nor written |

## Roadmap
`docs/roadmap.md`: one line per idea, in order, with a link to the plan that left it out. My suggested order, for you to change:
1. Settings menu (this plan)
2. Station announcements
3. Freight train on the other track
4. Better image quality, second round: trees, buildings and window reflections
5. Longer line past Sandnes
6. Unordered: snow and thunder, levers dragged with the mouse, passengers on the other platforms, temporary speed limits

A finished feature is moved to a "Done" list in its last commit.

## Commits
On a new branch `feat/settings` from `main`. Each one leaves the game playable, with tests, clippy and `cargo fmt --check` passing.
1. This plan as `docs/plan-settings.md`, and the roadmap.
2. `src/saved.rs`, used by the best results.
3. The menu with volume, full screen and mouse.
4. Remembering the last run and conditions.
5. Picture quality, if the numbers justify it.
6. A note on what was built, and the roadmap updated.

## Who does what
Run in auto mode, without stopping between commits.
- **I write the code alone, in order.** Nearly every step touches `src/settings.rs` and `src/main.rs`, so agents working side by side would mostly wait for or overwrite each other. Each would also have to build Bevy again in its own worktree, which would disturb the frame times.
- **One agent reviews the finished branch** with fresh eyes, before the last commit. It only reads. It looks for keys that get through the menu, ways to lose or damage the saved files, and changes to how the game behaves with untouched settings. I check what it finds, and fix what is real.
- Nothing is merged to `main` or pushed until you say so.

## Verification
- **Tests:**
  - With the menu open, no key changes the run, the conditions, the train or the pause. Esc closes the menu without quitting or ending the pause in the same frame.
  - O does nothing while driving or in the results table.
  - Every line stops at its ends, and the text is ASCII and lines up.
  - Settings come back the same from a file. Missing, damaged, newer and read-only files do not stop the game. Tests use temporary folders, never the real file.
  - The existing tests for best results pass unchanged.
  - Volume 0 is silent and 100% gives the same levels as now.
  - Mouse speed and swapping work in the chase, cab and orbit views.
  - A saved run starts with the train at the right station, for all three runs.
- **Pictures:** the menu from the start screen and from a pause, and the start screen with its longer line, all at 1280 x 720. High and fast side by side.
- **Frame time:** with `TRAIN_SIM_BENCH=1`, one run at a time, several runs each.
- **By hand** (`cargo run --release`): switch full screen on and off, also during a pause; change the volume on the start screen; restart the game and see that everything is remembered.

## Risks
- **Full screen on macOS** can briefly take the focus from the window. During a leg the game is paused then anyway, and the start screen does not pause.
- **The green window button** also makes the window full screen, without the game knowing. The menu then shows "off" until you change it there.
- **Changing MSAA rebuilds the drawing pipelines,** so the picture may stutter for a moment after switching quality.

## Not included
Choosing your own keys, separate volumes for different sounds, resolution, language, settings in the results table, and a menu for the mouse.

## Built: results and what differs from the plan
- **Picture: fast** is without shadows of the sun and without MSAA. Each option alone at 2880 x 1864, 1300 m, clear day (chase is the mean of two runs):

  | | Chase | Cab |
  |---|---|---|
  | As before | 13.2 ms | 12.2 ms |
  | MSAA 2x | 12.4 ms | 11.6 ms |
  | No MSAA | 11.5 ms | 10.9 ms |
  | No sun shadows | 9.1 ms | 8.6 ms |
  | Less texture filtering | 13.1 ms | 12.2 ms |
  | No MSAA and no sun shadows | 7.9 ms | 7.7 ms |

- **Shadows do cost time after all,** about 4 ms. Earlier only shorter and smaller ones were tried, which saved nothing.
- **In rain, in fog and at night** there are no sun shadows anyway, so "fast" saves less there.
- **The window always starts small** and then fills the screen, if that is set. Started in full screen, Bevy would not tell the window its normal size.
- **Volume is squared,** as hearing is not linear: 50% is a quarter of the amplitude.
- **The menu and remembering the last run** are one commit instead of two.
- **The review** found four things, all fixed: H and M got through the menu on the start screen, the window size above, warnings about a bad file that were never shown, and shadows that could change before the new sky was ready.
- **Not checked:** full screen, how the volume sounds, and the mouse settings by hand.
