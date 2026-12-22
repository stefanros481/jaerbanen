# Plan: Passengers

## Goal
People wait on the platforms, get off and on while your doors are open, and walk away afterwards. Today the doors open for nobody: "BOARDING" is a 15 s timer in front of an empty platform.

Numbers marked *measured* come from throwaway scripts run on the route data and the game's own placement code. Boarding times are from a simplified simulation outside the game. Nothing has been drawn yet, so looks and frame rate are untested.

## Decisions (defaults used below)
1. **Passengers never cost or give points directly.** (Alternative: points for passengers carried. That needs a new balance of the scoring, so it is better once this works.)
2. **The doors cannot be closed until everyone is aboard.** After a good stop this changes nothing. After a stop far from the mark, people have to run, and it can take about 5 s longer than today's 15 s. If you are late, those seconds count against you at the next stop. (Alternative: keep exactly 15 s and leave people behind.)
3. **Simple figures** of solid blocks and cylinders, like the train: a few body shapes and coat colours, with legs that swing. (Alternative: finished character models, which need files, licences and an animation system.)

## What happens at each stop

| Stop | On | Off |
|---|---|---|
| Stavanger, start of the outbound leg | about 16 | - |
| Paradis, both directions | about 16 | about 8 |
| Mariero, end of the outbound leg | - | about 24 |
| Mariero, start of the return leg | about 16 | - |
| Stavanger, end of the return leg | - | about 24 |

- **Numbers and places vary between legs.** Backspace repeats the same ones, as with the signals.
- **Before the train comes,** people stand spread out near where the doors will be after a perfect stop, at least 2 m from the edge.
- **When the doors are open,** those getting off come first. The others go to the nearest door, wait beside it, and step in one at a time.
- **Drive through Paradis** and they stay behind.
- **After getting off,** people walk to the end of the platform and down a ramp to the path there. They keep walking while the results are shown and after you have left.
- **They are removed at the foot of the ramp,** but only when the camera is far away or looking elsewhere.

## What the measurements say
- **The doors fit the platforms.** There are 8 on each side, all 0.20-0.22 m from the platform edge at a perfect stop, at all three stations (*measured*).
- **The step up is high:** the platform is 0.55 m above the rail and the doorway starts at 1.1 m. People step up over the last half metre. Raising the platforms is not part of this.
- **No interior is needed.** The doorway is a dark panel on a solid carriage, so a figure walking in disappears behind it.
- **Boarding time** with 16 on and 8 off (*measured*, 3,000 runs each):

| Distance from the mark | Usually | Slowest run |
|---|---|---|
| 2 m | 7 s | 12 s |
| 20 m | 10 s | 15 s |
| 40 m, the most Paradis allows | 17 s | 20 s |

- **16 on and 8 off is a sensible size.** With 32 on and 16 off, even a stop 2 m from the mark sometimes takes more than 15 s.
- **Things in the way:** wire poles 3.2 m from the track centre, stop marks at about 2.7 m, and the posts of the shelters. People walk along the platform about 5 m out, which passes behind the poles and through the shelter between its posts.
- **Ways out:** mapped paths come within 1.1 m of the platform's back edge at the far end of Paradis, about 2 m at both ends of Mariero, and 1.7 m and 4.8 m at the Stavanger end of the two platforms there. The longest walk is about 160 m, or just under two minutes.

## What has to change in the code
- **New `src/passengers.rs`:**
  - A plan per stop, drawn from a seed: who gets on and off, where they stand, and which exit they take.
  - A pure step function that moves everyone by `dt`, without Bevy, so that whole stops can be tested.
  - Thin systems that place the figures and swing their legs.
- **Its own time, not the service clock.** The clock stops when the results are shown, and people must keep walking then.
- **`service.rs`:** `Boarding` becomes `Ready` only when everyone is aboard as well. `Service` gets a simple flag for this and does not otherwise know about passengers. The seed that already chooses signals and the other train also chooses the passengers.
- **`train.rs`:** a function that gives the places of the doors on one side for a train position, used by both the doors and the passengers.
- **`hud.rs`:** `BOARDING` shows how many are still to board. Nothing else changes.
- **`scenery.rs`:** ramps at the platform ends used as exits.
- **`devshot.rs`:** a way to choose a moment during boarding for screenshots.
- **The demo loop** and routes without a timetable have no passengers.

## Commits
Each one leaves the game playable, with all tests and clippy passing.
1. **Movement:** plan per stop, queues, exits and boarding time, as tested functions.
2. **Figures on the platforms:** models, walking and ramps. *Playable from here.*
3. **Doors wait for passengers,** the count in the panel, and repeat on Backspace.

The parts build on each other, so they should be done in order.

## Checks
- **Tests:**
  - Everyone gets on or off exactly once, and nobody is in a doorway when the doors start to close.
  - Nobody walks through a pole, post or another door's queue, over the platform edge, or into a closed door.
  - Boarding ends within 15 s for stops within 2 m of the mark, and always ends, wherever the train is allowed to open its doors.
  - The same seed gives the same people; the result is the same at 30 and 144 fps.
  - The automated driver scores as before in every signal situation.
  - The trackside camera is never inside a person.
- **Pictures:** each station before, during and after boarding, from the chase and trackside views; and a stop 40 m from the mark.
- **In the running game:** one whole outbound and return leg with a scripted drive, including Backspace during boarding.
- **Frame rate:** compared before and after with all figures in view at Mariero. Shared models should keep the cost low, but this has to be measured.

## Not included
Passengers for the other train, which keeps its doors closed; people on the platforms only it uses; seats and people seen through the windows; voices and announcements; and points for passengers.

## Built: what differs from the plan
- **One commit instead of three:** movement, figures and the waiting doors share the same code.
- **Way out at Paradis:** the platform of the other track lies directly behind ours, so a ramp there would have led through it. The map has a building against the far end of the platform, so people leave through a door in it. The other platforms have ramps, 1.2 m down over 10 m, to mapped footpaths.
- **People follow the footpaths** for up to 150 m instead of stopping at the foot of the ramp, and are removed as soon as nobody is looking.
- **People already waiting at the end of a leg** are those who board for the next one. If you continue before everyone is off, the rest get off first.
- **The panel** counts everyone the doors wait for: `16 getting on or off`.
- **Slowest boarding** over 24 random crowds per case: 8.9 s within 2 m of the mark, 13.6 s at 20 m and 17.7 s at 40 m.
- **People may overlap briefly** when those getting off cross those running to a door. They keep clear of posts, poles, people standing still and the edge.
- **Frame time** at Mariero without a frame limit, with 80 figures and without any (development build, four alternating periods of 3 s each): 6.2 ms and 6.0 ms on average.
- **For screenshots:** `TRAIN_SIM_BOARDING` (seconds of boarding that have passed) and `TRAIN_SIM_OFFSET` (metres past the mark).
