# Plan: Longer line, to Sandnes

## Goal
Drive the real line from Stavanger to Sandnes sentrum: 14.9 km and 6 stations instead of 4.3 km and 3. The stretch to Mariero stays as it is, and three stops are added: Jåttåvågen, Gausel and Sandnes sentrum.

Numbers marked *measured* come from a throwaway copy of the data tool and the game, run with real map data for the whole line. Lakes are missing from it, because the map server did not answer. The copy could be loaded and photographed, but no leg was driven in it.

## Decisions (defaults used below)
1. **The line ends at Sandnes sentrum.** (Alternative: Skeiane, 570 m further on. It adds little to drive.)
2. **Backspace goes back to the last station you stopped at,** with the points so far kept. Shift+Backspace restarts the whole leg. A leg takes about 15 minutes, too long to lose to one bad stop. (Alternative: always restart the leg, as now.)
3. **You choose the run before you start:** Stavanger - Mariero (as today, 5 min), Mariero - Sandnes (10 min) or the whole line (16 min). The left and right arrow keys choose, Enter starts. (Alternative: only the whole line, which saves the last commit.)
4. **At most one signal is against you on each side of Mariero,** so up to two on the whole line. (Alternative: one per leg, which is little in 15 minutes.)
5. **The new tunnel is opened up as a cutting,** like the one at Stavanger. It is 117 m long at 11.5 km, with up to 22 m of rock above the rails (*measured*). (Alternative: a real tunnel. The ground is a height map and cannot have holes, so that is a feature of its own.)

## The line
| Station | Distance (*measured*) | Platform, going out | Gap from the one before |
|---|---|---|---|
| Stavanger | 0 m | as now | |
| Paradis | 1,332 m | right | 1.3 km |
| Mariero | 4,097 m | left | 2.8 km |
| Jåttåvågen | 7,151 m | left | 3.1 km |
| Gausel | 8,936 m | right | 1.7 km |
| Sandnes sentrum | 14,626 m | left | 5.7 km |

- **All new platforms are long enough:** at least 200 m for the 120 m train.
- **Limit 100 km/h all the way** after the first 513 m. The map gives no lower limit on our track, and no new curve is clearly tighter than today's.
- **The existing stretch hardly moves:** at most 3 cm sideways and no shift in distance, so today's stops and signal positions still fit. Heights change by up to 0.4 m.

## What stands in the way today
1. **Starting the game takes 21-24 s instead of 4 s** (*measured*). For every metre of track, and for every possible way out from a platform, the game looks through all the buildings, roads and trees on the map.
   - For the overhead wires, looking only at things within 60 m of the line cut 8.1 s to 1.5 s.
   - Finding the passengers' ways out takes another 11-12 s and needs the same treatment. A first try with a 400 m radius around the platforms did not help; without roads and buildings the whole start took 1.8 s, so the search through those is the cost.
2. **A frame takes 18 ms instead of 8 ms** at 2,300 m (*measured*, 2560 x 1440). That is below 60 frames per second.
   - Trees cost about 5 ms. There are 85,000 in the test against 25,000 today, each its own object. Not drawing them beyond 2 km gives 14 ms.
   - With no trees, buildings or roads at all it is still 12.4 ms, so the rest comes from the ground and the track. The likely cause is the ground, at full detail everywhere; this has to be confirmed first.
   - Drawing less far (4.6 km, where the haze is complete) gave no gain.
3. **The overhead wires disappear on the whole line** (*measured*). One place without room for poles is enough for that, and there are four:
   - The bridge at Jåttåvågen, because poles must stand on the ground. Allowing them on the bridge deck solves this one.
   - Near 12.9, 13.9 and 14.1 km, mapped roads or a building lie right against the outer track, up to 209 m long.
4. **Sandnes offers doors on both sides.** The right-hand platform is 5.9 m away, beyond the second track, but the data tool gives it to ours.
5. **The platform at Sandnes slopes by 11 per mille, and up to 25 just after it.** The railway is on bridges there, and the tool follows the streets below. Near 12.6 km there is a stretch of 17 per mille to check as well.
6. **The timetable, signals and scoring are written for exactly 3 stops.** With 6, the game starts without a service.
7. **The data tool does not cope with the length.** Fitting the ground to the track was stopped after 2 minutes, with very large memory use. Searching only nearby track takes under 2 s, with the same result on a test line. The whole build then takes 44 s, plus downloads.
8. **"Sandnes sentrum" is too long** for the results table (11 characters) and widens the driving panel.

## Timetable
Estimated with a simplified copy of the train's physics, plus the 10-14 s of slack that today's times have. To be adjusted with the automated driver. Seconds after 12:00:00, arrival / departure:

| | Stavanger | Paradis | Mariero | Jåttåvågen | Gausel | Sandnes |
|---|---|---|---|---|---|---|
| Outbound | 0 | 125 / 150 | 315 / 340 | 520 / 545 | 670 / 695 | 975 |
| Return | 2310 | 2160 / 2185 | 1955 / 1980 | 1735 / 1760 | 1580 / 1605 | 1260 |

The shorter runs use the same times, from and to Mariero.

## Signals
Starting values. The new ones stand 40-110 m beyond each stop, and at least 800 m after their distant signal. They are moved after looking from the cab, as last time. Existing positions are kept.

**Outbound**

| Main signal | Distant signal | Shows |
|---|---|---|
| 255 and 1460 m | as now | as now |
| 2700 m | 1900 m | **Varies** (as now) |
| 4215 m, after Mariero | 3520 m | Until now always red. Red until just before departure, then go |
| 5700 m | 4900 m | **Varies** |
| 7320 m, after Jåttåvågen | 6500 m | Departure |
| 9020 m, after Gausel | 8200 m | Departure |
| 11300 m | 10500 m | **Varies** |
| 14760 m, after Sandnes | 13900 m | Always red: the end of the run |

**Return**

| Main signal | Distant signal | Shows |
|---|---|---|
| 14505 m, at Sandnes | none | Departure |
| 11000 m | 11800 m | **Varies** |
| 8790 m, after Gausel | 9600 m | Departure |
| 7035 m, after Jåttåvågen | 7850 m | Departure; placed beyond the bridge |
| 5500 m | 6300 m | **Varies** |
| 4005 m, after Mariero | 4820 m (new) | Departure |
| 2650, 1215 and 620 m | as now | as now |

On a run that ends at Mariero, the signal after it stays red.

## Other train
Still one train, running opposite to you, now over the whole line and with stops at all stations. You meet it once per leg. Its departure times are chosen again, so that the meetings are spread along the line and the first leg still has a fast one. It must never appear or disappear in view, also on the shorter runs.

## What has to change in the code
- **`tools/landscape`:**
  - The line to Sandnes, written to `assets/stavanger_sandnes/`, which replaces `stavanger_mariero/`.
  - A local search for the nearest track, in `route.project` and `terrain.carve`.
  - A platform belongs to the track it is nearest to.
  - The height follows a straight line over bridges that are close together, and through the platforms at Sandnes. The line is measured beyond its end, so that the end does not bend the slope.
  - Trees at full density within 1 km of the line and thinner further out. The limit of 25,000 would make the woods beside the track visibly thinner than today.
- **`lineside.rs`:** a grid of nearby trees, roads and buildings, shared by wires, signals, posts and passengers.
- **`wires.rs`:** poles on bridge decks and, where the outer side is blocked, on the other side of the tracks. If a stretch has no room at all, only that stretch goes without wires.
- **`terrain.rs`, `scenery.rs`:** coarser ground far from the line, without cracks where the two meet, and trees drawn only up to a set distance.
- **`service.rs`:** times per station instead of a fixed list of 3, runs between any two stations, and going back to the last stop.
- **`signals.rs`:** the new signals, up to two situations at once, and the time added per held signal.
- **`oncoming.rs`:** new departures.
- **`passengers.rs`:** people for the stations of the run, and going back to a stop during a leg.
- **`hud.rs`:** choice of run, a wider table with 5 rows, and a short name for Sandnes sentrum.

## Commits
On a new branch `feat/longer-line`. Each one leaves the game playable, with all tests and clippy passing.
1. **Faster start and drawing,** on today's line: grid of nearby things, tree distance, coarser ground. Placement of everything stays exactly the same.
2. **Data tool:** faster search, platforms and slopes. Tested, but the assets do not change yet.
3. **The line to Sandnes:** new assets, wires, timetable, signals and the other train. *Playable from here.*
4. **Back to the last station** with Backspace.
5. **Choice of run.**

The first commit comes first because the longer line is unpleasant to work on without it. The third is large, as the new assets need the timetable and signals to be playable.

## Checks
- **Tests:**
  - The automated driver finishes both legs of every run in every signal situation, at 30 and 144 fps, with at least 90 points per stop and no red signal passed.
  - These tests get about three times longer legs and more situations, so each leg becomes a test of its own and they run side by side.
  - Placement on today's line is the same before and after the grid of nearby things.
  - Every platform slopes by less than 8 per mille. Today's steepest is Paradis with 6.6; Jåttåvågen comes out at 7.0.
  - Doors open on one side only at every new station.
  - Wires reach the end of the line, or the gaps are listed and known.
  - Going back to a stop gives the same clock, points, signals and passengers as when the train left it.
  - The old speed and curve checks hold for the whole line.
- **Pictures:** every new station from chase and cab; the cutting at 11.5 km; the bridges at Jåttåvågen and Sandnes; each new signal from 300 m and 100 m; the edge between fine and coarse ground.
- **In the running game:** one whole outbound and return leg with a scripted drive.
- **Targets:** start in at most 6 s, and a frame in at most 10 ms at 2,300, 9,000 and 14,500 m, measured in the same way as above.

## Risks
- **The frame time target may not be reached with trees and ground alone.** Then the area drawn on each side of the line can be made narrower than 1.5 km.
- **Fresh map data can change details on the existing stretch,** such as buildings and paths. The tests for signals, posts and exits show where.
- **The map server is often busy.** Fetching roads alone took 2 minutes, and lakes failed after all attempts. Once fetched, everything is kept on disk.
- **The repository grows.** The assets go from 7 MB to about 19 MB.
- **5.7 km from Gausel to Sandnes without a stop** may feel long. The varying signal at 11,300 m and the meeting with the other train can be placed there.

## Not included
Skeiane and further south; real tunnels; road bridges over the railway; more than one other train; switches and sidings; loading the landscape bit by bit while driving; and saved scores.

## Built: what differs from the plan
- **Signals moved for a clear view from the cab or for room beside the track.** Main signals: 9020 to 9280, 11300 to 11350 and 14760 to 14810 m on the way out; 14505 to 14455, 11000 to 10790 and 8790 to 8730 m on the way back. Distant signals: 640 to 690, 6500 to 6400 and 6300 to 6440 m.
- **Poles stand on the ground, on bridges, or on the left of the tracks.** With that the wires run the whole way, so nothing was built for stretches without wires.
- **Sandnes has a small house over stairs** at the end of the platform. The platform stands above the streets and no ramp fits, so arriving passengers go down there.
- **Platforms slope by up to 8 per mille,** measured over 20 m. Sandnes is level. The steepest place on the line is 16 per mille.
- **No room for two of 32 gradient posts,** at 3162 and 7194 m.
- **The tracks come as close as 3.7 m** near 11.9 km. The trains pass there with 0.54 m between them.
- **At most 70,000 trees,** thinned evenly instead of by distance from the line. That is about as dense as before.
- **The other train's first meeting** is at 2.3 km on the whole line and on Stavanger - Mariero, and at 10 km on Mariero - Sandnes, always at speed.
- **Going back to a station puts the train where it left,** doors closed and the clock running. Before the first departure, Backspace restarts the leg.
- **Another run can be chosen at the start of an outbound leg,** so also with Shift+Backspace during or after one.
- **Measured** as in the plan: start 3.3 s. A frame takes 10-11 ms at 2,300 m, 8-10 ms at 9,000 m and 6 ms at 14,500 m. The target of 10 ms is just missed at 2,300 m.
- **For screenshots:** `TRAIN_SIM_STATE=start` shows the choice of run, and `TRAIN_SIM_BENCH=1` measures start and frame time.
