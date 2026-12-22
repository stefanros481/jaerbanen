# Plan: Speed limits and signals

## Context
Between stations there is nothing to react to except curve warnings. This plan adds speed limits with boards beside the track, and signals that sometimes make the driver slow down or stop.

Numbers marked *measured* come from a throwaway prototype driven by the automated driver from the tests.

## What the real line has
From the OpenStreetMap data the game already uses:

| Stretch (distance along the line) | Limit |
|---|---|
| Stavanger to 513 m | 40 km/h |
| 513 m to the end | 100 km/h |

The map has **no signals**, so their positions below are made up, chosen to fit the line. Paradis and Mariero are mapped as halts without their own station signals, so block signals are used there.

Appearance follows chapter 8 of Bane NOR's traffic rules ([2022 edition](https://orv.banenor.no/contentassets/7b249683bc764ca091a6a472f4822cf8/tjn-kap8-16102022.docx); a revision dated 13.12.2026 exists and has not been compared):

| Signal | Lights | Meaning |
|---|---|---|
| Main, 20A | one red, flashing | Stop at least 20 m before it |
| Main, 20B (station exit) | one red, steady | Stop |
| Main, 21 | one green, steady | Go at reduced speed |
| Main, 22 | two green, steady, one above the other | Go |
| Distant, 23 | one yellow, flashing | Expect stop |
| Distant, 24 | yellow and green, flashing | Expect reduced speed |
| Distant, 25 | one green, flashing | Expect go |

Speed boards are yellow triangles with a black edge and black digits, in tens of km/h: point down for a lower limit ahead (68A), point up for a higher one (68B). A blank yellow triangle, point down, marks where the lower limit starts (68D). A higher limit counts only once the **whole train** has passed the board.

## Open decisions (defaults used below)
1. **Real limits only.** 40 and 100, no invented ones. The variety comes from the signals.
2. **Signals vary between runs.** The first leg after starting the game is always clear; after that a situation is drawn at random. Backspace repeats the same one, so a leg can be practised. (Alternative: always the same, which is learnt after two runs.)
3. **The train brakes by itself only for a red signal.** Passing one triggers the emergency brake. Speeding costs points and shows a warning, but the driver stays in charge. (Alternative: automatic braking for speeding too, as the real safety system does.)

## Speed limits
- The data tool writes `speed_limits: [{s0, s1, kmh}]` to `track.json`, from `maxspeed` along the path. `Route` loads it; without it there is no limit.
- `limit_at(train, dir)` is the lowest limit anywhere under the train. This gives the whole-train rule in both directions.
- **One limit, not two.** The curve warning currently starts at 82 km/h where the board says 100. `LATERAL_ACCEL_LIMIT` goes from 1.5 to 2.2 m/s², which puts the tightest 100 km/h curve at about 99 km/h. The curve warning is then replaced by the limit in the display and the scoring; the curve squeal keeps using it.
- **Speeding** counts from 5 km/h over and uses the existing penalty of up to 10 points per stop.
- The top speeds stay: 120 km/h forwards, so speeding is possible, and 80 on the return, where only the 40 matters.

Boards: `10` point up at 513 m for outbound. For the return, `4` point down at 1000 m and the blank marker at 513 m. Slowing from 80 to 40 at a gentle 0.5 m/s² takes 370 m, so there is room to spare.

## Signals
Positions are where the front of the train passes.

**Outbound**

| Main signal | Distant signal | Shows |
|---|---|---|
| Stavanger exit, 255 m | none | Red, then 21 before departure |
| Block after Paradis, 1460 m | 640 m | Red until just before departure, then 22 |
| Block, 2700 m | 1900 m | **Varies** |
| Block after Mariero, 4215 m | 3520 m | Always red: the end of the run |

**Return**

| Main signal | Distant signal | Shows |
|---|---|---|
| Block at Mariero, 4005 m | none | Red, then 22 before departure |
| Block, 2650 m | 3500 m | **Varies** |
| Block after Paradis, 1215 m | 2015 m | Red until just before departure, then 22 |
| Stavanger entry, 620 m | on the 1215 m mast | **Varies**, otherwise 21 |

At least 800 m between distant and main is enough to stop from 100 km/h at 0.5 m/s² (772 m). The one for 4215 m has 695 m, as a hill hides it further out; the train stops at Mariero before that anyway. A mast that would stand in a road, building or platform is moved a little, with the search the gradient posts use.

### Situations
At most one varying signal per leg is against the train:
- **Clear:** nothing special.
- **Opens on approach:** red, but clears once the front is within 300 m at 60 km/h or less. Costs about 2-6 s (*measured*).
- **Held:** clears after the train has stood for 10 s within 200 m of it. Costs 44-51 s (*measured*).

Both red cases depend on what the train does, not on the clock, so they work the same however late it is, and no signal can stay red forever.

**A held signal must not cost points.** *Measured*, it costs 16-24 points at the next stop through punctuality alone. So when the distant signal of a held signal is passed, the remaining times of the leg move by 50 s and the panel says so: `DELAYED - arrive 12:06:05`. The return leg has its own times and is not affected.

### Passing a red signal
- Emergency brake until the train stands, using the existing latch.
- 30 points off the next stop, and that stop has no smoothness points, as after any emergency stop.
- `PASSED A RED SIGNAL` is shown. The signal clears after 10 s at a stand, so the leg can go on.
- After Mariero the train may back up to the platform. Backing past a signal has no effect: signals apply only in the direction of the leg.

A signal turns red again once the train has passed it.

## Timetable
*Measured* with 40 out of Stavanger: Paradis outbound is reached 15 s late with today's times, Stavanger on the return 4 s late, the others 2-13 s early. New times, in seconds after 12:00:00:

| | Stavanger | Paradis | Mariero |
|---|---|---|---|
| Outbound now | 0 | 100 / 125 | 290 |
| Outbound new | 0 | 125 / 150 | 315 |
| Return now | 910 | 780 / 805 | 600 |
| Return new | 920 | 780 / 805 | 600 |

The automated driver should then arrive 2-13 s early everywhere, when all signals are clear.

## Display
Two lines in the driving panel, ASCII only:
```
Limit    40 km/h  (100 in 380 m)
Signal   EXPECT STOP 640 m
```
- The next limit is shown from 500 m before it. For a higher limit, the distance is until the rear has passed.
- The signal line is empty until a distant signal is passed. It then shows the current state, so a signal that clears is noticed at once.
- The warning line shows `SPEED LIMIT 40` in amber above the limit and in red from 5 km/h over.
- The panel grows by two lines, so the results panel must move or be laid out below it. Check at the default window size and at 1280x720.

## Code
- `src/signals.rs` (new, pure): positions, `Situation`, `Signals::update(train, leg, phase, step)`, the aspect of each signal, and events (passed red, delay announced). Takes a seed, so tests can choose a situation.
- `src/signal_masts.rs` (new): masts, lamps and boards as `MeshData`. Lamps are separate entities that swap between a dark and a glowing material; flashing about once per second.
- `src/service.rs`: overspeed from the limit, red signal penalty, moving the timetable, new times. Signals are created and restarted together with the service.
- `src/controls.rs`: a way for the game to trigger the emergency latch.
- `src/route.rs`, `tools/landscape`: the speed limits.
- `src/gradient_posts.rs`: share its search for a free spot, and keep posts and masts apart.

## Commits
Each passes `cargo test`, `cargo clippy --all-targets` and `cargo fmt --check`; the first also the Python tests.
1. Speed limits: data, display, scoring, timetable. **Playable.**
2. Speed boards.
3. Signal logic with display, red signal braking and moved times. **Playable from the panel alone.**
4. Signal masts with working lights.
5. Sounds: a short tone when passing a distant signal at yellow, and a repeating one while speeding. Generated like the others.

## Verification
**Unit tests**
- Limits on the real route: 40 up to 513 m, 100 after; 40 until the rear is past, and on the return from when the front gets there.
- No curve on the line has a comfort limit more than 2 km/h below its board.
- Aspects: distant always agrees with its main signal; exit signals clear before departure and are red before that.
- Every situation, both legs, at 30 and 144 fps, with a driver that obeys limits and signals: no red passed, no speeding, at least 90 points per stop. The driver in the tests must be extended for this.
- A driver that ignores a held signal: emergency stop, 30 points off once, and the leg can still be finished.
- Stopping short of a held signal: outside 200 m it stays red, moving up clears it.
- Restart repeats the situation; the first leg is clear.
- Backing past a signal does nothing.
- Masts and boards: outside the train's clearance, not on roads, platforms or other posts.

**In the game**
- Images from the cab of every main and distant signal at 300 m and 100 m, in both directions: lit lamps must be recognisable. Curves and buildings may hide some; move those.
- A scripted drive for a held signal and for a passed red one, with the frame rate.

**By hand**
- Is 800 m enough warning, or too much?
- Are red signals too frequent? Two of three legs after the first have one.
- Is 40 km/h out of Stavanger too slow to be fun? It takes about a minute.

## Risks
- **Lamps are small at a distance.** Real lamps would be a pixel or two at 300 m, so they are drawn larger than life. The panel line is the fallback.
- **More to read in the panel.** If it gets crowded, drop the slope line first now that there are gradient posts.

## Left out
Other trains, switches and routes, shunting signals, the real safety system's braking curves, and temporary speed restrictions.

## Implementation notes
- **Departure signals go by the clock.** The four signals after a stop (255, 1460, 4005 and 1215 m) clear 10 s before the scheduled departure, or once the train has left or missed that stop. The doors close 3 s before departure at the earliest, so nobody waits for them.
- **Driving through Paradis ahead of time passes a red signal**, 70 m past the mark. The 30 points then come off Paradis, which scores nothing anyway when missed.
- **A signal the train has passed shows red until the train has backed past it.** Clearing after 10 s at a stand is therefore only seen by a train that backs up. The train is not held for those 10 s.
- **Points for passing red come off once per signal and leg**, but the emergency brake is applied every time. This matters at 4215 m, which never clears.
- **The panel goes by the main signal**, so it also shows what to expect at 620 m while the distant signal on the 1215 m mast is dark.
- The curve check covers the line up to the end of the last platform. A 5 m kink near the buffer stop (4309 m, 90 km/h) lies beyond the end signal.
- With all signals clear, the automated driver reaches Paradis 10 s early, Mariero 12 s early, Paradis on the return 12 s early and Stavanger 10 s early. For that, Stavanger was moved to 930 s; at the planned 920 s there was no slack.
- `TRAIN_SIM_SITUATION` (`clear`, `approach`, `held`) and `TRAIN_SIM_SPEED` (km/h) were added for screenshots.
- **Distant signals moved** after looking from the cab: 660 to 640 m, 3415 to 3520 m and 3450 to 3500 m. They were hidden, or hid another signal.
- **The main signal at 620 m is hidden by trees** until about 175 m before it, and good sight starts only at 760 m. When it opens on approach (from 300 m), the driver never sees it red and has only the distant signal and the panel to go by.
- **The signal at 1460 m stands on the left**, as it cannot be seen on the right.
- Lamps are 0.94 m across and boards 2.9 m wide, far larger than real ones. The red lamp sits between the two greens so that one and two greens can be told apart; that order was not checked against the rules.
- `TRAIN_SIM_ASPECT` and `TRAIN_SIM_LEG` were added for screenshots.
