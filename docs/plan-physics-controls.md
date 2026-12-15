# Plan: Arcade physics, keyboard controls, minimal HUD, curve warning

## Context
Next step of Milestone 1 (see `docs/plan-m1-train-sim.md`). `main` (commit `998d58c`) has the track, the procedural train (loco + 4 carriages) and `vehicle_pose` placement. The train currently creeps at a hard-coded 8 m/s (`advance_train` in `src/train.rs`) and the camera rides alongside (`follow_camera` in `src/main.rs`). Goal: **drive the train with the keyboard** with believable arcade dynamics, see speed/throttle on a small HUD, and get a warning when going too fast for a bend.

User choices: notched throttle + brake controls; regional train, 120 km/h top speed; extras = minimal text HUD + curve speed warning (warning only, no derailment); keep the temporary follow camera; **scale the demo loop up 3x** so 120 km/h and the curve limit are compatible.

## Branching / housekeeping
- New branch `feat/physics-controls` from `main` (never develop on `main`).
- First action: copy this plan to `docs/plan-physics-controls.md` (project rule: plans live in `/docs`).
- Before coding, check the Bevy 0.20.1 APIs in the vendored source (`~/.cargo/registry/src/*/bevy_*-0.20.1`): UI `Node`/`Text`/`TextFont`/`TextColor`, default font availability, `ButtonInput<KeyCode>` (`KeyW`, `ArrowUp`, `Space`, `KeyB`, `KeyR`, `Escape`), and how to send `AppExit`.

## Files
- **new** `src/physics.rs`: pure dynamics, no Bevy dependency beyond `Resource`: constants, `Dynamics::step`, `curve_speed_limit`, `curve_warning`.
- **new** `src/controls.rs`: `Controls` resource (throttle lever, brake level, emergency latch, reverser), pure `Controls::update(inputs, dt, speed)`, and the keyboard system mapping keys to a plain `Inputs` struct.
- **new** `src/hud.rs`: minimal text HUD (spawn + update system).
- **edit** `src/track.rs`: add `Track::curve_radius(s)` (circumradius of the points at `s-5`, `s`, `s+5`; reuse the math from the `demo_loop_has_gentle_curves` test, which then calls the method); scale `demo_loop` 3x (ellipse a = 720 m, b = 540 m, bend +/-9 m, 12 points); update its test thresholds (length 3.0-4.5 km, min radius >= 300 m).
- **edit** `src/train.rs`: delete the temporary `advance_train`; `Train.speed` becomes signed speed along +s (m/s). Keep `vehicle_pose`, `place_vehicles`.
- **edit** `src/main.rs`: `mod physics; mod controls; mod hud;`, insert `Controls`, start the train at rest (`speed: 0.0`), ground plane 1500 -> 3200 m, system order, Esc quits.
- No change needed in `track_mesh.rs`; mesh and spacing tests scale automatically (ring step 0.5 m, about 7,200 rings, about 6,000 sleepers, still trivial for the M4).

## Design

### Controls (keys)
| Key | Action |
|---|---|
| W / Up | raise throttle lever (+0.5 /s, max 1.0) |
| S / Down | lower throttle lever (-0.7 /s, min 0) |
| Space (hold) | service brake: brake level builds +1.5 /s, releases -2.0 /s |
| B | emergency brake: throttle to 0, full emergency brake latched until stopped |
| R | cycle reverser Forward -> Neutral -> Reverse -> Neutral...; only when `|v| < 0.5 m/s` |
| Esc | quit |

### Dynamics (SI units, `Dynamics { speed }` stepped by `dt`, clamped to 0.05 s)
- `V_MAX = 33.33 m/s` (120 km/h) forward, `V_MAX_REVERSE = 11.1 m/s` (40 km/h).
- Traction accel = `direction * throttle * A0 * (1 - (|v| / V_limit)^2)`, `A0 = 0.9 m/s^2` (about 55 s to 90% of top speed). Neutral = no traction.
- Interlock: traction is cut while brake level > 0.05.
- Drag decel = `0.02 + 0.00003 v^2` opposing motion (coasting from 120 km/h loses about 3 km/h per 10 s at first).
- Brake decel = `brake_level * 1.0 m/s^2` (service, about 555 m from 120 km/h) or `1.5 m/s^2` (emergency, about 370 m).
- Brakes and drag never reverse the sign of speed: if the sign would flip, speed becomes exactly 0.
- `Train.head_s = track.wrap(head_s + speed * dt)`.

### Curve limit and warning
- `curve_speed_limit(R) = sqrt(1.5 * R)` m/s (assumes canted track; 1.5 m/s^2 lateral). At the minimum radius of about 400 m this is about 88 km/h.
- Radius for the warning = minimum `curve_radius` sampled every 10 m over the next 150 m ahead of the loco (in the direction of travel), so the warning arrives before the bend.
- `curve_warning(speed, radius)`: `Ok` if `|v| <= limit`, `Caution` if `<= 1.2 x limit`, `Overspeed` beyond. Warning only: no speed cap, no derailment.

### HUD (minimal)
Top-left `Text` over a translucent panel: speed in km/h (large), throttle bar and %, brake %, reverser (FWD/NEU/REV), emergency flag, and a warning line colored amber (`Caution`) or red (`Overspeed`) showing the curve limit ("CURVE LIMIT 88 km/h"). The polished HUD stays in its own later step.

### System order (Update, chained)
`read_keyboard` -> `drive_train` (Dynamics + head_s) -> `place_vehicles` -> `follow_camera` -> `update_hud`.

## Verification
- `cargo test` (pure functions, no GPU):
  - Full throttle from rest reaches >= 90% of `V_MAX` in 40-90 s and never exceeds `V_MAX`.
  - Coasting decelerates monotonically, never below 0.
  - Service brake from `V_MAX` stops in 450-650 m; emergency in 300-420 m.
  - Braking and drag never cross zero (no reversing); speed stays exactly 0 once stopped.
  - Neutral gives no acceleration; reverse accelerates to negative speed capped at `V_MAX_REVERSE`.
  - Reverser change is ignored above 0.5 m/s and accepted at standstill.
  - Throttle lever clamps to [0, 1] at the specified rates; brake interlock cuts traction; emergency latch sets throttle 0 and releases only after stopping.
  - Time-step independence: 1/30 s vs 1/120 s steps give distances within 2%.
  - `curve_radius` on a 100 m circle is within 2%; on the scaled demo loop min radius >= 300 m and length 3.0-4.5 km.
  - `curve_speed_limit(400 m)` is about 24.5 m/s; warning thresholds at 1.0x and 1.2x.
  - Existing 26 tests still pass (loop-scaling should only need the threshold changes above).
- `cargo clippy --all-targets` and `cargo fmt --check` clean.
- `cargo run` (manual, user drives): train starts at rest; W builds speed and the HUD speed climbs to about 120 km/h; S and Space slow and stop it; B stops fast; R changes direction only at standstill and reversing works; carriages follow the bends; the curve warning turns amber/red when fast into a bend; Esc quits; 60+ fps.
- Commit on the branch; merge to `main` only when the user asks.

## Risks / open items
- Bevy 0.20 UI and text APIs may differ from older versions I know; verify in the vendored source first. If no default font is bundled, enable the `default_font` feature in `Cargo.toml`.
- 3x loop is bigger than the shadow cascades are tuned for; fine near the train, which is all that matters. Tune if distant shadows look odd.
- Numbers (A0, brake rates, lateral limit) are starting values; expect tuning by feel after the user drives it.
- Not in scope: chase camera and camera cycling (next step), sound, gradients, per-vehicle brake pipe.
