# Plan: Gradients in the physics

## Context
The track already follows the real terrain in 3D, but the train drives as if it were level. This plan makes slopes pull on the train: it slows on climbs, gains speed on descents, and brakes further downhill.

All numbers below were measured on the real route, with a throwaway prototype and the automated driver from the tests.

## What the line is like
Average slope under the 120 m train, in per mille (‰, metres per kilometre), driving towards Mariero:

| Stretch | Slope |
|---|---|
| Stavanger to about 700 m | down, up to 7‰ |
| 1000 m to Paradis | up, to **9.9‰** just before the stop |
| At the Paradis stop | up, about 8‰ |
| Paradis to 2000 m | up, 2-7‰ |
| 2000 to 2400 m | nearly level |
| 2500 to 3200 m | down, to **9.8‰** |
| 3300 m to Mariero | nearly level |

10‰ gives 0.1 m/s², against 0.9 for full traction, 1.0 for full brake and 0.02 for rolling resistance. So slopes are noticeable, not dramatic: coasting from 80 km/h at 2100 m, the train does 81 km/h after 50 seconds, about 1.1 km further on, where today it would be down to 73.

## Open decisions (defaults used below)
1. **Holding brake: yes.** Without it, a train standing at Paradis with the brakes off rolls back 100 m in a minute, also right after the doors close. With it, a standing train stays put until traction can move it the way the reverser points. (Alternative: the player holds the brake and does a hill start. More realistic for older trains, but a trap at every Paradis departure.)
2. **True slope, not exaggerated.** The effect is subtle but honest, and the factor is one constant. At double strength the timetable still works, so there is room to turn it up after driving.

## Physics
In `src/physics.rs`:
```rust
pub const GRAVITY: f32 = 9.81;
/// 1.0 is the real effect of slopes; larger exaggerates it.
pub const SLOPE_EFFECT: f32 = 1.0;

pub fn slope_accel(gradient: f32) -> f32;    // along +s, negative uphill
pub fn step_speed(speed: f32, input: &DriveInput, slope: f32, dt: f32) -> f32;
```
- Slope is added to traction before brakes and resistance are applied, which already work against any motion.
- **Holding brake:** at a stand, the train stays there unless traction plus slope point the way of the reverser. In neutral it always stays.
- **No rolling back:** speed never changes sign within a step. A train that runs out of speed on a climb stops and is held.
- The top speeds stay hard limits, also downhill, as with automatic speed control.

In `src/train.rs`:
```rust
pub fn gradient(&self, track: &Track) -> f32;    // (height at head - height at tail) / train length
```
The height difference between the two ends is exactly the average slope under an evenly loaded train. It is smooth without any filtering, and changes gradually as the train passes over a crest. The heavier locomotive is ignored.

## What else is affected
- **Curve warning:** braking from 120 to 82 km/h takes 312 m on the steepest descent against 284 m on the level, so the current 300 m is too short. `LOOKAHEAD` goes to 350 m.
- **Timetable and scoring: unchanged.** Arrivals of the automated driver move by 2 s at most and stay 6-12 s early; every stop still scores 97 or more. Smoothness keeps using the actual deceleration, slope included, since that is what passengers feel. Stopping uphill at Paradis therefore needs slightly less brake.
- **Automated driver in the tests:** must still finish both legs with 90 points per stop, without changes to it.
- **Sound:** no change. The motor follows the throttle, so climbs are heard once the player adds power.

## HUD
One line in the driving panel, seen in the direction of travel, so it flips on the return leg:
```
Slope    UP 8 o/oo
```
Written `LEVEL` below 1‰. ASCII only, as the font lacks the per mille sign. The panel grows by one line; the screenshot check covers the layout.

## Commits
Each one passes `cargo test`, `cargo clippy --all-targets` and `cargo fmt --check`.
1. Physics: slope, holding brake, longer curve warning, and tests. **Playable.**
2. HUD line.
3. Optional: gradient posts beside the track where the slope changes, as on Norwegian lines. A cue to read ahead, and the only way to see such gentle slopes coming.

## Verification
**Unit tests**
- `slope_accel`: sign, and 10‰ gives 0.098 m/s².
- On the level everything behaves as before (the existing physics tests, with slope 0).
- Climbing takes longer to reach a speed; descending needs a longer braking distance.
- A standing train on 10‰ stays for a minute in every reverser position, facing up or down, at 30 and 144 fps.
- Full throttle starts uphill, in both directions, without moving backwards first; a throttle too small for the slope does not move it.
- Losing speed uphill ends at exactly 0.0, and counts as one stop.
- Full service brake always stops the train on the steepest slope of the line.
- Gradient on the real route: at most 10‰, up at Paradis, and opposite in sign on the return.
- Both automated legs, at 30 and 144 fps.

**By hand**
- Coast from 2100 m towards Mariero: the speed should pick up on the descent.
- Leave Paradis: no rolling back after the doors close.
- Stop at Paradis from both directions: it should feel different, but fair.

## Not in this version
Different weights per vehicle, wheel slip, curve resistance, passenger load, regenerative braking.

## Implementation notes
Built as planned by two sub-agents, one for physics and HUD and one for the gradient posts. Details that were settled along the way:
- **Holding brake:** a start needs actual traction. A slope alone never starts the train, not even in the direction of the reverser.
- **Paradis:** the slope at the exact outbound mark is 7.0‰ (8.2‰ 20 m before it), not 8‰.
- **Results panel:** moved from 34% to 38% from the top, to clear the longer driving panel.
- **Gradient posts** (`src/gradient_posts.rs`): 13 posts, placed where a least-squares division of the line into stretches of at least 150 m changes slope. Each driver sees one white arm pointing right: level, or tilted 20, 40 or 60 degrees from 1, 4.5 and 7‰. The design is stylised, not a copy of a real sign.
