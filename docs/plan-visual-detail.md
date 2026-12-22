# Plan: Second track, overhead wires, roofs and windows

## Context
The line is drawn as a single track without wires, and every building is a plain block with a flat top. The real line is an electrified double track. This plan adds the second track, the overhead wires, pitched roofs and windows. Driving, scoring, timetable and signal rules do not change.

Numbers marked *measured* come from throwaway scripts and tests run on the map data and the current game. Nothing below has been drawn yet, so looks and frame rate are untested.

## What is there today
**The second track is mapped along the whole line** (*measured*, metres to the right of our track, seen towards Mariero):

| Stretch | Distance |
|---|---|
| Stavanger, 0-200 m | 12-15 (beyond the platform) |
| 200-400 m | closes in to 4.5 |
| 400-1000 m | 4.3-5.2 |
| 1000-1700 m, around Paradis | up to 16.4 (platforms in between) |
| 1700 m to the end | 4.2-5.4 |

**Our signals and boards stand on it.** Of what is placed on the right today, all of this is on or too close to the second track:
- 5 of 13 signal masts (640, 1900, 2700, 3520 and 4215 m), 3.7 m out. A sixth on the right, at 255 m, needs checking: the tracks are still closing in there
- the speed board at 513 m, 4.5 m out
- most of the 11 gradient posts on the right, 4.8 m out (those around Paradis may be clear)

**They all fit on the left** (*measured* with the game's own placement and sight checks, for the 13 masts and 3 boards): every one has a free place at its present distance along the line, and is hidden from no more of the six checked distances (50-300 m) than today. The gradient posts have not been checked.

**In the way of the second track** (*measured*): 4 trees within 4 m, no building closer than 2.4 m, and a few minor roads and paths. The ground under it is within 0.8 m of the track bed, except in the cutting at Stavanger (up to 4.2 m too high) and at the bridge at 2940 m (2.9 m below, as under our own track).

**Buildings:** 5,995, of which 5,393 are small (under 250 m2 and at most 10 m high). Only 154 of the 19,501 in the raw map data have a mapped roof shape, so roof shapes must be made up.

## Open decisions (defaults used below)
1. **Move all signals and boards to the left.** The driver then always finds them on the same side of the track going to Mariero. On the return leg that is the driver's right, as now. (Alternative: keep them on the driver's right, beyond the second track, about 8 m out. Rejected as the default: at 1460 m that place is not free, and it is less clear which track they belong to.)
2. **The second track stays empty.** (Alternative: a train that meets you now and then. It would be lively, but needs its own timetable, sound and signals, so it is better as a later feature.)
3. **Leave out the depot and sidings** at Kvalaberg, on the left between about 400 and 2700 m. They are mapped, but need many switches. (Alternative: draw them without working switches.)

## Second track
- The data tool finds the path from the outer platform track at Stavanger to the end of the line with the search it already uses, and writes `second_track: [[x, y, z]]` to `track.json`. The search was tried and gives one connected path. Heights are taken from our track at the same distance along the line, since both lie on the same bed.
- The ground is levelled around both tracks; between them the nearer one decides. Trees within 5 m are removed at the end, so all other trees stay where they are.
- Roads that cross are cut at the second track as well.
- Ballast, sleepers, rails and buffer stop use the existing functions on a second `Track`. Without `second_track` in the file the game draws one track, as now.
- The platforms at Paradis and Mariero that serve only the second track are dropped today because they are too far from ours. They come back as scenery. They must not become stops: the service only looks at `platforms`, so they go in a separate `other_platforms` list.
- No switches are drawn where the tracks meet near 300, 2000 and 2650 m.

## Signals, boards and posts
- `Surroundings` gets the second track, and `is_free` refuses places within 2.5 m of its centreline. That alone moves things off it, and also protects anything added later.
- `best_spot` prefers the left side instead of the driver's right.
- `placed_posts` follows the same rule; if a post has no place on the left, it goes beyond the second track.
- The signal positions along the line do not change, so timetable and automated driver results must stay the same.

## Overhead wires
- **Poles on the right**, beyond the second track, with an arm over both tracks. The left then stays free for signals. Where the tracks are more than 7 m apart, each has its own poles; at the platforms these stand on the platform behind the edge.
- One pole about every 55 m, moved a few metres where a road, building or platform end is in the way, closer together in curves so that the wire stays within 0.4 m of the track centre.
- A contact wire about 5.6 m above the rails and a carrying wire sagging above it, with droppers between. **The 5.6 m is from memory; check it against Bane NOR's rules before building.**
- Real wires are about 1 cm thick and would flicker. They are drawn about 3 cm thick, and droppers are left out beyond a set distance.
- The locomotive's pantograph is raised to the wire. It is folded today.
- The map's road bridges are not drawn, so nothing is in the way of the wires.

## Roofs
- The data tool splits the outline of a small house along the middle of its longest direction and raises that line, which gives a pitched roof with gables. This works for any outline, including L-shapes, though those will look simplified.
- It applies to houses, terraces, garages, barns and similar kinds without courtyards. A mapped `roof:shape` of `flat` is respected. Larger buildings, flats, offices and shops keep flat roofs with a low edge.
- The walls stop lower, so a house keeps the total height it has now. That matters: `Skyline`, which decides what hides a signal, keeps using that height and stays on the safe side.

## Windows
- One generated, repeating texture with a window per 3 x 3 m, multiplied by the wall colour. It adds no triangles.
- Whole windows only: each wall is divided evenly by its length and its number of floors. Walls under 2.5 m, garages, sheds and gable tips have none.
- The texture needs smaller versions of itself for distance (mipmaps), or distant walls will shimmer. Bevy does not make these for generated images, so we do.

## Commits
Each one leaves the game playable, with `cargo test`, clippy and the tool's tests passing.
1. **Left side:** `is_free` with the second track, signals, boards and posts moved, data tool writes `second_track`.
2. **Second track:** ground, trees, roads, rails and the other platforms.
3. **Wires:** poles, arms, wires, raised pantograph.
4. **Roofs:** shapes from the data tool, drawn in the game.
5. **Windows:** texture and wall division.

1-3 depend on each other. 4 and 5 touch only buildings, so two agents can work in parallel: one on 1-3, one on 4-5. Both change `features.json`; it is generated again after merging instead of merged.

## Checks
- **Tests:** nothing beside the track within 2.5 m of either centreline (masts, boards, posts, poles); every signal seen from at least as many distances as today; wire within 0.4 m of the centre and above the train everywhere; poles never on a road, in a building or in front of a signal; roof covers the outline, highest point equals the building's height; the automated driver scores as before.
- **Pictures:** every signal from 300 and 100 m in the cab, now with poles and wires; all four cameras at each station; the chase camera must not fly through poles.
- **Frame rate:** measured before and after commits 2-5 on the same scripted drive. Target 60 fps; if it drops, droppers and distant windows go first.

## Not included
A train on the second track, depot and sidings, switches, road bridges, and lit windows.

## Built: what differs from the plan
- **Poles and signals:** no layout keeps every pole out of every line of sight, so a pole may slide past in front of a signal. Counting poles and wires, a signal is hidden at no more than 4 of 26 checked distances. Without them, every signal is seen from at least as many distances as before.
- **Masts:** those at 620 and 2650 m stand 5.0 m out instead of 3.7 m, as signals for both directions now share a side and hid each other. The mast for 620 is at 615 m and the one for 1900 at 1903 m.
- **Gradient posts:** one, at 2955 m, stands beyond the second track, as the ground on the left is too low by the bridge.
- **Garages and sheds** without a mapped height are now 4 m high (barns and boathouses 6 m) instead of 9 m.
- **Stavanger platform 1** is not drawn, although it lies beside the second track.
- **Contact wire height:** 5.60 m is supported by search extracts of older Norwegian rules (JD 542). The documents themselves could not be opened, and the current edition was not checked.
- **Track in pieces:** the track was one mesh for the whole line and drawn in full every frame. It is now cut into 128 m cells. This more than made up for the second track, wires and windows: the average frame at 2560 x 1440 without a frame limit took 8.7-9.9 ms afterwards, 10.2-10.7 ms before (M4, ten places, cab and chase, two runs each).
