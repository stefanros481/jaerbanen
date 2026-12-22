# Plan: Oncoming train

## Goal
You meet another train on the second track once per leg. It makes the line feel alive, and the pass itself, at up to 190 km/h closing speed, is the moment to get right. Your own driving, scoring, signals and timetable do not change.

Numbers marked *measured* come from throwaway scripts and the automated driver's recorded runs. The other train's movement was simulated outside the game, so expect small shifts.

## Decisions (defaults used below)
1. **The meeting place varies between runs.** The first leg after starting the game always has the fast meeting at about 2,300 m. Backspace repeats the same one, as with the signals. (Alternative: always the same place.)
2. **It stops at Paradis and Mariero** like your own train. (Alternative: it runs straight through, which is simpler, but an equal passenger train looks more natural.)
3. **Same type of train in another colour,** red and light grey. (Alternative: a freight train. It needs new models and its own sound, so it is better as a later step.)

## How it runs
- **One train that shuttles opposite to you.** On your way to Mariero it goes from Mariero to Stavanger, and on your way back it goes the other way. It starts and ends standing at a station you are far away from, so it never appears or disappears in view.
- **It follows the clock, not you.** Its position depends only on the service clock and its departure time. If you are late, you meet it somewhere else. It waits while the clock stands still.
- **Its speed:** 40 km/h near Stavanger and 100 km/h elsewhere, with gentle acceleration and braking (0.6 m/s2) and 25 s at Paradis. A run takes about 280 s (*measured*).
- **The locomotive is at the Stavanger end.** You therefore meet the locomotive first on the way out, and the last carriage first on the way back.

Where you meet it when driving to the timetable (*measured*). Departure is in seconds after your own scheduled departure; negative means it is already under way:

| Leg | Its departure | Meeting place | Your speed + its speed |
|---|---|---|---|
| Outbound | -120 | 1,040 m, before Paradis | 68 + 60 km/h |
| Outbound | +120 | 2,330 m, open line (**first leg**) | 90 + 99 km/h |
| Outbound | +180 | 3,120 m, along the water | 94 + 100 km/h |
| Return | -120 | 2,640 m, open line | 76 + 100 km/h |
| Return | +30 | 1,390 m, it stands at Paradis as you arrive | 41 + 0 km/h |
| Return | +180 | 770 m, near Stavanger | 69 + 61 km/h |

A red signal moves the meeting. With the one at 2,700 m held, the +180 train passes you while you stand and wait.

## What it looks like
- The existing train model is used again with other paint. Its doors stay closed.
- **Headlights** on the leading end and red lights on the rear, so that you see it coming. They glow but do not light up the ground.
- **Room between the trains:** the tracks are at least 4.16 m apart (*measured*) and trains are 3 m wide, which leaves just over 1 m. A test checks this along the whole line, curves included.

## What it sounds like
- **Rolling and motor** from the existing sounds, louder as it comes closer, with the pitch dropping as it passes (about 18% higher before and 13% lower after at 100 + 90 km/h).
- **A rush of air** when the fronts meet, new and generated, stronger at higher closing speed. After it, the wheels beside you until the rear has passed: about 2.3 s in the cab at full speed.
- Muffled in the cab like other outside sounds, and quiet at a standstill.
- The total volume must stay within what the output can take, now with two trains. There is a test for that today, and it is extended.

## What has to change in the code
- **New `src/oncoming.rs`:** a pure function from clock and departure time to position and speed, the choice of departure per run, and thin systems that move the vehicles.
- **`train.rs`:** `spawn_train` takes a colour scheme and a marker. Today `place_vehicles` and `animate_doors` act on *every* vehicle and door, so the other train would follow yours and open its doors with yours. They must be limited to your own.
- **`service.rs`:** draws the departure together with the signal situation, and keeps it on Backspace.
- **Trackside camera:** it stands 10 m to the right, which is in the other train's path at some places between Stavanger and 1,600 m (*measured*), and elsewhere behind the second track. It will prefer the left side, and must never stand within 4 m of either track.
- **Without a second track** in the route data, or on the demo loop, there is no other train.

## Commits
Each one leaves the game playable, with all tests and clippy passing.
1. **Movement:** timetable, positions and choice per run, as tested functions.
2. **The train on the track:** model, colours, lights and trackside camera. *Playable from here.*
3. **Sound:** rolling and motor with changing pitch, and the rush of air.

About the size of the sound or gradient work. The parts build on each other, so one agent should do it in order; two would mostly wait for each other.

## Checks
- **Tests:** it never exceeds the limits or jumps; it stops within its platforms; it reaches the far station before the next leg needs it; the trains meet exactly once per leg in every signal situation; the first leg meets at high speed; Backspace repeats the meeting; gap between the trains along the whole line; your doors and vehicles are unaffected; camera clear of both tracks; total volume.
- **Pictures:** each of the six meetings from the cab, and one pass from every camera.
- **Scripted drive in the real game:** a pass at full speed, checking position, pitch and volume as they change.
- **Frame rate:** compared before and after. The other train adds about 11,000 triangles, which should hardly be noticed next to the 285,000 of the buildings.

## Not included
Other trains than this one, signals for the second track, freight trains, passengers, and any effect on your score.

## Built: what differs from the plan
- **Meetings** were checked with the automated driver in every signal situation: exactly one per leg for each departure, within 30 m of the table when the signals are clear.
- **No markers:** the other train's vehicles have a component of their own instead, so nothing that follows your train can match them.
- **The other train is not always at a terminus when a leg ends.** It is then moved for the next leg, but never closer than about 1.2 km to you.
- **Smallest gap** between the trains: 0.96 m, overhang in curves included.
- **Platform at Stavanger:** the end of the platform between the tracks reached into the second track. It is now drawn narrower there; stops are unaffected.
- **Rail joints** of the other train are left out: there was too little volume left for them.
- **Volume:** your own train is never turned down; the other train gives way. In outside views the horn during the rush of air could exceed the output in theory (1.29 if every clip peaked at once). A rendered pass with both peaked at 0.58.
- **A second, softer rush of air** as the rear passes.
- **Frame time** without a frame limit, 2560 x 1440, during a pass: cab 7.1 ms (7.0 before), chase 8.5 ms (9.6 before), one run each. With the limit it held 60 fps, slowest frame 20 ms.
