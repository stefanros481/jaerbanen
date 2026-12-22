# Plan: Cab interior

## Goal
In the cab view you sit at a driver's desk behind a windscreen, with a speedometer, levers that follow the controls, and lamps. Today the camera floats 0.3 m in front of the nose with nothing around it.

Numbers marked *measured* come from a rough prototype drawn in the game and thrown away afterwards. It had walls, pillars, a desk and blank dials, in both directions. The finished look, working instruments and the frame rate are untested.

## Decisions (defaults used below)
1. **The text panel gets shorter in the cab view.** Speed, throttle, brake and reverser move to the desk; everything else stays as text. The other views keep the full panel. (Alternative: keep all the text and have the desk as decoration.)
2. **The last carriage becomes a driving trailer,** with the same sloping nose and cab as the locomotive. The return leg is driven from there. (Alternative: leave it as it is. The return leg would then show a cab that does not exist from outside.)
3. **You only watch the desk; the keys stay the same.** (Alternative: levers dragged with the mouse. The mouse already turns the head, so that needs its own design.)

## What you see
- **Speedometer** in the middle, 0-120 km/h, with numbers and a red mark at the current speed limit.
- **Two smaller dials:** traction on the left, brake on the right.
- **Levers** for throttle, brake and reverser that move with the keys.
- **Lamps:** doors open, emergency brake, and speeding.
- **Around you:** windscreen pillars, side walls with windows, a roof and a back wall. Dragging the mouse looks around as today, 90 degrees to each side.
- **From outside:** the last carriage gets a nose and windscreen. The other train uses the same models, so it changes too.

## What the prototype showed
- **The view is good.** With the eye 2.1 m behind the front and 2.9 m above the rails, the track, signals and boards ahead are clear in both directions, and the desk fills the lower quarter of the picture (*measured*).
- **The text covers the dials.** The key hint lies across all three, and messages such as `BOARDING` cover most of them. In the cab view both have to move to the top of the picture.
- **The pillars are too wide,** and partly hide the yellow stop mark when standing at it. They should be about half as wide, with a larger front side window.
- **The sun works without extra effort:** it falls through the windows and moves across the desk.

## What stands in the way today
- **The camera lags behind the train.** The smoothing leaves it 0.9 m behind at 100 km/h, and uneven frames make that vary by up to 0.17 m (*calculated*). Nobody notices in the open, but inside a cab the desk would slide away and shake. The cab camera has to be fixed to the train, with smoothing only for looking around.
- **Changing direction flies the camera through the whole train,** about 120 m. It has to be a cut.
- **A passenger door is where the new cab goes.** The end door of the last carriage is 0.4-1.6 m from its end. It moves 3.2 m inwards, to 7.8 m from the middle, and replaces some windows. With the door places moved, all passenger and scoring tests still pass (*measured*).
- **The outside of the leading vehicle is in the way** when the eye is inside it, so it is hidden in the cab view. Its shadow then goes too, except that of the cab itself. To be judged in pictures; if it is noticeable, the outside can be kept for shadows only.

## What has to change in the code
- **New `src/cab.rs`:**
  - The interior as mesh data, in a frame whose origin is the leading end, so that one model serves both ends.
  - Pure functions from speed, controls and service to needle angles, lever angles and lamps.
  - Thin systems that place the cab at the leading end, move the parts, and hide the outside.
- **`camera.rs`:** the eye inside the cab, fixed to the train, and a cut on changing direction.
- **`train.rs`:** the driving trailer as its own model, and door positions per carriage instead of one constant. The length of the train stays the same, so stops, signals and timetable are not affected.
- **`oncoming.rs`:** the lights of the last carriage follow the new nose.
- **`hud.rs`:** the short panel, and key hint and messages at the top, in the cab view only.
- **`speed_boards.rs`:** its digit strokes are shared, for the numbers on the speedometer.
- **`devshot.rs`:** a look direction and lever positions for screenshots.

## Commits
Each one leaves the game playable, with all tests and clippy passing.
1. **Driving trailer:** nose, moved door, lights. Visible from outside.
2. **The cab and its camera:** interior, eye fixed to the train, text moved. *Playable from here.*
3. **Working desk:** dials, levers, lamps, and the shorter panel.

## Checks
- **Tests:**
  - The eye keeps its place in the cab to within 1 mm at 120 km/h, at 30 and 144 fps and with uneven frames.
  - The straight view ahead, down to the track 10 m in front of the nose, crosses no part of the cab.
  - The needle is right at 0, at the limit and at 120 km/h, never leaves the dial, and works when reversing.
  - No door overlaps the cab, a window or another door; the leaves slide without covering the cab.
  - Boarding still ends within 15 s for stops within 2 m of the mark.
  - The other views and the text in them are unchanged.
- **Pictures:** both ends; standing and at speed; at the stop mark; looking left and right; the driving trailer from outside; both trains meeting.
- **Readable:** the speed can be read from the dial in a 1280 x 720 window.
- **In the running game:** one outbound and one return leg with a scripted drive in the cab view, including changing direction.
- **Frame rate:** compared before and after in the cab view.

## Not included
Levers dragged with the mouse; wipers and rain; cab lights and night; a mirror or camera picture of the doors; a visible driver; seeing into the carriages; and a cab for the other train.

## Built: what differs from the plan
- **Two commits instead of three:** the driving trailer, then the cab with its working desk.
- **The speed is also shown in figures** on the speedometer, with tenths at walking pace, because the needle is too coarse for releasing the brake at the right moment.
- **Dials and levers show different things.** The levers stand where the keys put them; the dials show what acts on the train. While the doors are open the brake dial shows 100 with the lever released, and braking takes the traction dial to 0.
- **The lamps have signs instead of words:** two door leaves (doors open), an exclamation mark (emergency brake) and a speed board pointing down (speeding).
- **The key hint is shorter in the cab** and leaves out scrolling, which does nothing there.
- **The driver looks down 5 degrees** instead of 2, so that the dials are in full view.
- **The locomotive changes a little too:** a wider windscreen and a second window on each side of the cab, matching the inside.
- **The missing shadow of the hidden vehicle** was not noticeable in the pictures, so nothing was done about it.
- **Checked in the running game** with a scripted drive in the cab view (moved to 80 m before each stop): both legs finish, and the eye stays within 0.6 mm of its place, also when restarting and changing ends.
- **Frame time** in the cab view without a frame limit (development build, four alternating periods of 4 s each): 10.9 ms with the cab and 11.5 ms without it, so it costs nothing measurable.
- **For screenshots:** `TRAIN_SIM_LOOK`, `TRAIN_SIM_THROTTLE`, `TRAIN_SIM_BRAKE` and `TRAIN_SIM_EMERGENCY`.
