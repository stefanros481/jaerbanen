# Plan: Camera system (chase, cab, trackside, orbit)

## Context
Milestone 1 is nearly complete: `main` (commit `277e346`) has the track, the train and the drivable physics/controls/HUD. The camera is still the temporary `follow_camera` in `src/main.rs` that rides alongside the locomotive at a fixed offset. Goal: replace it with a proper camera system.

User choices: **all four views** cycled with **C** (chase, cab, trackside fly-by, free orbit); **smooth follow with a little lag**; **mouse look + scroll zoom** (chase and cab look around and spring back on release; orbit is persistent).

## Branching / housekeeping
- New branch `feat/chase-camera` from `main` (never develop on `main`).
- First action: copy this plan to `docs/plan-chase-camera.md` (project rule: plans live in `/docs`).
- Before coding, check the Bevy 0.20.1 vendored source for: `AccumulatedMouseMotion` / `AccumulatedMouseScroll` (`bevy_input-0.20.1/src/mouse.rs`; scroll has a `unit` of line or pixel), `ButtonInput<MouseButton>`, `Projection::Perspective(PerspectiveProjection { fov, near, far, .. })` (`bevy_camera-0.20.1/src/projection.rs`).

## Files
- **new** `src/camera.rs`: `CameraView` enum, `CameraRig` resource, pure pose functions, two systems (`read_camera_input`, `update_camera`).
- **edit** `src/main.rs`: remove `follow_camera`; spawn `Camera3d` with a `Projection::Perspective` (base fov 60 degrees, near 0.1, **far 4000** so the 3.2 km ground is not cut off at the default 1 km); `.init_resource::<camera::CameraRig>()`; new system order `read_keyboard -> drive_train -> place_vehicles -> read_camera_input -> update_camera -> update_hud`.
- **edit** `src/track.rs`: add `Track::signed_distance(from_s, to_s)`: shortest wrapped distance in `(-L/2, L/2]`, needed by the trackside view.
- **edit** `src/hud.rs`: show the current view name in the status text (`Camera: CHASE`) and a static one-line key hint at the bottom-left (`W/S throttle  Space brake  B emergency  R reverser  C camera  Esc quit`); update the HUD tests.
- Reuse: `train::vehicle_pose`, `train::consist_vehicles`, `train::train_length`, `Train::leading_s`, `LOCO_LENGTH`, `RAIL_TOP` (`src/train.rs`, `src/track_mesh.rs`), `Track::position/right` (`src/track.rs`), `physics::V_MAX`, `physics::Reverser`.

## Design

### Anchor and direction
- All views except trackside work in the **anchor frame**: the vehicle at the leading end in the direction of travel. Forward travel: the locomotive's pose from `vehicle_pose`. Reverse: the last carriage's pose with a 180 degree yaw flip (`rot * Quat::from_rotation_y(PI)`), so "forward" in the anchor frame always means the direction of travel, and every offset below works symmetrically.
- Travel direction `dir` latches in `CameraRig`: it changes to `signum(speed)` when `|speed| > 0.5`, or to the reverser direction when stopped and the reverser is not Neutral; otherwise it keeps its last value (prevents a view flip when shifting to neutral).
- Anchor frame axes: +X right, +Y up, forward = -Z (as for vehicles).

### Views (C cycles Chase -> Cab -> Trackside -> Orbit -> Chase)
- **Chase (default):** eye at local `(0, 9, +30 * zoom + 0.15 * |v|)` (behind and above, over the carriages, up to +5 m extra pull-back at full speed), target at local `(0, 2.5, -30)` (20 m beyond the nose). Height 9 m keeps the line of sight to the loco above the carriage roofs (about 4 m). Mouse look rotates the eye around the target by yaw (any) and pitch (clamped -5..70 degrees); offsets decay back to 0 (rate 3/s) when the button is released. Scroll scales `zoom` in 0.5-2.5.
- **Cab:** eye at local `(0, 3.0, -(half_length + 0.3))`, just ahead of the leading end (an eye inside the body saw the inner faces of the closed windscreen boxes, a black wall; changed after the first test run), looking forward, 2 degrees down. Light smoothing (rate 25/s) so it feels rigid but not jittery. Mouse look yaw within +/-90 degrees, pitch within +/-35 degrees, springs back on release. A real cab interior is a later task.
- **Trackside:** a fixed station on the track: camera at `track.position(s_cam) + right * 10 m` and 2.5 m above the rail head, looking at the loco centre (target smoothed). `s_cam` is chosen as `head_s + dir * 60 m` initially; when the loco has gone more than 100 m past the station in the direction of travel (`signed_distance(s_cam, head_s) * dir > 100`), relocate to `head_s + dir * 100 m` (ahead of the train). Fixed fov 45 degrees. Mouse ignored; scroll adjusts fov 20-60 degrees.
- **Orbit:** focus on the anchor (loco) at `(0, 2.5, 0)`, mouse drag changes persistent yaw/pitch relative to the loco heading (so the view turns with curves), scroll zoom radius 8-80 m (default 25 m, yaw 135 degrees, pitch 20 degrees, pitch clamp -10..85).

### Smooth follow
- Frame-rate independent damping: `value += (target - value) * (1 - exp(-rate * dt))`.
- Chase: eye rate 5/s, target rate 8/s (steady-state lag at full speed about `v / rate` = 6.6 m, which just adds to the follow distance). Orbit: focus rate 10/s. Trackside target rate 6/s.
- Speed-based field of view: 60 degrees at rest widening linearly to 75 degrees at `V_MAX` (chase and orbit; cab uses 70 flat; trackside fixed), damped at 4/s.
- On a view change the rig **snaps** (no interpolation) to avoid flying through geometry.

### Mouse
- Look/orbit drag with the **left or right** button (either works, because right-button drag is awkward on a MacBook Air trackpad); `AccumulatedMouseMotion` x 0.005 rad per pixel. Scroll: `exp(-delta * k)` with `k` depending on line vs pixel units.

### Fixed timestep
- Everything runs in `Update` after `place_vehicles`, so the camera sees this frame's train pose (no one-frame lag jitter).

## Verification
- `cargo test` (pure functions, no GPU):
  - View cycling order, labels non-empty and ASCII.
  - Damping: factor within [0, 1]; two half-steps equal one full step (frame-rate independence); converges.
  - Anchor: forward case equals the loco pose; reverse case is the last carriage pose with forward vector opposite, up unchanged, rotation orthonormal.
  - Direction latch: moving sets the sign; stopped uses the reverser; Neutral keeps the previous value.
  - Chase: eye behind (+z) and at least 9 m above the rail head; distance scales with zoom and grows with speed; line of sight from eye to the loco centre stays above 4.2 m over the carriage section; yaw preserves distance to the target; pitch clamps; release decays to zero.
  - Cab: eye within the loco length near the nose at 3.0 m; look yaw/pitch clamp at +/-90 / +/-35 degrees.
  - Orbit: distance equals radius; radius and pitch clamp.
  - Trackside: initial station 60 m ahead; stays put while the train approaches/passes within 100 m; relocates ahead once passed by 100 m; works across the loop seam (`head_s` near the track length); camera is 10 m to the right and 2.5 m above the rail head.
  - `Track::signed_distance`: wraps correctly, antisymmetric, within +/-L/2.
  - FOV: 60 degrees at rest, 75 at `V_MAX`, monotonic.
  - Smooth follow: simulate the rig against an anchor moving at 33 m/s; steady lag at most `1.1 * v / rate`; no overshoot.
  - Existing 58 tests still pass; HUD tests updated for the camera label.
- `cargo clippy --all-targets` and `cargo fmt --check` clean.
- `cargo run` (user drives): C cycles the four views and the HUD shows the name; chase follows smoothly and swings through curves; mouse drag looks around and springs back; scroll zooms; cab looks down the track; trackside jumps ahead after the train passes; orbit holds the angle; reversing flips the chase view to the other end cleanly; no jitter or clipping; 60+ fps.
- Commit on the branch; merge to `main` only when the user asks.

## Risks / open items
- Chase camera sits over the carriages; if the pantograph or vents poke into the view at some zoom levels, raise the eye or nudge the target.
- Cab view has no cab interior (eye sits just ahead of the nose); a real interior is a later task.
- Trackside relocation could pop visibly; if so, add a short fade or relocate when the train is farther away.
- Numbers (offsets, rates, fov) are starting values to tune by feel.
- Not in scope: sky/horizon, bloom, ballast mipmaps (visual polish step), sound.
